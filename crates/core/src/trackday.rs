//! Track-day files from amateur riders: GPS loggers, phone apps, lap timers
//! and transponder lap lists, turned into laps, sectors and a circuit layout.
//!
//! Pure Rust with no I/O, so it runs on the server and in the browser.
//!
//! Formats read (detected from the content, not the file name):
//! - GPX (phones, most GPS apps; RaceBox, RaceChrono export it)
//! - NMEA 0183 logs (`$GPRMC` / `$GNRMC`, raw GPS loggers)
//! - VBO (Racelogic VBOX; also exported by RaceBox, RaceChrono, Harry's LapTimer)
//! - GPS CSV with latitude/longitude columns (RaceChrono CSV, AiM Race Studio
//!   CSV export, RaceBox CSV, most loggers); a lap column or AiM beacon
//!   markers are used when present
//! - Lap lists: a CSV or pasted table with a lap-time column (transponder
//!   results such as MYLAPS Speedhive, Alfano/AiM lap lists, hand-written)
//!
//! Without a known finish line, the line is found from the GPS trace: the
//! place the rider passes most often in the same direction.

use crate::{Lap, parse_time_ms, replay::Splits};

/// Why a file could not be read. `Display` gives English; the web page
/// translates by variant.
#[derive(Debug, Clone, PartialEq)]
pub enum TdError {
    Unrecognised,
    TooFewPoints { format: &'static str, n: usize },
    NeverFast,
    NoFinishLine,
    NoFullLap,
    ShortLap,
    Vbo(&'static str),
}

impl std::fmt::Display for TdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TdError::Unrecognised => write!(
                f,
                "format not recognised: expected GPX, NMEA, VBO, a CSV with latitude/longitude columns, or a table of lap times"
            ),
            TdError::TooFewPoints { format, n } => write!(
                f,
                "{format}: only {n} GPS points found, too few for a session"
            ),
            TdError::NeverFast => write!(f, "the trace hardly moves: no laps to time"),
            TdError::NoFinishLine => write!(f, "no finish line found"),
            TdError::NoFullLap => write!(f, "fewer than one full lap found in the trace"),
            TdError::ShortLap => write!(f, "the fastest lap is shorter than 150 m: check the file"),
            TdError::Vbo(what) => write!(f, "VBO file is incomplete: {what}"),
        }
    }
}

impl std::error::Error for TdError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fix {
    /// Seconds, any origin.
    pub t: f64,
    pub lat: f64,
    pub lon: f64,
    pub speed_kmh: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LapRow {
    pub lap: Option<u32>,
    pub time_ms: u32,
    pub sectors_ms: [Option<u32>; 4],
    pub rider: Option<String>,
    pub top_speed_kmh: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub format: &'static str,
    pub fixes: Vec<Fix>,
    /// Lap boundaries given by the device (seconds, same clock as fixes).
    pub lap_marks: Vec<f64>,
    /// Lap times when the file has no GPS (transponder lists).
    pub lap_rows: Vec<LapRow>,
    /// `YYYY-MM-DD` when the file says.
    pub date: Option<String>,
}

/// Reads any supported file.
pub fn parse(text: &str) -> Result<Parsed, TdError> {
    let text = text.trim_start_matches('\u{feff}');
    let head: String = text.chars().take(4000).collect();
    let lower = head.to_ascii_lowercase();
    if lower.contains("<gpx") {
        return parse_gpx(text);
    }
    if lower.contains("[data]") && lower.contains("[column names]") {
        return parse_vbo(text);
    }
    if head
        .lines()
        .any(|l| l.starts_with("$G") && l.contains("RMC,"))
    {
        return parse_nmea(text);
    }
    let table = Table::read(text);
    if let Some(p) = parse_gps_table(&table) {
        return Ok(p);
    }
    if let Some(p) = parse_lap_table(&table) {
        return Ok(p);
    }
    Err(TdError::Unrecognised)
}

// ---------------------------------------------------------------- GPX / NMEA / VBO

fn attr(tag: &str, name: &str) -> Option<f64> {
    let i = tag.find(&format!("{name}="))? + name.len() + 1;
    let q = tag[i..].chars().next()?;
    let rest = &tag[i + 1..];
    rest[..rest.find(q)?].trim().parse().ok()
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let i = s.find(open)? + open.len();
    let j = s[i..].find(close)?;
    Some(&s[i..i + j])
}

fn parse_gpx(text: &str) -> Result<Parsed, TdError> {
    let mut p = Parsed {
        format: "GPX",
        ..Default::default()
    };
    for chunk in text.split("<trkpt").skip(1) {
        let end = chunk
            .find("</trkpt>")
            .or_else(|| chunk.find("/>"))
            .unwrap_or(chunk.len());
        let tag = &chunk[..chunk.find('>').unwrap_or(0)];
        let body = &chunk[..end];
        let (Some(lat), Some(lon)) = (attr(tag, "lat"), attr(tag, "lon")) else {
            continue;
        };
        let Some(ts) = between(body, "<time>", "</time>") else {
            continue;
        };
        let Some((date, t)) = iso_time(ts) else {
            continue;
        };
        if p.date.is_none() {
            p.date = Some(date);
        }
        let speed = between(body, "<speed>", "</speed>")
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|v| v * 3.6);
        p.fixes.push(Fix {
            t,
            lat,
            lon,
            speed_kmh: speed,
        });
    }
    need_fixes(p)
}

