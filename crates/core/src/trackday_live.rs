//! Live lap timing for a track day. GPS fixes arrive one at a time, from the
//! phone's GPS, a logger, or a file replayed as if it were live. The rider
//! gets the running lap time, sectors, last and best laps, and the delta to
//! their best lap at the same point of the track.
//!
//! The finish line comes from a saved session of the same circuit when there
//! is one. Otherwise it is found from the trace itself after a few laps, with
//! the same analysis as for files ([`crate::trackday::analyse`]).

use crate::Lap;
use crate::trackday::{
    Fix, Gate, P, Parsed, StoredSession, TdError, TrackDay, analyse, crossings, flag_slow_laps,
    gate_at, number_runs,
};

const R: f64 = 6_371_000.0;
/// Two finish-line crossings closer than this are the same one.
const MIN_LAP_S: f64 = 20.0;
/// Look for the finish line every this many fixes until it is found.
const FIND_EVERY: usize = 10;
/// A saved circuit is used when its finish line is this close (m).
const SAVED_RADIUS_M: f64 = 3_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    /// No GPS fix yet.
    WaitingForGps,
    /// Riding, but the finish line is not known yet (first laps).
    FindingLine,
    /// Laps are timed.
    Timing,
}

/// What the live screen shows (and what is shared with the pits).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LiveStatus {
    pub state: LiveState,
    /// Lap being ridden, from 1. 0 = out lap, before the first crossing.
    pub lap: u32,
    /// Running time of the current lap.
    pub lap_ms: Option<u32>,
    /// Sectors already done in the current lap.
    pub sectors_ms: [Option<u32>; 4],
    /// Sector being ridden, 0 to 3.
    pub sector: usize,
    /// Time against the best lap at the same distance. Negative = ahead.
    pub delta_ms: Option<i32>,
    pub last_ms: Option<u32>,
    pub best_ms: Option<u32>,
    pub best_sectors_ms: [Option<u32>; 4],
    pub speed_kmh: Option<f64>,
    /// Last position `(lon, lat)`.
    pub position: Option<(f64, f64)>,
    /// The finish line came from a saved session of this circuit.
    pub line_from_saved: bool,
}

struct Reference {
    gate: Gate,
    sectors: [Gate; 3],
    layout: Vec<(f64, f64)>,
    from_saved: bool,
}

/// The best lap's trace, to compare the current lap with.
struct Best {
    pts: Vec<P>,
    t0: f64,
}

pub struct LiveRun {
    rider_number: u32,
    rider_name: String,
    /// `(lat0, lon0, cos lat0)` of the local metric frame.
    origin: Option<(f64, f64, f64)>,
    fixes: Vec<Fix>,
    pts: Vec<P>,
    saved: Vec<Vec<(f64, f64)>>,
    reference: Option<Reference>,
    marks: Vec<f64>,
    cur_sectors: Vec<f64>,
    laps: Vec<Lap>,
    best: Option<Best>,
    best_idx: usize,
    delta_ms: Option<i32>,
    since_try: usize,
}

impl LiveRun {
    /// `saved`: the rider's saved sessions; one of the same circuit gives the
    /// finish line from the first crossing.
    pub fn new(rider_number: u32, rider_name: &str, saved: &[StoredSession]) -> Self {
        LiveRun {
            rider_number,
            rider_name: rider_name.to_string(),
            origin: None,
            fixes: Vec::new(),
            pts: Vec::new(),
            saved: saved
                .iter()
                .filter(|s| s.layout.len() > 10)
                .map(|s| s.layout.clone())
                .collect(),
            reference: None,
            marks: Vec::new(),
            cur_sectors: Vec::new(),
            laps: Vec::new(),
            best: None,
            best_idx: 0,
            delta_ms: None,
            since_try: 0,
        }
    }

