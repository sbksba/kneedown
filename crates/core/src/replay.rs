//! Race replay from timing data.
//!
//! There is no public GPS for MotoGP riders. What the Analysis PDF gives is
//! the time of every sector of every lap, i.e. when each rider crossed each
//! of the 4 timing lines. Between two crossings we assume constant speed, so
//! the position shown is an *estimate*: exact at each timing line, and off
//! by up to a few dozen metres in between.

use serde::{Deserialize, Serialize};

use crate::Lap;

/// Lap fractions at which sectors 2, 3 and 4 start (sector 1 starts at 0).
pub type Splits = [f64; 3];

/// Default when no lap has its 4 sectors.
pub const EQUAL_SPLITS: Splits = [0.25, 0.5, 0.75];

/// Where the sector lines sit, as lap fractions.
///
/// Their real positions are not published, so we place them in proportion to
/// the sector times of the fastest complete lap. Sectors with long straights
/// are faster per metre, so this is an approximation that a per-circuit
/// override can correct.
pub fn estimate_splits(laps: &[Lap]) -> Splits {
    laps.iter()
        .filter(|l| !l.is_cancelled && l.lap_number > 1 && l.sectors_ms.iter().all(Option::is_some))
        .min_by_key(|l| l.lap_time_ms.unwrap_or(u32::MAX))
        .map(|l| {
            let s: Vec<f64> = l.sectors_ms.iter().map(|x| x.unwrap() as f64).collect();
            let total: f64 = s.iter().sum();
            [
                s[0] / total,
                (s[0] + s[1]) / total,
                (s[0] + s[1] + s[2]) / total,
            ]
        })
        .unwrap_or(EQUAL_SPLITS)
}

/// One rider's timing-line crossings: `(time since the start in ms, distance
/// in laps)`. Distance 1.0 = one full lap done. The first point is the start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiderTimeline {
    pub rider_number: u32,
    pub rider_name: String,
    pub crossings: Vec<(u32, f64)>,
}

impl RiderTimeline {
    /// Distance in laps at time `t_ms`, interpolated between crossings.
    /// After the last crossing the rider stays there (finished or out).
    pub fn distance_at(&self, t_ms: u32) -> f64 {
        let c = &self.crossings;
        let i = c.partition_point(|p| p.0 <= t_ms);
        if i == 0 {
            return 0.0;
        }
        if i >= c.len() {
            return c.last().unwrap().1;
        }
        let (a, b) = (c[i - 1], c[i]);
        let f = (t_ms - a.0) as f64 / (b.0 - a.0).max(1) as f64;
        a.1 + (b.1 - a.1) * f
    }

    /// Running order at `t_ms`: further first and, at the same distance
    /// (finished, or out on the same lap), whoever got there first. Distance
    /// alone kept the finishers in the order of the timelines.
    pub fn order_key(&self, t_ms: u32) -> (f64, u32) {
        let d = self.distance_at(t_ms);
        let i = self.crossings.partition_point(|p| p.0 <= t_ms);
        let at = match i {
            0 => 0,
            i if i >= self.crossings.len() || self.crossings[i].1 == d => self.crossings[i - 1].0,
            _ => t_ms,
        };
        (d, at)
    }

    /// Sorts riders in running order at `t_ms`.
    pub fn running_order(timelines: &mut [(u32, (f64, u32))]) {
        timelines.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.1.1.cmp(&b.1.1)));
    }

    pub fn end_ms(&self) -> u32 {
        self.crossings.last().map(|c| c.0).unwrap_or(0)
    }

    pub fn laps_done(&self) -> u32 {
        self.crossings
            .last()
            .map(|c| c.1.floor() as u32)
            .unwrap_or(0)
    }
}