/// `2026-05-12T09:31:07.200Z` -> (`2026-05-12`, seconds since 1970).
fn iso_time(s: &str) -> Option<(String, f64)> {
    let s = s.trim();
    let (d, t) = s.split_once('T')?;
    let mut dp = d.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (dp.next()?.ok()?, dp.next()?.ok()?, dp.next()?.ok()?);
    let t = t.trim_end_matches('Z');
    let t = t.split(['+']).next()?;
    let t = if t.len() > 8 && t[8..].contains('-') {
        &t[..8 + t[8..].find('-')?]
    } else {
        t
    };
    let mut tp = t.split(':');
    let (h, mi, sec) = (
        tp.next()?.parse::<f64>().ok()?,
        tp.next()?.parse::<f64>().ok()?,
        tp.next()?.parse::<f64>().ok()?,
    );
    Some((
        d.to_string(),
        days_from_civil(y, m, day) as f64 * 86_400.0 + h * 3600.0 + mi * 60.0 + sec,
    ))
}

/// Seconds since 1970 between 2000 and 2100: a Unix timestamp, not a
/// session clock.
fn is_epoch(t: f64) -> bool {
    (946_684_800.0..4_102_444_800.0).contains(&t)
}

/// Days since 1970 -> `YYYY-MM-DD`.
fn civil_from_days(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `ddmm.mmmm` + hemisphere -> degrees.
fn nmea_deg(v: &str, hemi: &str) -> Option<f64> {
    let x: f64 = v.parse().ok()?;
    let deg = (x / 100.0).trunc();
    let d = deg + (x - deg * 100.0) / 60.0;
    Some(if hemi == "S" || hemi == "W" { -d } else { d })
}

fn parse_nmea(text: &str) -> Result<Parsed, TdError> {
    let mut p = Parsed {
        format: "NMEA",
        ..Default::default()
    };
    let mut day_offset = 0.0;
    let mut last_t = None::<f64>;
    for line in text.lines() {
        let line = line.trim();
        if !(line.starts_with("$G") && line.get(3..6) == Some("RMC")) {
            continue;
        }
        let line = line.split('*').next().unwrap_or(line);
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 10 || f[2] != "A" {
            continue;
        }
        let tod = f[1];
        let (Some(h), Some(m), Some(s)) = (
            tod.get(0..2).and_then(|x| x.parse::<f64>().ok()),
            tod.get(2..4).and_then(|x| x.parse::<f64>().ok()),
            tod.get(4..).and_then(|x| x.parse::<f64>().ok()),
        ) else {
            continue;
        };
        let mut t = h * 3600.0 + m * 60.0 + s + day_offset;
        if let Some(lt) = last_t
            && t + 43_200.0 < lt
        {
            day_offset += 86_400.0; // midnight
            t += 86_400.0;
        }
        last_t = Some(t);
        let (Some(lat), Some(lon)) = (nmea_deg(f[3], f[4]), nmea_deg(f[5], f[6])) else {
            continue;
        };
        let speed = f[7].parse::<f64>().ok().map(|k| k * 1.852);
        if p.date.is_none() && f[9].len() == 6 {
            let d = f[9];
            p.date = Some(format!("20{}-{}-{}", &d[4..6], &d[2..4], &d[0..2]));
        }
        p.fixes.push(Fix {
            t,
            lat,
            lon,
            speed_kmh: speed,
        });
    }
    need_fixes(p)
}

fn parse_vbo(text: &str) -> Result<Parsed, TdError> {
    let mut p = Parsed {
        format: "VBO",
        ..Default::default()
    };
    let mut section = String::new();
    let mut header: Vec<String> = Vec::new();
    let mut cols: Option<(usize, usize, usize, Option<usize>)> = None;
    let mut day_offset = 0.0;
    let mut last_t = None::<f64>;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            section = l.to_ascii_lowercase();
            continue;
        }
        if l.is_empty() {
            continue;
        }
        if section.is_empty()
            && p.date.is_none()
            && let Some(rest) = l.to_ascii_lowercase().strip_prefix("file created on")
        {
            p.date = rest.split_whitespace().next().and_then(loose_date);
        }
        match section.as_str() {
            "[header]" => header.push(l.to_ascii_lowercase()),
            "[column names]" => {
                let names: Vec<String> = l
                    .split_whitespace()
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
                let names = if names.len() >= header.len() {
                    names
                } else {
                    header.clone()
                };
                let find = |k: &str| names.iter().position(|n| n == k || n.starts_with(k));
                cols = Some((
                    find("time").ok_or(TdError::Vbo("no time column"))?,
                    find("lat").ok_or(TdError::Vbo("no latitude column"))?,
                    find("long")
                        .or_else(|| find("lon"))
                        .ok_or(TdError::Vbo("no longitude column"))?,
                    names
                        .iter()
                        .position(|n| n.starts_with("velocity") || n == "speed"),
                ));
            }
            "[data]" => {
                let Some((ti, la, lo, sp)) = cols else {
                    return Err(TdError::Vbo("data before column names"));
                };
                let f: Vec<&str> = l.split_whitespace().collect();
                let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
                let (Some(tv), Some(lat_min), Some(lon_min)) = (num(ti), num(la), num(lo)) else {
                    continue;
                };
                // time is hhmmss.sss
                let h = (tv / 10_000.0).trunc();
                let m = ((tv - h * 10_000.0) / 100.0).trunc();
                let s = tv - h * 10_000.0 - m * 100.0;
                let mut t = h * 3600.0 + m * 60.0 + s + day_offset;
                if let Some(lt) = last_t
                    && t + 43_200.0 < lt
                {
                    day_offset += 86_400.0;
                    t += 86_400.0;
                }
                last_t = Some(t);
                // positions are minutes; longitude is positive to the west
                let (mut lat, mut lon) = (lat_min / 60.0, -lon_min / 60.0);
                if lat.abs() > 90.0 || lon.abs() > 180.0 {
                    lat /= 100_000.0;
                    lon /= 100_000.0;
                }
                if lat == 0.0 && lon == 0.0 {
                    continue; // no fix
                }
                let speed = sp.and_then(num);
                p.fixes.push(Fix {
                    t,
                    lat,
                    lon,
                    speed_kmh: speed,
                });
            }
            _ => {}
        }
    }
    need_fixes(p)
}

