//! Live position estimate.
//!
//! The live timing feed gives, per rider, the running position, the number of
//! laps done, the last lap time and the gap to the leader, refreshed every few
//! seconds. No sectors and no track position. We note the moment a rider's lap
//! count goes up (= crossing the line, to within one poll) and move the rider
//! along the lap at their last lap's pace until the next crossing. Riders whose
//! crossing we have not seen yet are placed behind the leader by their gap.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// One rider in one poll of the feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveInput {
    pub number: u32,
    pub name: String,
    pub pos: Option<u32>,
    pub laps: u32,
    pub last_lap_ms: Option<u32>,
    /// Gap to the leader in ms, when the feed gives one in seconds.
    pub gap_ms: Option<u32>,
    pub on_pit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveRider {
    #[serde(flatten)]
    pub input: LiveInput,
    /// Server clock (ms) when the lap count last went up.
    pub crossed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveState {
    pub event_short_name: Option<String>,
    pub session_name: Option<String>,
    pub status: Option<String>,
    /// Where the data comes from: `pulselive` or `simulated`.
    pub source: String,
    pub server_now_ms: u64,
    pub riders: Vec<LiveRider>,
    pub error: Option<String>,
    /// Session ms per wall-clock ms: 1 live, more when a stored session is
    /// replayed faster as a simulated feed.
    pub time_scale: f64,
}

/// What the browser gets, whatever the source (public feed or pushed data).
/// Distances are in laps at `server_now_ms`; the page moves each rider on
/// at `rate` (laps per ms) until `max_distance`, then waits for the next update.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveRiderView {
    pub number: u32,
    pub name: String,
    pub team: Option<String>,
    pub pos: Option<u32>,
    pub laps: u32,
    pub last_lap_ms: Option<u32>,
    pub gap_ms: Option<u32>,
    pub on_pit: bool,
    pub distance: Option<f64>,
    pub rate: Option<f64>,
    pub max_distance: Option<f64>,
    /// Position from GPS rather than timing.
    pub gps: bool,
    pub front_tyre: Option<String>,
    pub rear_tyre: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveSnapshot {
    /// `pulselive`, `simulated` or `push`.
    pub source: String,
    pub event_short_name: Option<String>,
    pub session_name: Option<String>,
    pub status: Option<String>,
    pub server_now_ms: u64,
    pub riders: Vec<LiveRiderView>,
    /// Fastest time per sector (pushed data only: the public feed has no sectors).
    pub best_sectors: Option<[Option<crate::replay::SectorBest>; 4]>,
    pub splits: Option<crate::replay::Splits>,
    pub error: Option<String>,
}

impl LiveState {
    /// Converts a public-feed state into the common snapshot, at `now_ms`.
    pub fn to_snapshot(&self, now_ms: u64) -> LiveSnapshot {
        let distances = estimate_distances(&self.riders, now_ms, self.time_scale);
        LiveSnapshot {
            source: self.source.clone(),
            event_short_name: self.event_short_name.clone(),
            session_name: self.session_name.clone(),
            status: self.status.clone(),
            server_now_ms: now_ms,
            riders: self
                .riders
                .iter()
                .zip(distances)
                .map(|(r, (_, d))| {
                    let rate = r.input.last_lap_ms.map(|l| self.time_scale / l as f64);
                    let cap = r
                        .crossed_at_ms
                        .map(|_| r.input.laps as f64 + MAX_LAP_FRACTION);
                    LiveRiderView {
                        number: r.input.number,
                        name: r.input.name.clone(),
                        team: None,
                        pos: r.input.pos,
                        laps: r.input.laps,
                        last_lap_ms: r.input.last_lap_ms,
                        gap_ms: r.input.gap_ms,
                        on_pit: r.input.on_pit,
                        distance: d,
                        rate: d.and(rate),
                        max_distance: d.and(cap).or(d.map(|d| d + 0.05)),
                        gps: false,
                        front_tyre: None,
                        rear_tyre: None,
                    }
                })
                .collect(),
            best_sectors: None,
            splits: None,
            error: self.error.clone(),
        }
    }
}

#[derive(Default)]
pub struct LiveTracker {
    riders: HashMap<u32, LiveRider>,
}

impl LiveTracker {
    /// `time_scale`: session ms per wall-clock ms (1.0 live).
    pub fn update(
        &mut self,
        inputs: Vec<LiveInput>,
        now_ms: u64,
        time_scale: f64,
    ) -> Vec<LiveRider> {
        let mut just_crossed = Vec::new();
        for input in inputs {
            let crossed_at_ms = match self.riders.get(&input.number) {
                Some(prev) if input.laps > prev.input.laps => {
                    just_crossed.push(input.number);
                    Some(now_ms)
                }
                Some(prev) if input.laps < prev.input.laps => None, // new session
                Some(prev) => prev.crossed_at_ms,
                None => None,
            };
            self.riders.insert(
                input.number,
                LiveRider {
                    input,
                    crossed_at_ms,
                },
            );
        }
        // The gap to the leader is taken at the line: a rider on the leader's
        // lap crossed `gap` after the leader. Sharper than the poll time.
        let leader = self
            .riders
            .values()
            .find(|r| r.input.pos == Some(1))
            .map(|r| (r.input.laps, r.crossed_at_ms));
        if let Some((leader_laps, Some(leader_t))) = leader {
            for n in just_crossed {
                let r = self.riders.get_mut(&n).unwrap();
                if let (Some(gap), true) = (
                    r.input.gap_ms,
                    r.input.laps == leader_laps && r.input.pos != Some(1),
                ) {
                    r.crossed_at_ms = Some(leader_t + (gap as f64 / time_scale) as u64);
                }
            }
        }
        let mut v: Vec<LiveRider> = self.riders.values().cloned().collect();
        v.sort_by_key(|r| r.input.pos.unwrap_or(u32::MAX));
        v
    }
}

/// Never let an estimate run into the next lap before the feed confirms it.
const MAX_LAP_FRACTION: f64 = 0.98;

/// Distance in laps for every rider at `now_ms`; `None` when nothing is known yet.
pub fn estimate_distances(
    riders: &[LiveRider],
    now_ms: u64,
    time_scale: f64,
) -> Vec<(u32, Option<f64>)> {
    let own = |r: &LiveRider| -> Option<f64> {
        let (t, lap) = (r.crossed_at_ms?, r.input.last_lap_ms? as f64);
        let f = ((now_ms.saturating_sub(t)) as f64 * time_scale / lap).min(MAX_LAP_FRACTION);
        Some(r.input.laps as f64 + f)
    };
    let leader = riders.iter().find(|r| r.input.pos == Some(1));
    let leader_d = leader.and_then(own);
    riders
        .iter()
        .map(|r| {
            let d = if r.input.on_pit {
                None
            } else {
                own(r).or_else(|| {
                    let (ld, lap) = (leader_d?, leader?.input.last_lap_ms? as f64);
                    Some((ld - r.input.gap_ms? as f64 / lap).max(0.0))
                })
            };
            (r.input.number, d)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(number: u32, pos: u32, laps: u32, gap_ms: Option<u32>) -> LiveInput {
        LiveInput {
            number,
            name: format!("R{number}"),
            pos: Some(pos),
            laps,
            last_lap_ms: Some(100_000),
            gap_ms,
            on_pit: false,
        }
    }

    #[test]
    fn crossing_detected_when_lap_count_rises() {
        let mut t = LiveTracker::default();
        t.update(vec![input(1, 1, 3, None)], 1_000, 1.0);
        let r = t.update(vec![input(1, 1, 3, None)], 3_000, 1.0);
        assert_eq!(r[0].crossed_at_ms, None);
        let r = t.update(vec![input(1, 1, 4, None)], 5_000, 1.0);
        assert_eq!(r[0].crossed_at_ms, Some(5_000));
        let d = estimate_distances(&r, 55_000, 1.0);
        assert_eq!(d[0], (1, Some(4.5)));
        // capped until the feed confirms the next lap
        assert_eq!(estimate_distances(&r, 500_000, 1.0)[0].1, Some(4.98));
    }

    #[test]
    fn unseen_crossing_falls_back_on_gap() {
        let mut t = LiveTracker::default();
        t.update(
            vec![input(1, 1, 3, None), input(2, 2, 3, Some(2_000))],
            0,
            1.0,
        );
        let r = t.update(
            vec![input(1, 1, 4, None), input(2, 2, 3, Some(2_000))],
            10_000,
            1.0,
        );
        let d = estimate_distances(&r, 60_000, 1.0);
        assert_eq!(d[0].1, Some(4.5));
        assert!((d[1].1.unwrap() - 4.48).abs() < 1e-9);
    }

    #[test]
    fn follower_crossing_taken_from_gap() {
        let mut t = LiveTracker::default();
        t.update(
            vec![input(1, 1, 3, None), input(2, 2, 3, Some(1_500))],
            0,
            1.0,
        );
        // both lap counts rise in the same poll: the follower crossed 1.5 s later
        let r = t.update(
            vec![input(1, 1, 4, None), input(2, 2, 4, Some(1_500))],
            4_000,
            1.0,
        );
        assert_eq!(r[1].crossed_at_ms, Some(5_500));
    }
}
