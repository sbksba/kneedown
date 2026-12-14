//! Writes the synthetic files of `examples/import/`: one per format the
//! app reads, all made from a simulated ride on a circuit layout.
//!
//! ```bash
//! cargo run -p motogp-core --example make_import_examples
//! ```
//!
//! The ride is made up (speed from the curvature of the layout, GPS noise
//! from a fixed seed), so the files are the same on every run and carry no
//! real rider's data.

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use motogp_core::logbook::{Logbook, Setup, TyreLog};
use motogp_core::profile::{Backup, RiderProfile};
use motogp_core::report::{ReportInput, ReportLabels, session_pdf};
use motogp_core::trackday::{StoredSession, analyse, parse};

const R: f64 = 6_371_000.0;
const DATE: &str = "2026-06-14";
const RIDER: &str = "Example Rider";
const CIRCUIT: &str = "Barcelona (example)";

/// Small deterministic generator (xorshift64*), so the files never change.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
    fn gauss(&mut self, sd: f64) -> f64 {
        let u = self.next().max(1e-12);
        let v = self.next();
        sd * (-2.0 * u.ln()).sqrt() * (2.0 * PI * v).cos()
    }
}

/// The layout as metres around its first point, with the distance along it.
struct Layout {
    origin: (f64, f64),
    k: f64,
    xy: Vec<(f64, f64)>,
    cum: Vec<f64>,
    len: f64,
}

impl Layout {
    fn load(path: &Path) -> Self {
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("read layout"))
                .expect("layout is JSON");
        let geom = v
            .get("features")
            .and_then(|f| f.get(0))
            .and_then(|f| f.get("geometry"))
            .or_else(|| v.get("geometry"))
            .unwrap_or(&v);
        let pts: Vec<(f64, f64)> = geom["coordinates"]
            .as_array()
            .expect("LineString coordinates")
            .iter()
            .map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
            .collect();
        let lat0 = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
        let k = lat0.to_radians().cos();
        let origin = pts[0];
        let mut xy: Vec<(f64, f64)> = pts
            .iter()
            .map(|p| {
                (
                    (p.0 - origin.0).to_radians() * R * k,
                    (p.1 - origin.1).to_radians() * R,
                )
            })
            .collect();
        if xy.first() != xy.last() {
            xy.push(xy[0]);
        }
        let mut cum = vec![0.0];
        for w in xy.windows(2) {
            let d = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            cum.push(cum.last().unwrap() + d);
        }
        let len = *cum.last().unwrap();
        Layout {
            origin,
            k,
            xy,
            cum,
            len,
        }
    }

    fn at(&self, s: f64) -> (f64, f64) {
        let s = s.rem_euclid(self.len);
        let i = self
            .cum
            .partition_point(|c| *c < s)
            .clamp(1, self.cum.len() - 1)
            - 1;
        let f = (s - self.cum[i]) / (self.cum[i + 1] - self.cum[i]).max(1e-9);
        let (a, b) = (self.xy[i], self.xy[i + 1]);
        (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
    }

    fn heading(&self, s: f64) -> f64 {
        let (a, b) = (self.at(s - 15.0), self.at(s + 15.0));
        (b.1 - a.1).atan2(b.0 - a.0)
    }

    fn lon_lat(&self, p: (f64, f64)) -> (f64, f64) {
        (
            self.origin.0 + (p.0 / (R * self.k)).to_degrees(),
            self.origin.1 + (p.1 / R).to_degrees(),
        )
    }

    /// Speed (m/s) every 5 m: lean-limited in corners, then limited by
    /// acceleration and braking.
    fn speed_profile(&self, top: f64) -> Vec<f64> {
        let n = (self.len / 5.0) as usize;
        let mut v: Vec<f64> = (0..n)
            .map(|j| {
                let s = j as f64 * 5.0;
                let d = self.heading(s + 10.0) - self.heading(s - 10.0);
                let d = (d + PI).rem_euclid(2.0 * PI) - PI;
                let curv = (d.abs() / 20.0).max(1e-4);
                (1.1 * 9.81 / curv).sqrt().min(top)
            })
            .collect();
        for _ in 0..3 {
            for j in 0..n {
                let prev = v[(j + n - 1) % n];
                v[j] = v[j].min((prev * prev + 2.0 * 5.0 * 5.0).sqrt());
            }
            for j in (0..n).rev() {
                let next = v[(j + 1) % n];
                v[j] = v[j].min((next * next + 2.0 * 9.0 * 5.0).sqrt());
            }
        }
        v
    }
}