/// Builds every rider's crossings, laps in order from the start of the session.
/// Missing sectors are spread with `splits`; a lap without a time ends the rider's timeline.
pub fn build_timelines(laps: &[Lap], splits: Splits) -> Vec<RiderTimeline> {
    let mut sorted: Vec<&Lap> = laps.iter().collect();
    sorted.sort_by_key(|l| (l.rider_number, l.lap_number));
    let mut out: Vec<RiderTimeline> = Vec::new();
    for lap in sorted {
        if out
            .last()
            .is_none_or(|r| r.rider_number != lap.rider_number)
        {
            out.push(RiderTimeline {
                rider_number: lap.rider_number,
                rider_name: lap.rider_name.clone(),
                crossings: vec![(0, 0.0)],
            });
        }
        let r = out.last_mut().unwrap();
        let Some(lap_ms) = lap.lap_time_ms else {
            continue;
        };
        let &(t0, d0) = r.crossings.last().unwrap();
        if (d0 - d0.round()).abs() > 1e-9 {
            continue; // an earlier lap was cut short; keep the timeline consistent
        }
        let sectors: [u32; 4] = if lap.sectors_ms.iter().all(Option::is_some)
            && lap
                .sectors_ms
                .iter()
                .map(|s| s.unwrap())
                .sum::<u32>()
                .abs_diff(lap_ms)
                < 50
        {
            lap.sectors_ms.map(|s| s.unwrap())
        } else {
            let f = [
                splits[0],
                splits[1] - splits[0],
                splits[2] - splits[1],
                1.0 - splits[2],
            ];
            let mut s = f.map(|x| (x * lap_ms as f64) as u32);
            s[3] = lap_ms - s[0] - s[1] - s[2];
            s
        };
        let bounds = [splits[0], splits[1], splits[2], 1.0];
        let mut t = t0;
        for (k, s) in sectors.iter().enumerate() {
            t += s;
            r.crossings.push((t, d0 + bounds[k]));
        }
    }
    out
}

/// Fastest time in each of the 4 sectors among laps completed by `t_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SectorBest {
    pub rider_number: u32,
    pub time_ms: u32,
    pub lap_number: u32,
}

pub fn best_sectors_until(
    laps: &[Lap],
    timelines: &[RiderTimeline],
    t_ms: u32,
) -> [Option<SectorBest>; 4] {
    let mut best: [Option<SectorBest>; 4] = [None; 4];
    for tl in timelines {
        for lap in laps
            .iter()
            .filter(|l| l.rider_number == tl.rider_number && !l.is_cancelled)
        {
            for (k, sector) in lap.sectors_ms.iter().enumerate() {
                let Some(time_ms) = *sector else {
                    continue;
                };
                // crossings[0] is the start; lap n sector k ends at index 4*(n-1)+k+1.
                let idx = 4 * (lap.lap_number as usize - 1) + k + 1;
                let done = tl.crossings.get(idx).is_some_and(|c| c.0 <= t_ms);
                if done && best[k].is_none_or(|b| time_ms < b.time_ms) {
                    best[k] = Some(SectorBest {
                        rider_number: lap.rider_number,
                        time_ms,
                        lap_number: lap.lap_number,
                    });
                }
            }
        }
    }
    best
}