    fn to_local(&self, lon: f64, lat: f64) -> (f64, f64) {
        let (lat0, lon0, k) = self.origin.expect("origin is set by the first fix");
        (
            (lon - lon0).to_radians() * R * k,
            (lat - lat0).to_radians() * R,
        )
    }

    /// Adds one fix. Fixes must come in time order; older ones are ignored.
    pub fn push(&mut self, fix: Fix) {
        if self.fixes.last().is_some_and(|l| fix.t <= l.t) {
            return;
        }
        if self.origin.is_none() {
            self.origin = Some((fix.lat, fix.lon, fix.lat.to_radians().cos()));
        }
        let (x, y) = self.to_local(fix.lon, fix.lat);
        let v = match (fix.speed_kmh, self.pts.last()) {
            (Some(s), _) => s / 3.6,
            (None, Some(a)) => (x - a.x).hypot(y - a.y) / (fix.t - a.t).max(1e-3),
            (None, None) => 0.0,
        };
        self.fixes.push(fix);
        self.pts.push(P {
            t: fix.t,
            x,
            y,
            v,
            lat: fix.lat,
            lon: fix.lon,
        });

        if self.reference.is_none() {
            self.find_line();
            return;
        }
        let n = self.pts.len();
        if n >= 2 {
            self.step(n - 1);
        }
        self.update_delta();
    }

    /// Looks for the finish line: a saved session nearby, else the trace.
    fn find_line(&mut self) {
        let here = *self.pts.last().unwrap();
        let near = self.saved.iter().find(|l| {
            let (x, y) = self.to_local(l[0].0, l[0].1);
            (x - here.x).hypot(y - here.y) < SAVED_RADIUS_M
        });
        if let Some(layout) = near.cloned() {
            self.set_reference(layout, true);
            return;
        }
        self.since_try += 1;
        let threshold = crate::trackday::moving_speed(self.pts.iter().map(|p| p.v));
        let fast = self.pts.iter().filter(|p| p.v > threshold).count();
        if self.since_try < FIND_EVERY || fast < 50 {
            return;
        }
        self.since_try = 0;
        let parsed = Parsed {
            format: "LIVE",
            fixes: self.fixes.clone(),
            ..Default::default()
        };
        if let Ok(td) = analyse(&parsed, self.rider_number, &self.rider_name)
            && td.layout.len() > 10
        {
            self.set_reference(td.layout, false);
            // time the laps already ridden
            for i in 1..self.pts.len() {
                self.step(i);
            }
            self.update_delta();
        }
    }

    fn set_reference(&mut self, layout: Vec<(f64, f64)>, from_saved: bool) {
        let ref_pts: Vec<P> = layout
            .iter()
            .enumerate()
            .map(|(i, &(lon, lat))| {
                let (x, y) = self.to_local(lon, lat);
                P {
                    t: i as f64,
                    x,
                    y,
                    v: 0.0,
                    lat,
                    lon,
                }
            })
            .collect();
        let cum = cumulative(&ref_pts);
        let len = *cum.last().unwrap();
        let at = |f: f64| {
            let i = cum.partition_point(|d| *d < f * len).min(ref_pts.len() - 1);
            gate_at(&ref_pts, i)
        };
        self.reference = Some(Reference {
            gate: gate_at(&ref_pts, 0),
            sectors: [at(0.25), at(0.5), at(0.75)],
            layout,
            from_saved,
        });
    }

    /// Checks the segment ending at point `i` for line crossings.
    fn step(&mut self, i: usize) {
        let Some(r) = &self.reference else { return };
        let seg = [self.pts[i - 1], self.pts[i]];
        let (gate, sectors) = (r.gate, r.sectors);
        if let Some(&t) = crossings(&seg, gate, f64::MIN, f64::MAX, 0.0).first()
            && self.marks.last().is_none_or(|l| t - l >= MIN_LAP_S)
        {
            if let Some(&start) = self.marks.last() {
                self.complete_lap(start, t);
            }
            self.marks.push(t);
            self.cur_sectors.clear();
            self.best_idx = 0;
            return;
        }
        if !self.marks.is_empty() && self.cur_sectors.len() < 3 {
            let g = sectors[self.cur_sectors.len()];
            if let Some(&t) = crossings(&seg, g, f64::MIN, f64::MAX, 0.0).first() {
                self.cur_sectors.push(t);
            }
        }
    }