/// One GPS sample: seconds of the day (UTC), lat, lon, km/h.
#[derive(Clone, Copy)]
struct Sample {
    t: f64,
    lat: f64,
    lon: f64,
    kmh: f64,
}

struct Ride {
    samples: Vec<Sample>,
    /// Seconds of the day when each lap ends (finish line crossings).
    crossings: Vec<f64>,
    /// Seconds of the day of every sector line crossing, finish included.
    sector_lines: Vec<f64>,
}

/// Where sectors 2, 3 and 4 start, as shares of the lap.
const SPLITS: [f64; 3] = [0.27, 0.52, 0.78];

/// A ride: pit exit, `laps` laps, a few hundred metres of in-lap.
/// `pace` scales the speed (1.0 = a quick amateur), `hz` the sample rate.
fn ride(l: &Layout, seed: u64, laps: usize, hz: f64, start_s: f64, pace: f64) -> Ride {
    let mut rng = Rng(seed);
    let v = l.speed_profile(70.0);
    let speed = |s: f64| v[((s.rem_euclid(l.len)) / 5.0) as usize % v.len()].max(12.0);
    let dt = 1.0 / hz;
    let (mut s, mut t) = (-300.0_f64, start_s);
    let target = l.len * laps as f64 + 200.0;
    let mut samples = Vec::new();
    let mut crossings = Vec::new();
    let mut sector_lines = Vec::new();
    let h0 = l.heading(0.0);
    let p0 = l.at(0.0);
    let mut lap_drift = 0.0;
    let mut last_lap = 0usize;
    let alpha = (-dt / 3.0_f64).exp();
    let mut noise = (0.0_f64, 0.0_f64);
    while s < target {
        let lap = (s.max(0.0) / l.len) as usize;
        if lap != last_lap {
            last_lap = lap;
            lap_drift = rng.uniform(-0.006, 0.006);
        }
        // out lap gentle, then a little quicker each lap
        let mut f = if lap == 0 { 0.86 } else { 1.0 };
        f *= pace * (1.0 + 0.012 * (lap.min(5) as f64) / 5.0 + lap_drift);
        let (p, sp) = if s < 0.0 {
            // pit lane, 25 m beside the track, at 60 km/h
            (
                (
                    p0.0 + h0.cos() * s + h0.sin() * 25.0,
                    p0.1 + h0.sin() * s - h0.cos() * 25.0,
                ),
                60.0 / 3.6,
            )
        } else {
            (l.at(s), speed(s) * f)
        };
        // GPS error drifts slowly (about 1 m, over a few seconds) rather
        // than jumping at every sample, as on a real receiver
        noise.0 = alpha * noise.0 + rng.gauss(1.0 * (1.0 - alpha * alpha).sqrt());
        noise.1 = alpha * noise.1 + rng.gauss(1.0 * (1.0 - alpha * alpha).sqrt());
        let (lon, lat) = l.lon_lat((p.0 + noise.0, p.1 + noise.1));
        samples.push(Sample {
            t,
            lat,
            lon,
            kmh: (sp * 3.6 + rng.gauss(0.5)).max(0.0),
        });
        // lines crossed during this step, timed between the samples
        let next = s + sp * dt;
        if next > 0.0 {
            let first = (s.max(0.0) / l.len).floor() as i64;
            for k in first..=(next / l.len).floor() as i64 {
                for f in [SPLITS[0], SPLITS[1], SPLITS[2], 1.0] {
                    let b = (k as f64 + f) * l.len;
                    if b > s && b <= next {
                        let at = t + (b - s) / sp;
                        sector_lines.push(at);
                        if f == 1.0 {
                            crossings.push(at);
                        }
                    }
                }
            }
            // the first crossing of the finish line, leaving the pit lane
            if s < 0.0 {
                crossings.push(t + (0.0 - s) / sp);
                sector_lines.push(t + (0.0 - s) / sp);
            }
        }
        s = next;
        t += dt;
    }
    Ride {
        samples,
        crossings,
        sector_lines,
    }
}