/// A date as loggers write it, to `YYYY-MM-DD`: `2026-06-14`,
/// `14/06/2026` (day first, as VBOX and most European tools) or
/// `Saturday, June 14, 2026` (AiM).
fn loose_date(s: &str) -> Option<String> {
    let s = s.trim().trim_matches('"');
    let ymd = |y: u32, m: u32, d: u32| {
        ((1990..2200).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d))
            .then(|| format!("{y:04}-{m:02}-{d:02}"))
    };
    let nums: Vec<u32> = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.parse().ok())
        .collect();
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = s.to_ascii_lowercase();
    let month = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .find_map(|w| MONTHS.iter().position(|m| w.len() >= 3 && w.starts_with(m)));
    match (month, nums.as_slice()) {
        (Some(m), [d, y]) => ymd(*y, m as u32 + 1, *d),
        (None, [y, m, d]) if *y > 31 => ymd(*y, *m, *d),
        (None, [d, m, y]) if *y > 31 => ymd(*y, *m, *d),
        _ => None,
    }
}

fn need_fixes(p: Parsed) -> Result<Parsed, TdError> {
    if p.fixes.len() < 50 {
        return Err(TdError::TooFewPoints {
            format: p.format,
            n: p.fixes.len(),
        });
    }
    Ok(p)
}

// ---------------------------------------------------------------- tables (CSV, pasted)

/// A delimited table, header row found by content.
struct Table {
    rows: Vec<Vec<String>>,
}

impl Table {
    fn read(text: &str) -> Self {
        let sample: Vec<&str> = text.lines().take(60).collect();
        let delim = [',', ';', '\t']
            .into_iter()
            .max_by_key(|d| sample.iter().map(|l| l.matches(*d).count()).sum::<usize>())
            .unwrap_or(',');
        let rows = text.lines().map(|l| split_row(l, delim)).collect();
        Table { rows }
    }

    /// First row (within the first 80) where `pred` holds on the lowered cells.
    fn header(&self, pred: impl Fn(&[String]) -> bool) -> Option<(usize, Vec<String>)> {
        self.rows.iter().take(80).enumerate().find_map(|(i, r)| {
            let low: Vec<String> = r.iter().map(|c| c.trim().to_ascii_lowercase()).collect();
            pred(&low).then_some((i, low))
        })
    }
}

fn split_row(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c == delim && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|c| c.trim().to_string()).collect()
}

fn col(h: &[String], keys: &[&str]) -> Option<usize> {
    keys.iter()
        .find_map(|k| h.iter().position(|c| c == k))
        .or_else(|| {
            keys.iter()
                .find_map(|k| h.iter().position(|c| c.starts_with(k)))
        })
}

fn num(s: &str) -> Option<f64> {
    s.trim().trim_matches('"').parse::<f64>().ok()
}

fn parse_gps_table(t: &Table) -> Option<Parsed> {
    let (hi, h) =
        t.header(|h| h.iter().any(|c| c.contains("lat")) && h.iter().any(|c| c.contains("lon")))?;
    let lat = h.iter().position(|c| c.contains("lat"))?;
    let lon = h.iter().position(|c| c.contains("lon"))?;
    let time = col(
        &h,
        &[
            "timestamp",
            "time (s)",
            "time",
            "utc",
            "elapsed time",
            "seconds",
            "t",
        ],
    )?;
    let speed = h.iter().position(|c| {
        c.starts_with("speed") || c.contains("gps speed") || c.starts_with("velocity")
    });
    let speed_scale = speed.map(|i| {
        let c = &h[i];
        if c.contains("m/s") {
            3.6
        } else if c.contains("mph") {
            1.609_344
        } else if c.contains("kn") && !c.contains("km") {
            1.852
        } else {
            1.0
        }
    });
    let lap = h.iter().position(|c| {
        c == "lap"
            || c.starts_with("lap (")
            || c.starts_with("lap #")
            || c == "lap number"
            || c == "lap_number"
    });
    // AiM exports open with `"Format","AiM CSV File"`.
    let aim = t.rows.iter().take(hi).any(|r| {
        r.iter()
            .take(2)
            .any(|c| c.to_ascii_lowercase().contains("aim csv"))
    });
    let mut p = Parsed {
        format: if aim { "AiM CSV" } else { "GPS CSV" },
        ..Default::default()
    };
    // AiM: "Beacon Markers" lists lap end times (s from session start).
    for r in t.rows.iter().take(hi) {
        if r.first()
            .is_some_and(|c| c.eq_ignore_ascii_case("beacon markers"))
        {
            p.lap_marks = r.iter().skip(1).filter_map(|c| num(c)).collect();
        }
        if r.first().is_some_and(|c| c.eq_ignore_ascii_case("date")) {
            p.date = r.get(1).and_then(|d| loose_date(d));
        }
    }
    let mut last_lap: Option<f64> = None;
    for r in t.rows.iter().skip(hi + 1) {
        let get = |i: usize| r.get(i).and_then(|v| num(v));
        let (Some(tv), Some(la), Some(lo)) = (get(time), get(lat), get(lon)) else {
            continue;
        };
        if la == 0.0 && lo == 0.0 {
            continue;
        }
        let sp = speed.and_then(get).zip(speed_scale).map(|(v, k)| v * k);
        if let Some(lv) = lap.and_then(get) {
            if last_lap.is_some_and(|x| x != lv) {
                p.lap_marks.push(tv);
            }
            last_lap = Some(lv);
        }
        p.fixes.push(Fix {
            t: tv,
            lat: la,
            lon: lo,
            speed_kmh: sp,
        });
    }
    // Unix timestamps (seconds) are UTC: they give the day too.
    if p.date.is_none()
        && let Some(f) = p.fixes.first()
        && is_epoch(f.t)
    {
        p.date = Some(civil_from_days((f.t / 86_400.0).floor() as i64));
    }
    if aim && !p.lap_marks.is_empty() {
        // beacon markers are cumulative from the first sample
        let t0 = p.fixes.first().map_or(0.0, |f| f.t);
        p.lap_marks = p.lap_marks.iter().map(|m| t0 + m).collect();
    }
    (p.fixes.len() >= 50).then_some(p)
}

