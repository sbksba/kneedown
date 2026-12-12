//! Live data pushed by engineers (timing system, logger, simulator...).
//!
//! The injector sends small JSON events (see docs/LIVE.md). Unlike the public
//! feed, they carry sector times and optionally GPS, so the live map can show
//! the fastest rider per sector and, with GPS, real positions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    Lap,
    live::{LiveRiderView, LiveSnapshot},
    replay::{SectorBest, Splits},
    track::Track,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveEvent {
    /// Starts a live session. Sending the same session again keeps the state
    /// (safe on reconnect); a different one, or `restart: true`, resets it.
    Session {
        event_short: String,
        #[serde(default)]
        event_name: Option<String>,
        #[serde(default)]
        year: Option<u32>,
        session: String,
        #[serde(default)]
        category: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        restart: bool,
    },
    /// Rider details (optional: unknown riders appear as `#<number>`).
    Rider {
        rider_number: u32,
        rider_name: String,
        #[serde(default)]
        team: Option<String>,
    },
    /// Sector `sector` (1-4) of lap `lap` completed at `t_ms` in `time_ms`.
    /// Sector 4 completes the lap.
    Sector {
        t_ms: u64,
        rider_number: u32,
        lap: u32,
        sector: u8,
        time_ms: u32,
        /// Official lap time when sector 4 completes (else the 4 sectors are added up).
        #[serde(default)]
        lap_time_ms: Option<u32>,
        #[serde(default)]
        cancelled: bool,
        #[serde(default)]
        top_speed_kmh: Option<f32>,
    },
    /// Where the rider is: GPS (`lat`, `lon`) or `fraction` of the lap (0 = finish line).
    Position {
        t_ms: u64,
        rider_number: u32,
        #[serde(default)]
        lat: Option<f64>,
        #[serde(default)]
        lon: Option<f64>,
        #[serde(default)]
        fraction: Option<f64>,
        #[serde(default)]
        speed_kmh: Option<f64>,
    },
    Pit {
        t_ms: u64,
        rider_number: u32,
        in_pit: bool,
    },
    Tyres {
        rider_number: u32,
        #[serde(default)]
        front: Option<String>,
        #[serde(default)]
        rear: Option<String>,
    },
    /// The session is over: the state stays visible until the next `session`.
    End,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub event_short: String,
    pub event_name: Option<String>,
    pub year: Option<u32>,
    pub session: String,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PushRider {
    pub name: Option<String>,
    pub team: Option<String>,
    pub laps: Vec<Lap>,
    current: [Option<u32>; 4],
    current_cancelled: bool,
    current_top_speed: Option<f32>,
    /// `(session ms, distance in laps)` of the last timing line crossed.
    last_crossing: Option<(u64, f64)>,
    /// Session ms at each timing line, by line index `(lap - 1) * 4 + sector - 1`.
    lines: BTreeMap<u32, u64>,
    /// Latest time seen for each sector, to pace the interpolation.
    sector_pace: [Option<u32>; 4],
    fix: Option<(u64, f64, Option<f64>)>,
    in_pit: bool,
    front: Option<String>,
    rear: Option<String>,
}

/// GPS fixes further than this from the line are ignored (pit lane, paddock).
const MAX_FIX_DISTANCE_M: f64 = 60.0;
/// A GPS fix older than this falls back on timing.
const FIX_TTL_MS: u64 = 3_000;
const MAX_SECTOR_PROGRESS: f64 = 0.98;

#[derive(Debug, Clone, Default)]
pub struct PushSession {
    pub meta: SessionMeta,
    pub riders: BTreeMap<u32, PushRider>,
    pub best: [Option<SectorBest>; 4],
    pub ended: bool,
    last_t_ms: u64,
}

impl PushSession {
    pub fn new(meta: SessionMeta) -> Self {
        Self {
            meta,
            ..Default::default()
        }
    }

    pub fn last_t_ms(&self) -> u64 {
        self.last_t_ms
    }

    /// Applies one event. `track` (if known) places GPS fixes; `splits` are
    /// the sector lines as lap fractions.
    pub fn apply(
        &mut self,
        ev: LiveEvent,
        splits: Splits,
        track: Option<&Track>,
    ) -> Result<(), String> {
        let bounds = [splits[0], splits[1], splits[2], 1.0];
        match ev {
            LiveEvent::Session { .. } => {
                return Err("session events are handled by the server".into());
            }
            LiveEvent::End => self.ended = true,
            LiveEvent::Rider {
                rider_number,
                rider_name,
                team,
            } => {
                let r = self.riders.entry(rider_number).or_default();
                r.name = Some(rider_name);
                r.team = team.or(r.team.take());
            }
            LiveEvent::Tyres {
                rider_number,
                front,
                rear,
            } => {
                let r = self.riders.entry(rider_number).or_default();
                r.front = front.or(r.front.take());
                r.rear = rear.or(r.rear.take());
            }
            LiveEvent::Pit {
                t_ms,
                rider_number,
                in_pit,
            } => {
                self.riders.entry(rider_number).or_default().in_pit = in_pit;
                self.last_t_ms = self.last_t_ms.max(t_ms);
            }
            LiveEvent::Sector {
                t_ms,
                rider_number,
                lap,
                sector,
                time_ms,
                lap_time_ms,
                cancelled,
                top_speed_kmh,
            } => {
                if !(1..=4).contains(&sector) || lap == 0 {
                    return Err(format!(
                        "rider #{rider_number}: sector must be 1-4 and lap start at 1"
                    ));
                }
                let k = sector as usize - 1;
                let distance = (lap - 1) as f64 + bounds[k];
                let r = self.riders.entry(rider_number).or_default();
                if r.last_crossing.is_some_and(|(_, d)| distance <= d + 1e-9) {
                    return Err(format!(
                        "rider #{rider_number}: lap {lap} sector {sector} is out of order or repeated"
                    ));
                }
                if r.last_crossing.is_none()
                    || distance - r.last_crossing.unwrap().1 > bounds[k] + 1e-9
                {
                    // A gap (first event, or missed events): start a clean lap record.
                    r.current = [None; 4];
                    r.current_cancelled = false;
                }
                r.last_crossing = Some((t_ms, distance));
                r.lines.insert((lap - 1) * 4 + k as u32, t_ms);
                r.current[k] = Some(time_ms);
                r.current_cancelled |= cancelled;
                r.current_top_speed = match (r.current_top_speed, top_speed_kmh) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                r.sector_pace[k] = Some(time_ms);
                r.in_pit = false;
                if !r.current_cancelled && self.best[k].is_none_or(|b| time_ms < b.time_ms) {
                    self.best[k] = Some(SectorBest {
                        rider_number,
                        time_ms,
                        lap_number: lap,
                    });
                }
                if k == 3 {
                    let sum = r
                        .current
                        .iter()
                        .all(Option::is_some)
                        .then(|| r.current.iter().map(|s| s.unwrap()).sum());
                    r.laps.push(Lap {
                        rider_number,
                        rider_name: r.name.clone().unwrap_or_else(|| format!("#{rider_number}")),
                        team: r.team.clone(),
                        lap_number: lap,
                        lap_time_ms: lap_time_ms.or(sum),
                        sectors_ms: r.current,
                        top_speed_kmh: r.current_top_speed,
                        front_tyre: r.front.clone(),
                        rear_tyre: r.rear.clone(),
                        front_tyre_age: None,
                        rear_tyre_age: None,
                        run_number: None,
                        is_cancelled: r.current_cancelled,
                        is_pit: false,
                    });
                    r.current = [None; 4];
                    r.current_cancelled = false;
                    r.current_top_speed = None;
                }
                self.last_t_ms = self.last_t_ms.max(t_ms);
            }
            LiveEvent::Position {
                t_ms,
                rider_number,
                lat,
                lon,
                fraction,
                speed_kmh,
            } => {
                let f = match (fraction, lat, lon, track) {
                    (Some(f), ..) if (0.0..=1.0).contains(&f) => f.rem_euclid(1.0),
                    (Some(_), ..) => {
                        return Err(format!(
                            "rider #{rider_number}: fraction must be within 0-1"
                        ));
                    }
                    (None, Some(lat), Some(lon), Some(t)) => {
                        let (f, d) = t.project(t.to_xy(lon, lat));
                        if d > MAX_FIX_DISTANCE_M {
                            // Off the racing line (pit lane...): not an error.
                            self.last_t_ms = self.last_t_ms.max(t_ms);
                            return Ok(());
                        }
                        f
                    }
                    (None, Some(_), Some(_), None) => {
                        return Err("GPS needs a circuit layout for this event".into());
                    }
                    _ => {
                        return Err(format!(
                            "rider #{rider_number}: position needs lat+lon or fraction"
                        ));
                    }
                };
                self.riders.entry(rider_number).or_default().fix = Some((t_ms, f, speed_kmh));
                self.last_t_ms = self.last_t_ms.max(t_ms);
            }
        }
        Ok(())
    }

    /// Distance (laps), progress rate (laps per session ms) and cap for one rider at `now`.
    fn estimate(
        r: &PushRider,
        now: u64,
        bounds: [f64; 4],
        track_len: Option<f64>,
    ) -> Option<(f64, f64, f64, bool)> {
        let timing = r.last_crossing.map(|(t0, d0)| {
            let f0 = d0 - d0.floor();
            let k = bounds.iter().position(|b| *b > f0 + 1e-9).unwrap_or(0);
            let next = if k == 0 && f0 < 1e-9 {
                bounds[0]
            } else {
                bounds[k]
            };
            let span = next - f0;
            let expected = r.sector_pace[k].unwrap_or(30_000).max(1) as f64;
            let p = ((now.saturating_sub(t0)) as f64 / expected).min(MAX_SECTOR_PROGRESS);
            (
                d0 + span * p,
                span / expected,
                d0 + span * MAX_SECTOR_PROGRESS,
            )
        });
        let fix = r.fix.filter(|(t, ..)| {
            now.saturating_sub(*t) <= FIX_TTL_MS && r.last_crossing.is_none_or(|(tc, _)| *t >= tc)
        });
        match (fix, timing) {
            (Some((tf, f, speed)), timing) => {
                let base = timing.map(|t| t.0).unwrap_or(f);
                let mut d = base.floor() + f;
                if d < base - 0.5 {
                    d += 1.0;
                } else if d > base + 0.5 {
                    d -= 1.0;
                }
                let rate = match (speed, track_len) {
                    (Some(v), Some(len)) if len > 0.0 => v / 3.6 / 1000.0 / len,
                    _ => timing.map(|t| t.1).unwrap_or(0.0),
                };
                let d = d + rate * now.saturating_sub(tf) as f64;
                Some((d, rate, d + rate * FIX_TTL_MS as f64, true))
            }
            (None, Some((d, rate, cap))) => Some((d, rate, cap, false)),
            (None, None) => None,
        }
    }

    pub fn snapshot(&self, now: u64, splits: Splits, track_len: Option<f64>) -> LiveSnapshot {
        let bounds = [splits[0], splits[1], splits[2], 1.0];
        let mut riders: Vec<LiveRiderView> = self
            .riders
            .iter()
            .map(|(&n, r)| {
                let est = if r.in_pit || self.ended {
                    None
                } else {
                    Self::estimate(r, now, bounds, track_len)
                };
                LiveRiderView {
                    number: n,
                    name: r.name.clone().unwrap_or_else(|| format!("#{n}")),
                    team: r.team.clone(),
                    pos: None,
                    laps: r.laps.len() as u32,
                    last_lap_ms: r.laps.last().and_then(|l| l.lap_time_ms),
                    gap_ms: None,
                    on_pit: r.in_pit,
                    distance: est.map(|e| e.0).or(r.last_crossing.map(|c| c.1)),
                    rate: est.map(|e| e.1),
                    max_distance: est.map(|e| e.2),
                    gps: est.is_some_and(|e| e.3),
                    front_tyre: r.front.clone(),
                    rear_tyre: r.rear.clone(),
                }
            })
            .collect();
        // Further ahead first; at the same line, whoever crossed it first.
        let last_line = |n: u32| {
            self.riders[&n]
                .lines
                .last_key_value()
                .map_or(u64::MAX, |(_, t)| *t)
        };
        riders.sort_by(|a, b| {
            b.distance
                .unwrap_or(-1.0)
                .total_cmp(&a.distance.unwrap_or(-1.0))
                .then_with(|| last_line(a.number).cmp(&last_line(b.number)))
        });
        // Gap: time between the leader and the rider at the rider's last line.
        let leader = riders.first().and_then(|r| self.riders.get(&r.number));
        for (i, r) in riders.iter_mut().enumerate() {
            r.pos = Some(i as u32 + 1);
            if i > 0 {
                let me = &self.riders[&r.number];
                r.gap_ms = me.lines.last_key_value().and_then(|(line, t)| {
                    let lt = leader?.lines.get(line)?;
                    Some(t.saturating_sub(*lt) as u32)
                });
            }
        }
        LiveSnapshot {
            source: "push".into(),
            event_short_name: Some(self.meta.event_short.to_uppercase()),
            session_name: Some(self.meta.session.clone()),
            status: Some(if self.ended { "Finished" } else { "Running" }.into()),
            riders,
            best_sectors: Some(self.best),
            splits: Some(splits),
            ..Default::default()
        }
    }

    /// Completed laps, to archive the session.
    pub fn all_laps(&self) -> Vec<Lap> {
        self.riders
            .values()
            .flat_map(|r| r.laps.iter().cloned())
            .collect()
    }
}

/// Turns recorded laps into the events a timing system would have sent, in
/// time order: one `sector` event per sector line and, with a track and
/// `gps_every_ms`, GPS `position` events interpolated along the line (what a
/// logger would send). Used by `motogp-ingest inject` to test a live setup.
pub fn events_from_laps(
    laps: &[Lap],
    splits: Splits,
    track: Option<&Track>,
    gps_every_ms: Option<u32>,
) -> Vec<LiveEvent> {
    let timelines = crate::replay::build_timelines(laps, splits);
    let mut timed: Vec<(u64, u8, LiveEvent)> = Vec::new();
    for tl in &timelines {
        let rider_laps: Vec<&Lap> = laps
            .iter()
            .filter(|l| l.rider_number == tl.rider_number)
            .collect();
        for w in tl.crossings.windows(2).enumerate() {
            let (i, [(t0, _), (t1, _)]) = (w.0, w.1) else {
                continue;
            };
            let (lap_n, sector) = (i as u32 / 4 + 1, (i % 4) as u8 + 1);
            let lap = rider_laps.iter().find(|l| l.lap_number == lap_n);
            let done = sector == 4;
            timed.push((
                *t1 as u64,
                1,
                LiveEvent::Sector {
                    t_ms: *t1 as u64,
                    rider_number: tl.rider_number,
                    lap: lap_n,
                    sector,
                    time_ms: t1 - t0,
                    lap_time_ms: lap.filter(|_| done).and_then(|l| l.lap_time_ms),
                    cancelled: lap.is_some_and(|l| l.is_cancelled),
                    top_speed_kmh: lap.filter(|_| done).and_then(|l| l.top_speed_kmh),
                },
            ));
        }
        if let (Some(track), Some(step)) = (track, gps_every_ms) {
            let end = tl.crossings.last().map_or(0, |c| c.0);
            let mut t = step;
            while t < end {
                let d = tl.distance_at(t);
                let (lon, lat) = track.to_lon_lat(track.point_at(d.fract()));
                timed.push((
                    t as u64,
                    2,
                    LiveEvent::Position {
                        t_ms: t as u64,
                        rider_number: tl.rider_number,
                        lat: Some(lat),
                        lon: Some(lon),
                        fraction: None,
                        speed_kmh: None,
                    },
                ));
                t += step;
            }
        }
    }
    timed.sort_by_key(|(t, kind, ev)| (*t, *kind, rider_of(ev)));
    let mut out: Vec<LiveEvent> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for l in laps {
        if seen.insert(l.rider_number) {
            out.push(LiveEvent::Rider {
                rider_number: l.rider_number,
                rider_name: l.rider_name.clone(),
                team: l.team.clone(),
            });
            if l.front_tyre.is_some() || l.rear_tyre.is_some() {
                out.push(LiveEvent::Tyres {
                    rider_number: l.rider_number,
                    front: l.front_tyre.clone(),
                    rear: l.rear_tyre.clone(),
                });
            }
        }
    }
    out.extend(timed.into_iter().map(|(_, _, e)| e));
    out.push(LiveEvent::End);
    out
}

fn rider_of(ev: &LiveEvent) -> u32 {
    match ev {
        LiveEvent::Sector { rider_number, .. } | LiveEvent::Position { rider_number, .. } => {
            *rider_number
        }
        _ => 0,
    }
}

impl LiveEvent {
    /// Session time of the event, when it has one.
    pub fn t_ms(&self) -> Option<u64> {
        match self {
            LiveEvent::Sector { t_ms, .. }
            | LiveEvent::Position { t_ms, .. }
            | LiveEvent::Pit { t_ms, .. } => Some(*t_ms),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::EQUAL_SPLITS;

    fn sector(t: u64, lap: u32, sector: u8, time: u32) -> LiveEvent {
        LiveEvent::Sector {
            t_ms: t,
            rider_number: 7,
            lap,
            sector,
            time_ms: time,
            lap_time_ms: None,
            cancelled: false,
            top_speed_kmh: None,
        }
    }

    #[test]
    fn events_parse_from_json() {
        let e: LiveEvent = serde_json::from_str(
            r#"{"type":"sector","t_ms":1,"rider_number":7,"lap":1,"sector":2,"time_ms":28000}"#,
        )
        .unwrap();
        assert!(matches!(e, LiveEvent::Sector { sector: 2, .. }));
        let e: LiveEvent = serde_json::from_str(
            r#"{"type":"position","t_ms":1,"rider_number":7,"lat":43.9,"lon":11.3}"#,
        )
        .unwrap();
        assert!(matches!(e, LiveEvent::Position { lat: Some(_), .. }));
    }

    #[test]
    fn sectors_build_laps_bests_and_interpolate() {
        let mut s = PushSession::default();
        for (i, (lap, sec, t)) in [
            (1, 1, 30_000),
            (1, 2, 30_000),
            (1, 3, 30_000),
            (1, 4, 30_000),
            (2, 1, 29_000),
        ]
        .into_iter()
        .enumerate()
        {
            let at = 30_000 * (i as u64 + 1) - if i == 4 { 1_000 } else { 0 };
            s.apply(sector(at, lap, sec, t), EQUAL_SPLITS, None)
                .unwrap();
        }
        let r = &s.riders[&7];
        assert_eq!(r.laps.len(), 1);
        assert_eq!(r.laps[0].lap_time_ms, Some(120_000));
        assert_eq!(s.best[0].unwrap().time_ms, 29_000);
        // halfway through lap 2 sector 2 (paced on the last sector 2: 30 s)
        let snap = s.snapshot(149_000 + 15_000, EQUAL_SPLITS, None);
        assert_eq!(snap.riders[0].gap_ms, None);
        let d = snap.riders[0].distance.unwrap();
        assert!((d - 1.375).abs() < 1e-9, "{d}");
        // repeated event refused
        assert!(
            s.apply(sector(1, 2, 1, 29_000), EQUAL_SPLITS, None)
                .is_err()
        );
    }

    #[test]
    fn gps_fix_wins_over_timing_and_keeps_the_lap() {
        let mut s = PushSession::default();
        s.apply(sector(100_000, 3, 4, 30_000), EQUAL_SPLITS, None)
            .unwrap(); // lap 3 done: distance 3.0
        s.apply(
            LiveEvent::Position {
                t_ms: 110_000,
                rider_number: 7,
                lat: None,
                lon: None,
                fraction: Some(0.1),
                speed_kmh: None,
            },
            EQUAL_SPLITS,
            None,
        )
        .unwrap();
        let snap = s.snapshot(110_000, EQUAL_SPLITS, None);
        assert!(snap.riders[0].gps);
        assert!((snap.riders[0].distance.unwrap() - 3.1).abs() < 1e-9);
        // stale fix: back on timing
        let snap = s.snapshot(120_000, EQUAL_SPLITS, None);
        assert!(!snap.riders[0].gps);
    }

    #[test]
    fn recorded_laps_replay_into_the_same_laps() {
        let mk = |rider: u32, n: u32, s: [u32; 4]| Lap {
            rider_number: rider,
            rider_name: format!("R{rider}"),
            lap_number: n,
            lap_time_ms: Some(s.iter().sum()),
            sectors_ms: s.map(Some),
            ..Default::default()
        };
        let laps = vec![
            mk(1, 1, [30_000, 31_000, 29_000, 30_000]),
            mk(1, 2, [29_500, 30_000, 29_000, 30_000]),
            mk(2, 1, [29_000, 32_000, 29_000, 30_500]),
        ];
        let pts: Vec<(f64, f64)> = (0..40)
            .map(|i| {
                let a = i as f64 / 40.0 * std::f64::consts::TAU;
                (11.37 + 0.004 * a.cos(), 43.99 + 0.003 * a.sin())
            })
            .collect();
        let track = Track::from_lon_lat("T", "T", &pts);
        let evs = events_from_laps(&laps, EQUAL_SPLITS, Some(&track), Some(1_000));
        assert!(
            evs.iter()
                .any(|e| matches!(e, LiveEvent::Position { lat: Some(_), .. }))
        );
        let mut ts = evs.iter().filter_map(LiveEvent::t_ms);
        let mut prev = 0;
        assert!(ts.all(|t| {
            let ok = t >= prev;
            prev = t;
            ok
        }));
        let mut s = PushSession::default();
        for e in evs {
            s.apply(e, EQUAL_SPLITS, Some(&track)).unwrap();
        }
        let got = s.all_laps();
        assert_eq!(got.len(), 3);
        assert_eq!(
            got.iter().map(|l| l.sectors_ms).collect::<Vec<_>>(),
            laps.iter().map(|l| l.sectors_ms).collect::<Vec<_>>()
        );
        assert_eq!(s.best[1].unwrap().rider_number, 1);
        assert!(s.ended);
        // rider 2 finished lap 1 at 120.5 s, rider 1 at 120.0 s
        let snap = s.snapshot(500_000, EQUAL_SPLITS, None);
        let r2 = snap.riders.iter().find(|r| r.number == 2).unwrap();
        assert_eq!((r2.pos, r2.gap_ms), (Some(2), Some(500)));
        // finished together on the same lap: order by crossing time
        let mut s2 = PushSession::default();
        for (rider, t) in [(5, 100_500), (4, 100_000)] {
            s2.apply(
                LiveEvent::Sector {
                    t_ms: t,
                    rider_number: rider,
                    lap: 1,
                    sector: 4,
                    time_ms: 30_000,
                    lap_time_ms: None,
                    cancelled: false,
                    top_speed_kmh: None,
                },
                EQUAL_SPLITS,
                None,
            )
            .unwrap();
        }
        s2.apply(LiveEvent::End, EQUAL_SPLITS, None).unwrap();
        let snap = s2.snapshot(200_000, EQUAL_SPLITS, None);
        assert_eq!(
            snap.riders.iter().map(|r| r.number).collect::<Vec<_>>(),
            vec![4, 5]
        );
        assert_eq!(snap.riders[1].gap_ms, Some(500));
    }
}
