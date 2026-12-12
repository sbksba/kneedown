//! Stint analysis: group a rider's laps into runs on one front/rear tyre pair,
//! then measure pace and drop-off.
//!
//! A MotoGP race has no tyre stops, so a race is one stint per rider and the
//! question is how well the chosen pair holds up. In practice a rider does
//! several runs, each with its own pair.

use serde::{Deserialize, Serialize};

use crate::Lap;

/// Laps slower than this factor of the stint median (about 2.3 s on a 1'54
/// lap) are treated as incidents (a moment, a run-off, a yellow flag) and
/// left out of pace and drop-off.
pub const OUTLIER_FACTOR: f64 = 1.02;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stint {
    pub rider_number: u32,
    pub rider_name: String,
    pub team: Option<String>,
    pub run_number: u32,
    pub front_tyre: Option<String>,
    pub rear_tyre: Option<String>,
    pub front_tyre_age: Option<u32>,
    pub rear_tyre_age: Option<u32>,
    pub start_lap: u32,
    pub end_lap: u32,
    pub laps: u32,
    pub clean_laps: u32,
    pub median_ms: Option<u32>,
    pub best_ms: Option<u32>,
    /// Least-squares slope of lap time against lap number over clean laps.
    pub drop_off_ms_per_lap: Option<f64>,
}

fn median(v: &mut [u32]) -> Option<u32> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable();
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2
    })
}

fn slope(points: &[(f64, f64)]) -> Option<f64> {
    if points.len() < 3 {
        return None;
    }
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let den: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    (den > 0.0).then(|| points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / den)
}

fn same_run(a: &Lap, b: &Lap) -> bool {
    match (a.run_number, b.run_number) {
        (Some(x), Some(y)) => x == y,
        _ => a.front_tyre == b.front_tyre && a.rear_tyre == b.rear_tyre,
    }
}

/// Groups laps by rider then by run. The first lap of each run (standing
/// start or out lap), pit laps and cancelled laps never count as clean.
pub fn build_stints(laps: &[Lap]) -> Vec<Stint> {
    let mut sorted: Vec<&Lap> = laps.iter().collect();
    sorted.sort_by_key(|l| (l.rider_number, l.lap_number));

    let mut groups: Vec<Vec<&Lap>> = Vec::new();
    for lap in sorted {
        match groups.last_mut() {
            Some(g)
                if {
                    let prev = g.last().unwrap();
                    prev.rider_number == lap.rider_number && same_run(prev, lap) && !prev.is_pit
                } =>
            {
                g.push(lap)
            }
            _ => groups.push(vec![lap]),
        }
    }

    let mut run_counter: (u32, u32) = (u32::MAX, 0);
    groups
        .into_iter()
        .map(|g| {
            let first = g[0];
            run_counter = if run_counter.0 == first.rider_number {
                (first.rider_number, run_counter.1 + 1)
            } else {
                (first.rider_number, 1)
            };

            let candidates: Vec<&Lap> = g
                .iter()
                .skip(1)
                .copied()
                .filter(|l| l.lap_time_ms.is_some() && !l.is_cancelled && !l.is_pit)
                .collect();
            let mut all: Vec<u32> = candidates.iter().filter_map(|l| l.lap_time_ms).collect();
            let clean: Vec<&Lap> = match median(&mut all) {
                Some(m) => candidates
                    .into_iter()
                    .filter(|l| l.lap_time_ms.unwrap() as f64 <= m as f64 * OUTLIER_FACTOR)
                    .collect(),
                None => vec![],
            };
            let mut clean_ms: Vec<u32> = clean.iter().filter_map(|l| l.lap_time_ms).collect();
            let points: Vec<(f64, f64)> = clean
                .iter()
                .map(|l| (l.lap_number as f64, l.lap_time_ms.unwrap() as f64))
                .collect();

            Stint {
                rider_number: first.rider_number,
                rider_name: first.rider_name.clone(),
                team: first.team.clone(),
                run_number: first.run_number.unwrap_or(run_counter.1),
                front_tyre: first.front_tyre.clone(),
                rear_tyre: first.rear_tyre.clone(),
                front_tyre_age: first.front_tyre_age,
                rear_tyre_age: first.rear_tyre_age,
                start_lap: first.lap_number,
                end_lap: g.last().unwrap().lap_number,
                laps: g.len() as u32,
                clean_laps: clean_ms.len() as u32,
                best_ms: clean_ms.iter().min().copied(),
                median_ms: median(&mut clean_ms),
                drop_off_ms_per_lap: slope(&points),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lap(n: u32, ms: u32, run: u32, rear: &str) -> Lap {
        Lap {
            rider_number: 93,
            rider_name: "X".into(),
            team: None,
            lap_number: n,
            lap_time_ms: Some(ms),
            sectors_ms: [None; 4],
            top_speed_kmh: None,
            front_tyre: Some("Slick-Medium".into()),
            rear_tyre: Some(rear.into()),
            front_tyre_age: Some(0),
            rear_tyre_age: Some(0),
            run_number: Some(run),
            is_cancelled: false,
            is_pit: false,
        }
    }

    #[test]
    fn splits_runs_and_drops_outliers() {
        let mut laps: Vec<Lap> = (1..=6)
            .map(|n| lap(n, 100_000 + 50 * n, 1, "Slick-Soft"))
            .collect();
        laps[3].lap_time_ms = Some(130_000); // a crash or a long run-off
        laps.extend((7..=10).map(|n| lap(n, 99_000, 2, "Slick-Medium")));
        let s = build_stints(&laps);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].clean_laps, 4); // first lap + outlier left out
        assert_eq!(s[0].best_ms, Some(100_100));
        assert!((s[0].drop_off_ms_per_lap.unwrap() - 50.0).abs() < 1e-6);
        assert_eq!(s[1].rear_tyre.as_deref(), Some("Slick-Medium"));
        assert_eq!(s[1].drop_off_ms_per_lap, Some(0.0));
    }

    #[test]
    fn cancelled_laps_never_count() {
        let mut laps: Vec<Lap> = (1..=5).map(|n| lap(n, 100_000, 1, "Slick-Soft")).collect();
        laps[2].is_cancelled = true;
        laps[2].lap_time_ms = Some(90_000); // would be the best lap if counted
        let s = build_stints(&laps);
        assert_eq!(s[0].best_ms, Some(100_000));
        assert_eq!(s[0].clean_laps, 3);
    }
}