fn lap_time(s: &str) -> Option<u32> {
    let s = s.trim().trim_matches('"');
    if s.is_empty() {
        return None;
    }
    // 1:53.456, 1'53.456, 0:01:53.456, 113.456
    let parts: Vec<&str> = s.split([':', '\'']).collect();
    let ms = match parts.as_slice() {
        [sec] => (sec.parse::<f64>().ok()? * 1000.0).round() as u32,
        [m, sec] => parse_time_ms(&format!(
            "{m}'{}",
            if sec.contains('.') {
                sec.to_string()
            } else {
                format!("{sec}.0")
            }
        ))?,
        [h, m, sec] => {
            h.parse::<u32>().ok()? * 3_600_000
                + parse_time_ms(&format!(
                    "{m}'{}",
                    if sec.contains('.') {
                        sec.to_string()
                    } else {
                        format!("{sec}.0")
                    }
                ))?
        }
        _ => return None,
    };
    (5_000..=1_800_000).contains(&ms).then_some(ms)
}

fn parse_lap_table(t: &Table) -> Option<Parsed> {
    let is_time_col = |c: &str| {
        c == "time"
            || c == "lap time"
            || c == "laptime"
            || c == "lap_time"
            || c.starts_with("lap time")
            || c == "tour"
            || c == "temps"
            || c == "temps au tour"
    };
    let header = t.header(|h| h.iter().any(|c| is_time_col(c)));
    let (start, time_i, h) = match header {
        Some((hi, h)) => (hi + 1, h.iter().position(|c| is_time_col(c))?, h),
        None => {
            // No header: the column where most cells read as lap times.
            let width = t.rows.iter().map(|r| r.len()).max()?;
            let best = (0..width).max_by_key(|&i| {
                t.rows
                    .iter()
                    .filter(|r| r.get(i).and_then(|c| lap_time(c)).is_some())
                    .count()
            })?;
            (0, best, Vec::new())
        }
    };
    let lap_i = col(&h, &["lap", "lap #", "lap no", "tour #", "#"]).filter(|i| *i != time_i);
    let rider_i = col(
        &h,
        &[
            "name",
            "rider",
            "driver",
            "pilote",
            "transponder",
            "competitor",
        ],
    );
    let speed_i = h
        .iter()
        .position(|c| c.contains("speed") || c.contains("vitesse"));
    let sector_i: Vec<Option<usize>> = (1..=4)
        .map(|k| {
            h.iter().position(|c| {
                *c == format!("s{k}")
                    || *c == format!("sector {k}")
                    || *c == format!("split {k}")
                    || *c == format!("secteur {k}")
            })
        })
        .collect();
    let mut p = Parsed {
        format: "Lap list",
        ..Default::default()
    };
    for r in t.rows.iter().skip(start) {
        let Some(ms) = r.get(time_i).and_then(|c| lap_time(c)) else {
            continue;
        };
        let mut sectors = [None; 4];
        for (k, i) in sector_i.iter().enumerate() {
            sectors[k] = i
                .and_then(|i| r.get(i))
                .and_then(|c| lap_time(c).or_else(|| num(c).map(|v| (v * 1000.0) as u32)));
        }
        p.lap_rows.push(LapRow {
            lap: lap_i
                .and_then(|i| r.get(i))
                .and_then(|c| c.trim().parse().ok()),
            time_ms: ms,
            sectors_ms: sectors,
            rider: rider_i
                .and_then(|i| r.get(i))
                .filter(|c| !c.is_empty())
                .cloned(),
            top_speed_kmh: speed_i
                .and_then(|i| r.get(i))
                .and_then(|c| num(c))
                .map(|v| v as f32),
        });
    }
    (p.lap_rows.len() >= 2).then_some(p)
}

// ---------------------------------------------------------------- stored session

/// A track-day session as kept on the rider's device and exported to a file.
/// Carries what a future public leaderboard needs to check a lap: where the
/// finish line is, the lap length, and the GPS trace of the best lap.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredSession {
    /// File format version.
    pub version: u32,
    pub id: String,
    pub circuit: String,
    pub rider: String,
    pub date: Option<String>,
    /// Source format (GPX, VBO...).
    pub source: String,
    pub laps: Vec<Lap>,
    /// Best lap trace `(lon, lat)`, from the finish line. Empty without GPS.
    #[serde(default)]
    pub layout: Vec<(f64, f64)>,
    #[serde(default)]
    pub splits: Option<Splits>,
    /// Finish line `(lon, lat)` and lap length: the circuit's identity.
    #[serde(default)]
    pub finish: Option<(f64, f64)>,
    #[serde(default)]
    pub length_m: Option<f64>,
    #[serde(default)]
    pub notes: String,
    /// Tyres, setup and feeling, written by the rider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logbook: Option<crate::logbook::Logbook>,
    /// Hours of the day the rider was out, UTC (`13.5` = 13:30), when the
    /// file's clock is absolute (GPX, NMEA, live).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_hours: Option<(f32, f32)>,
}