/// The laps finished by `t_ms` in the replay, so the lap chart and the
/// stints show the race as far as the map has gone. A lap without a time
/// shows once its rider's timeline has ended.
pub fn laps_until(laps: &[Lap], timelines: &[RiderTimeline], t_ms: u32) -> Vec<Lap> {
    laps.iter()
        .filter(|l| {
            let Some(tl) = timelines.iter().find(|t| t.rider_number == l.rider_number) else {
                return false;
            };
            // crossings[0] is the start; lap n ends at index 4n.
            match tl.crossings.get(4 * l.lap_number as usize) {
                Some(c) if l.lap_time_ms.is_some() => c.0 <= t_ms,
                _ => t_ms >= tl.end_ms(),
            }
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lap(rider: u32, n: u32, sectors: [u32; 4]) -> Lap {
        Lap {
            rider_number: rider,
            rider_name: format!("R{rider}"),
            team: None,
            lap_number: n,
            lap_time_ms: Some(sectors.iter().sum()),
            sectors_ms: sectors.map(Some),
            top_speed_kmh: None,
            front_tyre: None,
            rear_tyre: None,
            front_tyre_age: None,
            rear_tyre_age: None,
            run_number: Some(1),
            is_cancelled: false,
            is_pit: false,
        }
    }

    #[test]
    fn laps_follow_the_replay_clock() {
        let laps = vec![
            lap(1, 1, [10_000; 4]),
            lap(1, 2, [10_000; 4]),
            lap(2, 1, [11_000; 4]),
            lap(2, 2, [11_000; 4]),
        ];
        let tl = build_timelines(&laps, EQUAL_SPLITS);
        let shown = |t| -> Vec<(u32, u32)> {
            laps_until(&laps, &tl, t)
                .iter()
                .map(|l| (l.rider_number, l.lap_number))
                .collect()
        };
        assert!(shown(0).is_empty());
        assert!(shown(39_999).is_empty());
        assert_eq!(shown(40_000), [(1, 1)]);
        assert_eq!(shown(44_000), [(1, 1), (2, 1)]);
        assert_eq!(shown(80_000), [(1, 1), (1, 2), (2, 1)]);
        assert_eq!(shown(u32::MAX).len(), 4);
        // a lap without a time shows when the rider's timeline ends
        let mut out = laps.clone();
        out[3].lap_time_ms = None;
        out[3].sectors_ms = [None; 4];
        let tl = build_timelines(&out, EQUAL_SPLITS);
        assert_eq!(laps_until(&out, &tl, 43_999).len(), 1);
        assert_eq!(laps_until(&out, &tl, 44_000).len(), 3);
    }

    #[test]
    fn finishers_keep_the_finishing_order() {
        let tl = |n: u32, end: u32| RiderTimeline {
            rider_number: n,
            rider_name: String::new(),
            crossings: vec![(0, 0.0), (end / 2, 1.0), (end, 2.0)],
        };
        // #5 finishes first, #93 second, #10 crashed out after one lap
        let mut out = [tl(10, 400_000), tl(93, 181_000), tl(5, 180_000)];
        out[0].crossings.truncate(2);
        for t in [182_000, 10_000_000] {
            let mut v: Vec<(u32, (f64, u32))> = out
                .iter()
                .map(|r| (r.rider_number, r.order_key(t)))
                .collect();
            RiderTimeline::running_order(&mut v);
            let order: Vec<u32> = v.iter().map(|x| x.0).collect();
            assert_eq!(order, [5, 93, 10], "at {t}");
        }
    }

    #[test]
    fn splits_follow_fastest_lap() {
        let laps = [
            lap(1, 1, [10, 10, 10, 10]),
            lap(1, 2, [20_000, 30_000, 25_000, 25_000]),
        ];
        let s = estimate_splits(&laps);
        assert_eq!(s, [0.2, 0.5, 0.75]);
    }

    #[test]
    fn distance_is_exact_at_lines_and_linear_between() {
        let laps = [
            lap(1, 1, [25_000, 25_000, 25_000, 25_000]),
            lap(1, 2, [20_000, 20_000, 20_000, 20_000]),
        ];
        let tl = &build_timelines(&laps, EQUAL_SPLITS)[0];
        assert_eq!(tl.crossings.len(), 9);
        assert_eq!(tl.distance_at(0), 0.0);
        assert_eq!(tl.distance_at(25_000), 0.25);
        assert_eq!(tl.distance_at(12_500), 0.125);
        assert_eq!(tl.distance_at(100_000), 1.0);
        assert_eq!(tl.distance_at(110_000), 1.125);
        assert_eq!(tl.distance_at(999_999), 2.0); // finished: stays on the line
        assert_eq!(tl.laps_done(), 2);
    }

    #[test]
    fn best_sector_only_counts_once_crossed() {
        let laps = [
            lap(1, 1, [30_000, 30_000, 30_000, 30_000]),
            lap(2, 1, [31_000, 29_000, 30_000, 30_000]),
        ];
        let tls = build_timelines(&laps, EQUAL_SPLITS);
        let b = best_sectors_until(&laps, &tls, 30_500);
        assert_eq!(b[0].unwrap().rider_number, 1);
        assert!(b[1].is_none());
        let b = best_sectors_until(&laps, &tls, 200_000);
        assert_eq!(b[1].unwrap().rider_number, 2);
    }
}
