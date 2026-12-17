//! Today's goal: a lap time the rider wants to beat on this track day.

use crate::{Lap, pit::timed_laps};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GoalProgress {
    pub best_ms: u32,
    /// Time still to find. 0 = goal reached.
    pub left_ms: u32,
    /// 0 at the start (best of the first 3 timed laps, like the pit's
    /// "most improved"), 1 when the goal is reached.
    pub pct: f64,
}

/// Where the rider is against `goal_ms`. `None` before the first timed lap.
pub fn goal_progress(laps: &[Lap], goal_ms: u32) -> Option<GoalProgress> {
    let t = timed_laps(laps);
    let first = *t.iter().take(3).min()?;
    let best = *t.iter().min()?;
    let left_ms = best.saturating_sub(goal_ms);
    // left > 0 means first >= best > goal: no division by zero
    let pct = if left_ms == 0 {
        1.0
    } else {
        f64::from(first - best) / f64::from(first - goal_ms)
    };
    Some(GoalProgress {
        best_ms: best,
        left_ms,
        pct,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laps(times: &[u32]) -> Vec<Lap> {
        times
            .iter()
            .enumerate()
            .map(|(k, t)| Lap {
                lap_number: k as u32 + 1,
                lap_time_ms: Some(*t),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn progress_from_first_lap_to_goal() {
        assert_eq!(goal_progress(&[], 105_000), None);
        // start 1'48 (best of 3 first), best 1'46.5, goal 1'45: half way
        let p = goal_progress(&laps(&[115_000, 109_000, 108_000, 106_500]), 105_000).unwrap();
        assert_eq!((p.best_ms, p.left_ms), (106_500, 1_500));
        assert!((p.pct - 0.5).abs() < 1e-9);
        // only one lap: nothing gained yet
        assert_eq!(goal_progress(&laps(&[110_000]), 105_000).unwrap().pct, 0.0);
        // beaten, even on the first lap
        let p = goal_progress(&laps(&[104_000]), 105_000).unwrap();
        assert_eq!((p.left_ms, p.pct), (0, 1.0));
        // pit laps do not count
        let mut l = laps(&[110_000, 100_000]);
        l[1].is_pit = true;
        assert_eq!(goal_progress(&l, 105_000).unwrap().best_ms, 110_000);
    }
}