impl StoredSession {
    pub const VERSION: u32 = 1;

    pub fn from_track_day(td: TrackDay, id: String, circuit: String, rider: String) -> Self {
        let length_m = (td.layout.len() > 1)
            .then(|| crate::track::Track::from_lon_lat("x", "x", &td.layout).length_m);
        StoredSession {
            version: Self::VERSION,
            id,
            circuit,
            rider,
            date: td.date,
            source: td.format.to_string(),
            laps: td.laps,
            layout: td.layout,
            splits: td.splits,
            finish: td.finish,
            length_m,
            notes: String::new(),
            logbook: None,
            utc_hours: td.utc_hours,
        }
    }

    /// Same circuit when the finish lines are within 150 m and the laps
    /// within 3 % of each other (GPS noise, slightly different lines).
    pub fn same_circuit(&self, other: &StoredSession) -> bool {
        match (self.finish, other.finish, self.length_m, other.length_m) {
            (Some(a), Some(b), Some(la), Some(lb)) => {
                let k = a.1.to_radians().cos();
                let d =
                    ((a.0 - b.0).to_radians() * k).hypot((a.1 - b.1).to_radians()) * 6_371_000.0;
                d < 150.0 && (la - lb).abs() / la.max(lb) < 0.03
            }
            _ => false,
        }
    }
}

// ---------------------------------------------------------------- analysis

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackDay {
    pub format: &'static str,
    pub date: Option<String>,
    pub laps: Vec<Lap>,
    /// Fastest lap's trace as `(lon, lat)`, starting on the finish line.
    pub layout: Vec<(f64, f64)>,
    /// Sector lines placed by distance on the fastest lap (quarters).
    pub splits: Option<Splits>,
    /// Finish line position `(lon, lat)`.
    pub finish: Option<(f64, f64)>,
    pub warnings: Vec<String>,
    /// First and last fix as hours of the day, UTC.
    pub utc_hours: Option<(f32, f32)>,
}

#[derive(Clone, Copy)]
pub(crate) struct P {
    pub(crate) t: f64,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) v: f64, // m/s
    pub(crate) lat: f64,
    pub(crate) lon: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct Gate {
    x: f64,
    y: f64,
    hx: f64,
    hy: f64,
}

const GATE_HALF_WIDTH_M: f64 = 30.0;

/// Shortest lap kept: a small loop (a karting track, a pond on foot or by
/// bike) still times, while GPS noise around one spot does not.
pub(crate) const MIN_LAP_M: f64 = 150.0;

/// Speed (m/s) above which a point counts as riding: half the session's
/// 90th-percentile speed, kept between 4 and 40 km/h. A motorbike keeps the
/// 40 km/h it always had; a bicycle or a walk round a pond is timed too,
/// where a fixed 40 km/h never found the line.
pub(crate) fn moving_speed(speeds: impl Iterator<Item = f64>) -> f64 {
    let mut v: Vec<f64> = speeds.filter(|s| s.is_finite()).collect();
    if v.is_empty() {
        return 40.0 / 3.6;
    }
    v.sort_by(f64::total_cmp);
    let p90 = v[(v.len() * 9 / 10).min(v.len() - 1)];
    (0.5 * p90).clamp(4.0 / 3.6, 40.0 / 3.6)
}

/// Times at which the trace crosses `g` forwards, at least `min_gap` s apart.
pub(crate) fn crossings(pts: &[P], g: Gate, from: f64, to: f64, min_gap: f64) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b.t < from || a.t > to {
            continue;
        }
        let da = (a.x - g.x) * g.hx + (a.y - g.y) * g.hy;
        let db = (b.x - g.x) * g.hx + (b.y - g.y) * g.hy;
        if !(da < 0.0 && db >= 0.0) || (b.x - a.x).hypot(b.y - a.y) > 150.0 {
            continue;
        }
        let f = da / (da - db);
        let (x, y) = (a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f);
        let lateral = ((x - g.x) * -g.hy + (y - g.y) * g.hx).abs();
        if lateral > GATE_HALF_WIDTH_M {
            continue;
        }
        let t = a.t + (b.t - a.t) * f;
        if t < from || t > to || out.last().is_some_and(|l| t - l < min_gap) {
            continue;
        }
        out.push(t);
    }
    out
}

pub(crate) fn gate_at(pts: &[P], i: usize) -> Gate {
    let a = pts[i.saturating_sub(3)];
    let b = pts[(i + 3).min(pts.len() - 1)];
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let n = dx.hypot(dy).max(1e-9);
    Gate {
        x: pts[i].x,
        y: pts[i].y,
        hx: dx / n,
        hy: dy / n,
    }
}

fn local(fixes: &[Fix]) -> Vec<P> {
    const R: f64 = 6_371_000.0;
    let (lat0, lon0) = (fixes[0].lat, fixes[0].lon);
    let k = lat0.to_radians().cos();
    let mut pts: Vec<P> = fixes
        .iter()
        .map(|f| P {
            t: f.t,
            x: (f.lon - lon0).to_radians() * R * k,
            y: (f.lat - lat0).to_radians() * R,
            v: f.speed_kmh.unwrap_or(f64::NAN) / 3.6,
            lat: f.lat,
            lon: f.lon,
        })
        .collect();
    pts.sort_by(|a, b| a.t.total_cmp(&b.t));
    pts.dedup_by(|b, a| b.t <= a.t);
    // speed from positions where the file has none
    for i in 0..pts.len() {
        if pts[i].v.is_nan() {
            let a = pts[i.saturating_sub(2)];
            let b = pts[(i + 2).min(pts.len() - 1)];
            let dt = (b.t - a.t).max(1e-3);
            pts[i].v = (b.x - a.x).hypot(b.y - a.y) / dt;
        }
    }
    pts
}