fn hms(t: f64) -> (u32, u32, f64) {
    let h = (t / 3600.0).floor();
    let m = ((t - h * 3600.0) / 60.0).floor();
    (h as u32, m as u32, t - h * 3600.0 - m * 60.0)
}

fn gpx(r: &Ride) -> String {
    let mut o = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!-- Synthetic phone recording (1 Hz), made by crates/core/examples/make_import_examples.rs -->\n\
         <gpx version=\"1.1\" creator=\"kneedown example\" xmlns=\"http://www.topografix.com/GPX/1/1\">\n\
         <trk><name>Example track day, morning session</name><trkseg>\n",
    );
    for s in &r.samples {
        let (h, m, sec) = hms(s.t);
        let _ = writeln!(
            o,
            "<trkpt lat=\"{:.7}\" lon=\"{:.7}\"><time>{DATE}T{h:02}:{m:02}:{sec:06.3}Z</time><extensions><speed>{:.2}</speed></extensions></trkpt>",
            s.lat,
            s.lon,
            s.kmh / 3.6
        );
    }
    o.push_str("</trkseg></trk></gpx>\n");
    o
}

fn nmea_coord(v: f64, pos: char, neg: char, deg_digits: usize) -> String {
    let a = v.abs();
    let d = a.trunc();
    let m = (a - d) * 60.0;
    let width = deg_digits;
    format!(
        "{:0width$}{:07.4},{}",
        d as u32,
        m,
        if v >= 0.0 { pos } else { neg }
    )
}

fn nmea(r: &Ride) -> String {
    let (y, mo, d) = (&DATE[2..4], &DATE[5..7], &DATE[8..10]);
    let mut o = String::new();
    let mut prev: Option<Sample> = None;
    for s in &r.samples {
        let (h, m, sec) = hms(s.t);
        let course = prev.map_or(0.0, |p| {
            let k = s.lat.to_radians().cos();
            ((s.lon - p.lon) * k)
                .atan2(s.lat - p.lat)
                .to_degrees()
                .rem_euclid(360.0)
        });
        let body = format!(
            "GPRMC,{h:02}{m:02}{sec:05.2},A,{},{},{:.2},{:.1},{d}{mo}{y},,,A",
            nmea_coord(s.lat, 'N', 'S', 2),
            nmea_coord(s.lon, 'E', 'W', 3),
            s.kmh / 1.852,
            course
        );
        let cs = body.bytes().fold(0u8, |a, b| a ^ b);
        let _ = writeln!(o, "${body}*{cs:02X}");
        prev = Some(*s);
    }
    o
}

fn vbo(r: &Ride) -> String {
    let (y, mo, d) = (&DATE[0..4], &DATE[5..7], &DATE[8..10]);
    let mut o = format!(
        "File created on {d}/{mo}/{y} @ 13:58:00 (synthetic example, 10 Hz)\n\n\
         [header]\nsatellites\ntime\nlatitude\nlongitude\nvelocity kmh\n\n\
         [comments]\nSynthetic ride made by crates/core/examples/make_import_examples.rs\n\n\
         [column names]\nsats time lat long velocity\n\n[data]\n"
    );
    for s in &r.samples {
        let (h, m, sec) = hms(s.t);
        let _ = writeln!(
            o,
            "011 {h:02}{m:02}{sec:06.3} {:+012.5} {:+012.5} {:07.3}",
            s.lat * 60.0,
            -s.lon * 60.0,
            s.kmh
        );
    }
    o
}