    fn complete_lap(&mut self, start: f64, end: f64) {
        let ms = |s: f64| (s * 1000.0).round() as u32;
        let mut sectors = [None; 4];
        if self.cur_sectors.len() == 3 {
            let mut prev = start;
            for (k, &t) in self.cur_sectors.iter().enumerate() {
                sectors[k] = Some(ms(t - prev));
                prev = t;
            }
            sectors[3] = Some(ms(end - prev));
        }
        let lap_pts: Vec<P> = self
            .pts
            .iter()
            .copied()
            .filter(|p| p.t >= start && p.t <= end)
            .collect();
        let top = lap_pts.iter().map(|p| p.v * 3.6).fold(0.0, f64::max);
        self.laps.push(Lap {
            rider_number: self.rider_number,
            rider_name: self.rider_name.clone(),
            lap_number: self.laps.len() as u32 + 1,
            lap_time_ms: Some(ms(end - start)),
            sectors_ms: sectors,
            top_speed_kmh: Some(top as f32),
            ..Default::default()
        });
        for l in &mut self.laps {
            l.is_pit = false;
        }
        flag_slow_laps(&mut self.laps);
        number_runs(&mut self.laps);
        let this = self.laps.last().unwrap();
        let is_best = !this.is_pit
            && self
                .laps
                .iter()
                .filter(|l| !l.is_pit)
                .all(|l| l.lap_time_ms >= this.lap_time_ms);
        if is_best && lap_pts.len() > 3 {
            self.best = Some(Best {
                pts: lap_pts,
                t0: start,
            });
        }
    }