/// Hours of the day of the first and last fix, for files whose clock is
/// UTC (GPX and NMEA times, the browser's clock when live).
fn utc_hours(p: &Parsed) -> Option<(f32, f32)> {
    let epoch_csv = p.format == "GPS CSV" && p.fixes.first().is_some_and(|f| is_epoch(f.t));
    if !(matches!(p.format, "GPX" | "NMEA" | "LIVE") || epoch_csv) {
        return None;
    }
    let (a, b) = (p.fixes.first()?.t, p.fixes.last()?.t);
    let start = (a.rem_euclid(86_400.0) / 3600.0) as f32;
    let end = (start + ((b - a) / 3600.0) as f32).min(24.0);
    Some((start, end))
}

/// Turns a parsed file into laps for one rider.
pub fn analyse(p: &Parsed, rider_number: u32, rider_name: &str) -> Result<TrackDay, TdError> {
    let mut out = TrackDay {
        format: p.format,
        date: p.date.clone(),
        utc_hours: utc_hours(p),
        ..Default::default()
    };
    if p.fixes.is_empty() {
        out.laps = p
            .lap_rows
            .iter()
            .enumerate()
            .map(|(i, r)| Lap {
                rider_number,
                rider_name: r.rider.clone().unwrap_or_else(|| rider_name.to_string()),
                lap_number: r.lap.unwrap_or(i as u32 + 1),
                lap_time_ms: Some(r.time_ms),
                sectors_ms: r.sectors_ms,
                top_speed_kmh: r.top_speed_kmh,
                run_number: Some(1),
                ..Default::default()
            })
            .collect();
        let riders: std::collections::BTreeSet<_> =
            p.lap_rows.iter().filter_map(|r| r.rider.clone()).collect();
        if riders.len() > 1 {
            // several riders in one list (transponder results): number them
            let names: Vec<String> = riders.into_iter().collect();
            for l in &mut out.laps {
                l.rider_number = names
                    .iter()
                    .position(|n| *n == l.rider_name)
                    .map_or(rider_number, |i| i as u32 + 1);
            }
        }
        out.warnings.push(
            "Lap times only: no GPS, so no circuit map or sector lines from this file.".into(),
        );
        flag_slow_laps(&mut out.laps);
        number_runs(&mut out.laps);
        return Ok(out);
    }

    let pts = local(&p.fixes);
    let fast = moving_speed(pts.iter().map(|q| q.v));
    let moving: Vec<usize> = (0..pts.len()).filter(|&i| pts[i].v > fast).collect();
    if moving.len() < 50 {
        return Err(TdError::NeverFast);
    }

    // Finish line: from the device's lap marks, else the most-crossed gate.
    let (gate, mut marks) = if p.lap_marks.len() >= 2 {
        let t0 = p.lap_marks[0];
        let i = pts.partition_point(|q| q.t < t0).min(pts.len() - 1);
        (gate_at(&pts, i), p.lap_marks.clone())
    } else {
        let step = (moving.len() / 80).max(1);
        let mut best: Option<(usize, f64, usize)> = None;
        for &i in moving.iter().step_by(step) {
            let n = crossings(&pts, gate_at(&pts, i), f64::MIN, f64::MAX, 20.0).len();
            let better = match best {
                None => true,
                Some((bn, bv, _)) => n > bn || (n == bn && pts[i].v > bv),
            };
            if better {
                best = Some((n, pts[i].v, i));
            }
        }
        let (_, _, i) = best.ok_or(TdError::NoFinishLine)?;
        let g = gate_at(&pts, i);
        (g, crossings(&pts, g, f64::MIN, f64::MAX, 20.0))
    };
    marks.sort_by(f64::total_cmp);
    if marks.len() < 2 {
        return Err(TdError::NoFullLap);
    }

    // Reference lap: the fastest one between two marks.
    let lap_spans: Vec<(f64, f64)> = marks.windows(2).map(|w| (w[0], w[1])).collect();
    let mut durations: Vec<f64> = lap_spans.iter().map(|(a, b)| b - a).collect();
    durations.sort_by(f64::total_cmp);
    let median = durations[durations.len() / 2];
    let (r0, r1) = *lap_spans
        .iter()
        .filter(|(a, b)| b - a > 0.6 * median)
        .min_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0)))
        .ok_or(TdError::NoFullLap)?;
    let ref_pts: Vec<P> = pts
        .iter()
        .copied()
        .filter(|q| q.t >= r0 && q.t <= r1)
        .collect();
    let mut cum = vec![0.0];
    for w in ref_pts.windows(2) {
        cum.push(cum.last().unwrap() + (w[1].x - w[0].x).hypot(w[1].y - w[0].y));
    }
    let lap_len = *cum.last().unwrap_or(&0.0);
    if lap_len < MIN_LAP_M {
        return Err(TdError::ShortLap);
    }
    out.layout = ref_pts.iter().map(|q| (q.lon, q.lat)).collect();
    out.finish = out.layout.first().copied();

    // Sector lines at each quarter of the reference lap.
    let fractions = [0.25, 0.5, 0.75];
    let sector_gates: Vec<Gate> = fractions
        .iter()
        .map(|f| {
            let i = cum
                .partition_point(|d| *d < f * lap_len)
                .min(ref_pts.len() - 1);
            gate_at(&ref_pts, i)
        })
        .collect();
    out.splits = Some(fractions);
    let _ = gate;

    for (k, (a, b)) in lap_spans.iter().enumerate() {
        let time = b - a;
        if time < 0.6 * median {
            out.warnings.push(format!(
                "lap {} skipped: {:.1} s is too short (GPS glitch near the line?)",
                k + 1,
                time
            ));
            continue;
        }
        let mut sectors = [None; 4];
        let mut prev = *a;
        let mut ok = true;
        for (s, g) in sector_gates.iter().enumerate() {
            match crossings(&pts, *g, prev, *b, 0.0).first() {
                Some(t) => {
                    sectors[s] = Some(((t - prev) * 1000.0).round() as u32);
                    prev = *t;
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            sectors[3] = Some(((b - prev) * 1000.0).round() as u32);
        } else {
            sectors = [None; 4];
        }
        let top = pts
            .iter()
            .filter(|q| q.t >= *a && q.t <= *b)
            .map(|q| q.v * 3.6)
            .fold(0.0, f64::max);
        out.laps.push(Lap {
            rider_number,
            rider_name: rider_name.to_string(),
            lap_number: k as u32 + 1,
            lap_time_ms: Some((time * 1000.0).round() as u32),
            sectors_ms: sectors,
            top_speed_kmh: Some(top as f32),
            run_number: Some(1),
            ..Default::default()
        });
    }
    flag_slow_laps(&mut out.laps);
    number_runs(&mut out.laps);
    Ok(out)
}

/// Laps much slower than the median (pit stop, red flag, traffic) are marked
/// as pit laps so the pace analysis leaves them out.
pub(crate) fn flag_slow_laps(laps: &mut [Lap]) {
    let mut times: Vec<u32> = laps.iter().filter_map(|l| l.lap_time_ms).collect();
    if times.is_empty() {
        return;
    }
    times.sort_unstable();
    let median = times[times.len() / 2] as f64;
    for l in laps {
        if l.lap_time_ms.is_some_and(|t| t as f64 > 1.35 * median) {
            l.is_pit = true;
        }
    }
}

/// A track day is a series of short runs: a new run starts after a pit lap.
pub(crate) fn number_runs(laps: &mut [Lap]) {
    let mut run = 1;
    for l in laps {
        l.run_number = Some(run);
        if l.is_pit {
            run += 1;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn logger_dates_read_as_iso() {
        assert_eq!(loose_date("2026-06-14").as_deref(), Some("2026-06-14"));
        assert_eq!(loose_date("14/06/2026").as_deref(), Some("2026-06-14"));
        assert_eq!(
            loose_date("Saturday, June 14, 2026").as_deref(),
            Some("2026-06-14")
        );
        assert_eq!(loose_date("\"14 jun 2026\"").as_deref(), Some("2026-06-14"));
        assert_eq!(loose_date("10:12 AM"), None);
        assert_eq!(loose_date(""), None);
        assert_eq!(civil_from_days(0), "1970-01-01");
        assert_eq!(civil_from_days(20_618), "2026-06-14");
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), "2024-02-29");
    }

    /// An oval with a straight, ridden at a varying speed, sampled at 10 Hz.
    pub(crate) fn synthetic_fixes(laps: usize) -> Vec<Fix> {
        let (lat0, lon0): (f64, f64) = (45.0, 7.0);
        let k = lat0.to_radians().cos();
        let mut fixes = Vec::new();
        let mut t = 1_000.0;
        let mut s = 0.0f64; // distance along the oval
        let perimeter = 2.0 * 600.0 + 2.0 * std::f64::consts::PI * 150.0;
        while s < perimeter * laps as f64 + 200.0 {
            let lap_s = s % perimeter;
            let (x, y) = if lap_s < 600.0 {
                (lap_s - 300.0, -150.0)
            } else if lap_s < 600.0 + std::f64::consts::PI * 150.0 {
                let a = (lap_s - 600.0) / 150.0 - std::f64::consts::FRAC_PI_2;
                (300.0 + 150.0 * a.cos(), 150.0 * a.sin())
            } else if lap_s < 1200.0 + std::f64::consts::PI * 150.0 {
                (
                    300.0 - (lap_s - 600.0 - std::f64::consts::PI * 150.0),
                    150.0,
                )
            } else {
                let a = (lap_s - 1200.0 - std::f64::consts::PI * 150.0) / 150.0
                    + std::f64::consts::FRAC_PI_2;
                (-300.0 + 150.0 * a.cos(), 150.0 * a.sin())
            };
            let v = if lap_s < 600.0 || (lap_s > 1071.0 && lap_s < 1671.0) {
                50.0
            } else {
                25.0
            };
            fixes.push(Fix {
                t,
                lat: lat0 + (y / 6_371_000.0).to_degrees(),
                lon: lon0 + (x / (6_371_000.0 * k)).to_degrees(),
                speed_kmh: Some(v * 3.6),
            });
            s += v * 0.1;
            t += 0.1;
        }
        fixes
    }

    fn gpx(fixes: &[Fix]) -> String {
        let mut s = String::from("<?xml version=\"1.0\"?><gpx version=\"1.1\"><trk><trkseg>\n");
        for f in fixes {
            let secs = f.t;
            s += &format!(
                "<trkpt lat=\"{:.8}\" lon=\"{:.8}\"><time>2026-05-12T09:{:02}:{:06.3}Z</time></trkpt>\n",
                f.lat,
                f.lon,
                (secs / 60.0) as u32 % 60,
                secs % 60.0
            );
        }
        s + "</trkseg></trk></gpx>"
    }

    #[test]
    fn oval_laps_from_gps_without_finish_line() {
        let fixes = synthetic_fixes(5);
        let td = analyse(
            &Parsed {
                format: "test",
                fixes,
                ..Default::default()
            },
            1,
            "Me",
        )
        .unwrap();
        assert!(
            td.laps.len() >= 4,
            "{} laps, {:?}",
            td.laps.len(),
            td.warnings
        );
        // perimeter 2142.5 m: 1200 m at 50 m/s + 942.5 m at 25 m/s = 61.7 s
        for l in &td.laps {
            let t = l.lap_time_ms.unwrap();
            assert!((t as i64 - 61_699).abs() < 150, "{t}");
            assert!(
                l.sectors_ms.iter().all(Option::is_some),
                "{:?}",
                l.sectors_ms
            );
            let sum: u32 = l.sectors_ms.iter().map(|s| s.unwrap()).sum();
            assert!(sum.abs_diff(t) <= 2);
        }
        assert!(td.layout.len() > 400);
        assert!((td.laps[0].top_speed_kmh.unwrap() - 180.0).abs() < 1.0);
    }

    #[test]
    fn gpx_round_trip() {
        let fixes = synthetic_fixes(3);
        let p = parse(&gpx(&fixes)).unwrap();
        assert_eq!(p.format, "GPX");
        assert_eq!(p.date.as_deref(), Some("2026-05-12"));
        assert_eq!(p.fixes.len(), fixes.len());
        let td = analyse(&p, 7, "Me").unwrap();
        assert!(td.laps.len() >= 2);
        // the session's hours, UTC, for the weather
        let (a, b) = td.utc_hours.unwrap();
        assert!((9.0..10.0).contains(&a) && b > a && b < 10.5, "{a} {b}");
    }

    #[test]
    fn nmea_and_vbo_positions() {
        let nmea = "$GPRMC,093107.20,A,4530.000,N,00712.000,E,97.2,90.0,120526,,,A*6C\n".repeat(60);
        let p = parse(&nmea).unwrap();
        assert_eq!(p.format, "NMEA");
        assert!((p.fixes[0].lat - 45.5).abs() < 1e-9 && (p.fixes[0].lon - 7.2).abs() < 1e-9);
        assert!((p.fixes[0].speed_kmh.unwrap() - 180.0).abs() < 0.1);
        assert_eq!(p.date.as_deref(), Some("2026-05-12"));

        let mut vbo = String::from(
            "File created on 12/05/2026\n\n[header]\nsatellites\ntime\nlatitude\nlongitude\nvelocity kmh\n\n[column names]\nsats time lat long velocity\n\n[data]\n",
        );
        for i in 0..60 {
            vbo += &format!("010 093107.{:02} +02730.00000 -00432.00000 180.0\n", i);
        }
        let p = parse(&vbo).unwrap();
        assert_eq!(p.format, "VBO");
        assert!((p.fixes[0].lat - 45.5).abs() < 1e-9, "{}", p.fixes[0].lat);
        assert!((p.fixes[0].lon - 7.2).abs() < 1e-9, "{}", p.fixes[0].lon); // west-positive minutes
    }

    #[test]
    fn gps_csv_with_lap_column() {
        let fixes = synthetic_fixes(3);
        let mut csv = String::from(
            "This file is created using RaceChrono\nFormat,3\n\nTime (s),Lap (#),Latitude (deg),Longitude (deg),Speed (m/s)\n",
        );
        let mut lap = 0;
        for (i, f) in fixes.iter().enumerate() {
            if i % 617 == 0 {
                lap += 1;
            }
            csv += &format!(
                "{:.2},{lap},{:.8},{:.8},{:.2}\n",
                f.t,
                f.lat,
                f.lon,
                f.speed_kmh.unwrap() / 3.6
            );
        }
        let p = parse(&csv).unwrap();
        assert_eq!(p.format, "GPS CSV");
        assert_eq!(p.lap_marks.len(), lap - 1);
        assert!((p.fixes[0].speed_kmh.unwrap() - 180.0).abs() < 0.1);
    }

    #[test]
    fn transponder_lap_lists() {
        let pasted = "Lap\tTime\tDiff\tSpeed\n1\t1:58.123\t\t\n2\t1:55.001\t-3.122\t142.1\n3\t1:54.870\t-0.131\t143.0\n4\t2:40.000\t\t\n";
        let p = parse(pasted).unwrap();
        assert_eq!(p.format, "Lap list");
        assert_eq!(p.lap_rows.len(), 4);
        let td = analyse(&p, 1, "Me").unwrap();
        assert_eq!(td.laps[2].lap_time_ms, Some(114_870));
        assert!(td.laps[3].is_pit);
        assert_eq!(td.laps[3].run_number, Some(1));
        assert_eq!(td.laps[1].top_speed_kmh, Some(142.1));

        let no_header = "1,0:01:58.1\n2,0:01:55.0\n3,0:01:54.9\n";
        let p = parse(no_header).unwrap();
        assert_eq!(
            p.lap_rows.iter().map(|r| r.time_ms).collect::<Vec<_>>(),
            vec![118_100, 115_000, 114_900]
        );

        let riders =
            "Pos;Name;Lap;Lap time\n1;Alex;1;1:40.000\n2;Sam;1;1:41.000\n3;Alex;2;1:39.500\n";
        let td = analyse(&parse(riders).unwrap(), 1, "Me").unwrap();
        assert_eq!(td.laps.iter().filter(|l| l.rider_name == "Alex").count(), 2);
        assert_ne!(td.laps[0].rider_number, td.laps[1].rider_number);
    }

    #[test]
    fn rejects_unknown() {
        assert!(parse("hello\nworld").is_err());
    }
}