fn gps_csv(r: &Ride) -> String {
    let mut o = String::from("timestamp (s),latitude,longitude,speed (km/h),satellites\n");
    let day0 = 1_781_395_200.0; // 2026-06-14T00:00:00Z
    for s in &r.samples {
        let _ = writeln!(
            o,
            "{:.1},{:.7},{:.7},{:.1},12",
            day0 + s.t,
            s.lat,
            s.lon,
            s.kmh
        );
    }
    o
}

fn aim_csv(r: &Ride) -> String {
    let t0 = r.samples[0].t;
    let marks: Vec<String> = r
        .crossings
        .iter()
        .map(|c| format!("\"{:.3}\"", c - t0))
        .collect();
    let mut o = String::new();
    o.push_str("\"Format\",\"AiM CSV File\"\n");
    o.push_str("\"Venue\",\"Example circuit\"\n");
    o.push_str("\"Vehicle\",\"Example 600\"\n");
    o.push_str("\"Racer\",\"Example Rider\"\n");
    o.push_str("\"Comment\",\"Synthetic ride, not a real logger file\"\n");
    let _ = writeln!(o, "\"Date\",\"{DATE}\"");
    o.push_str("\"Sample Rate\",\"5\"\n");
    let _ = writeln!(o, "\"Beacon Markers\",{}", marks.join(","));
    o.push('\n');
    o.push_str("\"Time\",\"GPS Speed\",\"GPS Latitude\",\"GPS Longitude\"\n");
    o.push_str("\"s\",\"km/h\",\"deg\",\"deg\"\n\n");
    for s in &r.samples {
        let _ = writeln!(
            o,
            "\"{:.3}\",\"{:.1}\",\"{:.7}\",\"{:.7}\"",
            s.t - t0,
            s.kmh,
            s.lat,
            s.lon
        );
    }
    o
}

/// Lap times as a transponder system prints them, with four sectors.
fn lap_list(r: &Ride) -> String {
    let mut o = String::from("Lap,Lap time,S1,S2,S3,S4,Top speed (km/h)\n");
    for (n, w) in r.sector_lines.windows(5).step_by(4).enumerate() {
        let top = r
            .samples
            .iter()
            .filter(|s| s.t >= w[0] && s.t < w[4])
            .map(|s| s.kmh)
            .fold(0.0, f64::max);
        let total = w[4] - w[0];
        let (m, sec) = (
            (total / 60.0).floor(),
            total - (total / 60.0).floor() * 60.0,
        );
        let _ = writeln!(
            o,
            "{},{}:{:06.3},{:.3},{:.3},{:.3},{:.3},{:.1}",
            n + 1,
            m,
            sec,
            w[1] - w[0],
            w[2] - w[1],
            w[3] - w[2],
            w[4] - w[3],
            top
        );
    }
    o
}