    /// Delta to the best lap: where the rider is along the best lap's
    /// trace, and how long the best lap took to get there.
    fn update_delta(&mut self) {
        self.delta_ms = None;
        let (Some(best), Some(&start), Some(p)) = (&self.best, self.marks.last(), self.pts.last())
        else {
            return;
        };
        // search forward from the last match, so a nearby part of the
        // track never takes over
        let n = best.pts.len();
        let lo = self.best_idx.saturating_sub(2);
        let hi = (self.best_idx + n / 4 + 2).min(n - 1);
        let mut found: Option<(f64, f64, usize)> = None; // (dist, time, i)
        for i in lo..hi {
            let (a, b) = (best.pts[i], best.pts[i + 1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len2 = (dx * dx + dy * dy).max(1e-9);
            let f = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
            let d = (a.x + dx * f - p.x).hypot(a.y + dy * f - p.y);
            if found.is_none_or(|(bd, _, _)| d < bd) {
                found = Some((d, a.t + (b.t - a.t) * f, i));
            }
        }
        if let Some((d, t, i)) = found
            && d < 50.0
        {
            self.best_idx = i;
            let elapsed = p.t - start;
            self.delta_ms = Some(((elapsed - (t - best.t0)) * 1000.0).round() as i32);
        }
    }

    pub fn status(&self) -> LiveStatus {
        let last = self.pts.last();
        let state = match (last, &self.reference) {
            (None, _) => LiveState::WaitingForGps,
            (Some(_), None) => LiveState::FindingLine,
            (Some(_), Some(_)) => LiveState::Timing,
        };
        let start = self.marks.last().copied();
        let mut sectors_ms = [None; 4];
        if let Some(s) = start {
            let mut prev = s;
            for (k, &t) in self.cur_sectors.iter().enumerate() {
                sectors_ms[k] = Some(((t - prev) * 1000.0).round() as u32);
                prev = t;
            }
        }
        let mut best_sectors_ms = [None; 4];
        for l in self.laps.iter().filter(|l| !l.is_pit) {
            for (b, s) in best_sectors_ms.iter_mut().zip(l.sectors_ms) {
                if let Some(s) = s
                    && b.is_none_or(|x| s < x)
                {
                    *b = Some(s);
                }
            }
        }
        LiveStatus {
            state,
            lap: if start.is_some() {
                self.laps.len() as u32 + 1
            } else {
                0
            },
            lap_ms: start
                .zip(last)
                .map(|(s, p)| ((p.t - s) * 1000.0).round() as u32),
            sectors_ms,
            sector: self.cur_sectors.len(),
            delta_ms: self.delta_ms,
            last_ms: self.laps.last().and_then(|l| l.lap_time_ms),
            best_ms: self.laps.iter().filter_map(|l| l.lap_time_ms).min(),
            best_sectors_ms,
            speed_kmh: last.map(|p| p.v * 3.6),
            position: last.map(|p| (p.lon, p.lat)),
            line_from_saved: self.reference.as_ref().is_some_and(|r| r.from_saved),
        }
    }

    /// Laps completed so far.
    pub fn laps(&self) -> &[Lap] {
        &self.laps
    }

    /// Circuit drawn from the reference lap `(lon, lat)`, once known.
    pub fn layout(&self) -> &[(f64, f64)] {
        self.reference.as_ref().map_or(&[], |r| &r.layout)
    }

    /// The trace ridden so far `(lon, lat)`, every `step`-th fix.
    pub fn trace(&self, step: usize) -> Vec<(f64, f64)> {
        self.pts
            .iter()
            .step_by(step.max(1))
            .map(|p| (p.lon, p.lat))
            .collect()
    }

    pub fn fix_count(&self) -> usize {
        self.fixes.len()
    }

    /// Ends the session: the whole trace analysed like a file, with the
    /// laps cut where they were timed live.
    pub fn finish(&self) -> Result<TrackDay, TdError> {
        let parsed = Parsed {
            format: "LIVE",
            fixes: self.fixes.clone(),
            lap_marks: if self.marks.len() >= 2 {
                self.marks.clone()
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        analyse(&parsed, self.rider_number, &self.rider_name)
    }
}

fn cumulative(pts: &[P]) -> Vec<f64> {
    let mut cum = vec![0.0];
    for w in pts.windows(2) {
        cum.push(cum.last().unwrap() + (w[1].x - w[0].x).hypot(w[1].y - w[0].y));
    }
    cum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackday::tests::synthetic_fixes;

    fn ride(run: &mut LiveRun, fixes: &[Fix]) {
        for f in fixes {
            run.push(*f);
        }
    }

    #[test]
    fn finds_the_line_and_times_laps_like_the_file_analysis() {
        let fixes = synthetic_fixes(6);
        let mut run = LiveRun::new(7, "Me", &[]);
        assert_eq!(run.status().state, LiveState::WaitingForGps);
        ride(&mut run, &fixes[..50]);
        assert_eq!(run.status().state, LiveState::FindingLine);
        ride(&mut run, &fixes[50..]);
        let st = run.status();
        assert_eq!(st.state, LiveState::Timing);
        assert!(!st.line_from_saved);

        let file = analyse(
            &Parsed {
                format: "GPX",
                fixes: fixes.clone(),
                ..Default::default()
            },
            7,
            "Me",
        )
        .unwrap();
        assert!(run.laps().len() >= file.laps.len() - 1, "{:?}", run.laps());
        let want = file.laps[1].lap_time_ms.unwrap() as i64;
        for l in run.laps() {
            assert!((l.lap_time_ms.unwrap() as i64 - want).abs() < 100, "{l:?}");
            assert!(l.sectors_ms.iter().all(Option::is_some), "{l:?}");
        }
        // identical laps: the delta to the best stays near zero
        assert!(st.delta_ms.unwrap().abs() < 300, "{:?}", st.delta_ms);
        assert!(st.best_sectors_ms.iter().all(Option::is_some));

        let td = run.finish().unwrap();
        assert!(td.laps.len() >= run.laps().len());
    }

    #[test]
    fn saved_circuit_gives_the_line_from_the_first_crossing() {
        let fixes = synthetic_fixes(4);
        let td = analyse(
            &Parsed {
                format: "GPX",
                fixes: fixes.clone(),
                ..Default::default()
            },
            1,
            "Me",
        )
        .unwrap();
        let saved = StoredSession::from_track_day(td, "a".into(), "Oval".into(), "Me".into());
        let mut run = LiveRun::new(1, "Me", &[saved]);
        ride(&mut run, &fixes[..3]);
        let st = run.status();
        assert_eq!(st.state, LiveState::Timing);
        assert!(st.line_from_saved);
        ride(&mut run, &fixes[3..]);
        assert_eq!(run.laps().len(), 4, "{:?}", run.laps());
    }

    /// Laps of a small pond by bike: a 420 m loop at about 15 km/h, one fix
    /// a second without speed, with a few metres of GPS scatter.
    fn pond_fixes(laps: usize, kmh: f64) -> Vec<Fix> {
        let (lat0, lon0): (f64, f64) = (48.8, 2.3);
        let k = lat0.to_radians().cos();
        let r = 420.0 / (2.0 * std::f64::consts::PI);
        let v = kmh / 3.6;
        let mut seed = 7u64;
        let mut noise = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 8.0
        };
        let total = laps as f64 * 420.0 + 60.0;
        (0..)
            .map(|i| i as f64)
            .take_while(|t| t * v < total)
            .map(|t| {
                let a = t * v / r;
                let (x, y) = (r * a.cos() + noise(), r * a.sin() + noise());
                Fix {
                    t: 100.0 + t,
                    lat: lat0 + (y / R).to_degrees(),
                    lon: lon0 + (x / (R * k)).to_degrees(),
                    speed_kmh: None,
                }
            })
            .collect()
    }

    #[test]
    fn laps_of_a_pond_by_bike_are_timed() {
        let fixes = pond_fixes(6, 15.0);
        let mut run = LiveRun::new(1, "Me", &[]);
        ride(&mut run, &fixes);
        assert_eq!(run.status().state, LiveState::Timing);
        let t: Vec<u32> = run.laps().iter().map(|l| l.lap_time_ms.unwrap()).collect();
        // laps already ridden are timed once the line is found
        assert!(t.len() >= 5, "{t:?}");
        let want = 420.0 / (15.0 / 3.6) * 1000.0;
        for ms in &t {
            assert!((*ms as f64 - want).abs() < 0.08 * want, "{t:?} vs {want}");
        }
    }

    #[test]
    fn a_motorbike_still_ignores_the_slow_parts() {
        assert!(
            (crate::trackday::moving_speed([50.0f64; 10].into_iter()) - 40.0 / 3.6).abs() < 1e-9
        );
        assert!((crate::trackday::moving_speed([0.3f64; 10].into_iter()) - 4.0 / 3.6).abs() < 1e-9);
    }

    #[test]
    fn phone_gps_at_one_hertz_is_close_enough() {
        // a phone gives about one fix per second, without speed
        let fixes: Vec<Fix> = synthetic_fixes(6)
            .into_iter()
            .step_by(10)
            .map(|f| Fix {
                speed_kmh: None,
                ..f
            })
            .collect();
        let mut run = LiveRun::new(1, "Me", &[]);
        ride(&mut run, &fixes);
        let laps = run.laps();
        assert!(laps.len() >= 3, "{laps:?}");
        let t: Vec<u32> = laps.iter().map(|l| l.lap_time_ms.unwrap()).collect();
        let (min, max) = (t.iter().min().unwrap(), t.iter().max().unwrap());
        assert!(max - min < 400, "{t:?}");
    }
}