/// Live injector events (NDJSON) for two riders on the same clock: what a
/// timing system and GPS loggers would push during a session.
fn live_events(rides: &[(u32, &str, &Ride)], t0: f64) -> String {
    let ms = |t: f64| ((t - t0) * 1000.0).round() as i64;
    let mut timed: Vec<(i64, String)> = Vec::new();
    for (num, _, r) in rides {
        for w in r.sector_lines.windows(2).enumerate() {
            let (k, w) = w;
            let lap = k / 4 + 1;
            let sector = k % 4 + 1;
            let top = r
                .samples
                .iter()
                .filter(|s| s.t >= w[0] && s.t < w[1])
                .map(|s| s.kmh)
                .fold(0.0, f64::max);
            let extra = if sector == 4 {
                format!(",\"top_speed_kmh\":{top:.1}")
            } else {
                String::new()
            };
            timed.push((
                ms(w[1]),
                format!(
                    "{{\"type\":\"sector\",\"t_ms\":{},\"rider_number\":{num},\"lap\":{lap},\"sector\":{sector},\"time_ms\":{}{extra}}}",
                    ms(w[1]),
                    ((w[1] - w[0]) * 1000.0).round() as i64
                ),
            ));
        }
        for s in r.samples.iter().step_by(2) {
            timed.push((
                ms(s.t),
                format!(
                    "{{\"type\":\"position\",\"t_ms\":{},\"rider_number\":{num},\"lat\":{:.6},\"lon\":{:.6},\"speed_kmh\":{:.0}}}",
                    ms(s.t),
                    s.lat,
                    s.lon,
                    s.kmh
                ),
            ));
        }
        let end = r.samples.last().map_or(t0, |s| s.t);
        timed.push((
            ms(end),
            format!(
                "{{\"type\":\"pit\",\"t_ms\":{},\"rider_number\":{num},\"in_pit\":true}}",
                ms(end)
            ),
        ));
    }
    timed.sort_by_key(|(t, _)| *t);
    let mut o = String::from(
        "{\"type\":\"session\",\"event_short\":\"CAT\",\"event_name\":\"Example test day\",\"year\":2026,\"session\":\"TEST\",\"category\":\"motogp\"}\n",
    );
    for (num, name, _) in rides {
        let _ = writeln!(
            o,
            "{{\"type\":\"rider\",\"rider_number\":{num},\"rider_name\":\"{name}\",\"team\":\"Example Team\"}}"
        );
        let _ = writeln!(
            o,
            "{{\"type\":\"tyres\",\"rider_number\":{num},\"front\":\"Medium\",\"rear\":\"Soft\"}}"
        );
    }
    for (_, line) in timed {
        o.push_str(&line);
        o.push('\n');
    }
    o.push_str("{\"type\":\"end\"}\n");
    o
}

fn session(text: &str, id: &str, logbook: Option<Logbook>) -> StoredSession {
    let p = parse(text).expect("example parses");
    let td = analyse(&p, 1, RIDER).expect("example has laps");
    let mut s = StoredSession::from_track_day(td, id.into(), CIRCUIT.into(), RIDER.into());
    s.logbook = logbook;
    // keep the JSON readable: 6 decimals is 10 cm
    for pt in &mut s.layout {
        pt.0 = (pt.0 * 1e6).round() / 1e6;
        pt.1 = (pt.1 * 1e6).round() / 1e6;
    }
    s
}

fn example_logbook(morning: bool) -> Logbook {
    Logbook {
        tyres: TyreLog {
            set: "Set A (example)".into(),
            front_cold_bar: Some(2.1),
            front_hot_bar: Some(2.4),
            rear_cold_bar: Some(1.6),
            rear_hot_bar: Some(if morning { 1.85 } else { 1.9 }),
            warmers: true,
            warmer_c: Some(80.0),
            life_sessions: None,
        },
        setup: Setup {
            fork_preload: Some(6.0),
            fork_compression: Some(10),
            fork_rebound: Some(8),
            fork_height_mm: Some(5.0),
            shock_preload: Some(9.0),
            shock_compression: Some(12),
            shock_rebound: Some(10),
            final_drive: "16/45".into(),
        },
        feeling: Some(if morning { 3 } else { 4 }),
        notes: if morning {
            "Example note: front pushes at turn 5, two clicks less rebound next time.".into()
        } else {
            "Example note: better at turn 5, rear slides out of the last corner.".into()
        },
        weather: None,
    }
}

fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write example");
    println!("{:>9} B  {}", text.len(), path.display());
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let layout = std::env::args()
        .nth(1)
        .map_or_else(|| root.join("circuits/es-1991.geojson"), PathBuf::from);
    let l = Layout::load(&layout);
    let out = root.join("examples/import");
    let td = out.join("trackday");
    std::fs::create_dir_all(&td).expect("mkdir");

    // Four sessions of the same made-up day, each recorded another way.
    let morning = ride(&l, 11, 6, 1.0, 9.0 * 3600.0 + 30.0 * 60.0, 0.90); // phone
    let midday = ride(&l, 22, 4, 1.0, 11.0 * 3600.0 + 15.0 * 60.0, 0.92); // NMEA logger
    let afternoon = ride(&l, 33, 3, 10.0, 13.0 * 3600.0 + 58.0 * 60.0, 0.95); // VBOX
    let late = ride(&l, 44, 3, 5.0, 15.0 * 3600.0 + 40.0 * 60.0, 0.96); // AiM / CSV

    let gpx_text = gpx(&morning);
    let nmea_text = nmea(&midday);
    let vbo_text = vbo(&afternoon);
    write(&td, "phone-1hz.gpx", &gpx_text);
    write(&td, "logger.nmea", &nmea_text);
    write(&td, "vbox-10hz.vbo", &vbo_text);
    write(&td, "gps-5hz.csv", &gps_csv(&late));
    write(&td, "aim-5hz.csv", &aim_csv(&late));
    write(&td, "transponder-laps.csv", &lap_list(&morning));

    let live = out.join("live");
    std::fs::create_dir_all(&live).expect("mkdir");
    let start = 10.0 * 3600.0;
    let a = ride(&l, 55, 3, 1.0, start, 1.0);
    let b = ride(&l, 66, 3, 1.0, start + 6.0, 0.985);
    write(
        &live,
        "events.ndjson",
        &live_events(&[(7, "Test Rider A", &a), (12, "Test Rider B", &b)], start),
    );

    let s1 = session(&gpx_text, "example-0001", Some(example_logbook(true)));
    write(
        &td,
        "kneedown-session.json",
        &(serde_json::to_string_pretty(&s1).unwrap() + "\n"),
    );
    // the session report, as the app saves it (session attached), and as
    // reports made before v0.4.0 were (lap table only)
    let lines: Vec<(String, String)> = vec![
        (
            "Tyres".into(),
            "Set A (example) · 2.1 / 1.6 bar cold".into(),
        ),
        ("Feeling".into(), "3/5".into()),
        (
            "Notes".into(),
            s1.logbook
                .as_ref()
                .map(|l| l.notes.clone())
                .unwrap_or_default(),
        ),
    ];
    for (name, attach) in [
        ("kneedown-report.pdf", true),
        ("kneedown-report-older.pdf", false),
    ] {
        let pdf = session_pdf(
            &ReportInput {
                rider: &s1.rider,
                circuit: &s1.circuit,
                date: s1.date.as_deref(),
                laps: &s1.laps,
                layout: &s1.layout,
                logbook: &lines,
                session: attach.then_some(&s1),
            },
            &ReportLabels::default(),
        );
        std::fs::write(td.join(name), &pdf).expect("write example");
        println!("{:>9} B  {}", pdf.len(), td.join(name).display());
    }

    let backup = Backup::new(
        Some(format!("{DATE}T18:00:00Z")),
        Some(RiderProfile {
            name: RIDER.into(),
            bike: "Example 600".into(),
            number: Some(77),
            public_key: String::new(),
            created: Some(DATE.into()),
        }),
        None, // no device key: restoring the example keeps your own identity
        vec![
            session(&nmea_text, "example-0002", None),
            session(&vbo_text, "example-0003", Some(example_logbook(false))),
        ],
    );
    write(
        &td,
        "kneedown-backup.json",
        &(serde_json::to_string_pretty(&backup).unwrap() + "\n"),
    );
}
