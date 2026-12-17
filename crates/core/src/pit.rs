//! Sharing a live track-day session with friends in the pits. The rider's
//! phone sends a [`PitUpdate`] about once a second to a short-lived room on
//! the server; friends with the link follow it. Nothing is stored.

use serde::{Deserialize, Serialize};

use crate::{Lap, trackday::StoredSession, trackday_live::LiveStatus};

/// How long a room lives without updates, and at most.
pub const PIT_IDLE_S: u64 = 30 * 60;
pub const PIT_MAX_AGE_S: u64 = 12 * 60 * 60;
/// How long an ended room stays readable, so the pits can save the session.
pub const PIT_ENDED_KEEP_S: u64 = 30 * 60;

/// One update from the rider's phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PitUpdate {
    pub rider: String,
    pub circuit: String,
    pub status: LiveStatus,
    /// Laps completed so far.
    #[serde(default)]
    pub laps: Vec<Lap>,
    /// Circuit drawn from the reference lap `(lon, lat)`. Sent when it
    /// changes; the server keeps the last one for viewers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Vec<(f64, f64)>>,
    /// Server time (ms since epoch) when the update arrived.
    #[serde(default)]
    pub received_ms: u64,
    /// The rider stopped sharing.
    #[serde(default)]
    pub ended: bool,
    /// With the last update, when the rider saved: the whole session, so
    /// the pits can keep it on their own device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<StoredSession>,
    /// Today's goal lap time set on the phone, for the bar in the pits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_ms: Option<u32>,
}

/// Answer to opening a room: viewers need `room`, the rider also `key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PitRoom {
    pub room: String,
    pub key: String,
    pub idle_s: u64,
    pub max_age_s: u64,
}

/// A pit board: a screen in the pits (or at a track-day centre) that riders
/// join by scanning its QR code. Each rider shares into their own room.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub board: String,
    pub name: String,
    pub riders: Vec<BoardRider>,
    /// Level groups riders choose from when joining; empty = no groups.
    #[serde(default)]
    pub groups: Vec<String>,
}

/// One rider on a board, with the room their phone shares into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardRider {
    pub room: String,
    pub name: String,
    #[serde(default)]
    pub number: Option<u32>,
    #[serde(default)]
    pub group: Option<String>,
}

/// Answer to opening a board: the screen keeps `key` to manage riders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardOpened {
    pub board: String,
    pub key: String,
}

/// A phone joining a board: the room it shares into, proven by its key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardJoin {
    pub room: String,
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub number: Option<u32>,
    /// One of the board's groups.
    #[serde(default)]
    pub group: Option<String>,
    /// The rider's device public key (profile), so the sessions of one
    /// rider count together through the day; else name and number do.
    #[serde(default)]
    pub rider_key: Option<String>,
}

// ------------------------------------------------------------ day leaderboard

/// A rider's timed laps of the day on a board, one list per session (room),
/// in the order the sessions started.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DayRider {
    pub name: String,
    pub number: Option<u32>,
    pub group: Option<String>,
    pub sessions: Vec<Vec<u32>>,
}

/// One line of the day's leaderboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaderRow {
    pub name: String,
    pub number: Option<u32>,
    pub group: Option<String>,
    pub best_ms: u32,
    pub laps: usize,
    pub sessions: usize,
    /// Time found since the start of the day: best of the first three
    /// timed laps minus the best lap, in ms. Needs four timed laps.
    pub progress_ms: Option<u32>,
}

/// The day on a board: every rider with a timed lap, fastest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DayBoard {
    pub name: String,
    pub groups: Vec<String>,
    pub rows: Vec<LeaderRow>,
}

/// Laps that count for the day: timed, not slow, pit or cancelled.
pub fn timed_laps(laps: &[Lap]) -> Vec<u32> {
    laps.iter()
        .filter(|l| !l.is_pit && !l.is_cancelled)
        .filter_map(|l| l.lap_time_ms)
        .collect()
}

pub fn leaderboard(riders: &[DayRider]) -> Vec<LeaderRow> {
    let mut rows: Vec<LeaderRow> = riders
        .iter()
        .filter_map(|r| {
            let all: Vec<u32> = r.sessions.iter().flatten().copied().collect();
            let best = *all.iter().min()?;
            let first = all.iter().take(3).min().copied();
            Some(LeaderRow {
                name: r.name.clone(),
                number: r.number,
                group: r.group.clone(),
                best_ms: best,
                laps: all.len(),
                sessions: r.sessions.iter().filter(|s| !s.is_empty()).count(),
                progress_ms: first.filter(|_| all.len() >= 4).map(|f| f - best),
            })
        })
        .collect();
    rows.sort_by(|a, b| a.best_ms.cmp(&b.best_ms).then_with(|| a.name.cmp(&b.name)));
    rows
}

/// Rows of one group (`None` = riders without a group), fastest first.
pub fn group_rows<'a>(rows: &'a [LeaderRow], group: Option<&str>) -> Vec<&'a LeaderRow> {
    rows.iter()
        .filter(|r| r.group.as_deref() == group)
        .collect()
}

/// The best progressions of a list of rows, largest first, ties by name.
pub fn by_progress<'a>(rows: &[&'a LeaderRow]) -> Vec<&'a LeaderRow> {
    let mut v: Vec<&LeaderRow> = rows
        .iter()
        .copied()
        .filter(|r| r.progress_ms.is_some_and(|p| p > 0))
        .collect();
    v.sort_by(|a, b| {
        b.progress_ms
            .cmp(&a.progress_ms)
            .then_with(|| a.name.cmp(&b.name))
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rider(name: &str, group: Option<&str>, sessions: &[&[u32]]) -> DayRider {
        DayRider {
            name: name.into(),
            number: None,
            group: group.map(Into::into),
            sessions: sessions.iter().map(|s| s.to_vec()).collect(),
        }
    }

    #[test]
    fn ranks_the_day_and_measures_progress() {
        let riders = vec![
            rider(
                "Ana",
                Some("Confirmé"),
                &[&[110_000, 106_000, 105_500], &[104_000, 103_200]],
            ),
            rider(
                "Bob",
                Some("Débutant"),
                &[&[130_000, 128_000, 127_000, 120_000]],
            ),
            rider("Cid", Some("Confirmé"), &[&[102_000, 101_900]]),
            rider("Dan", None, &[&[]]),
        ];
        let rows = leaderboard(&riders);
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Cid", "Ana", "Bob"]
        );
        let ana = &rows[1];
        assert_eq!((ana.best_ms, ana.laps, ana.sessions), (103_200, 5, 2));
        assert_eq!(ana.progress_ms, Some(105_500 - 103_200));
        // fewer than four laps: no progress yet
        assert_eq!(rows[0].progress_ms, None);
        let conf = group_rows(&rows, Some("Confirmé"));
        assert_eq!(conf.len(), 2);
        let all: Vec<&LeaderRow> = rows.iter().collect();
        let prog = by_progress(&all);
        assert_eq!(prog[0].name, "Bob"); // 7 s found
        assert_eq!(prog[1].name, "Ana");
    }

    #[test]
    fn slow_and_pit_laps_do_not_count() {
        let mut laps = vec![
            Lap {
                lap_time_ms: Some(90_000),
                is_pit: true,
                ..Default::default()
            },
            Lap {
                lap_time_ms: Some(95_000),
                ..Default::default()
            },
            Lap {
                lap_time_ms: None,
                ..Default::default()
            },
        ];
        laps.push(Lap {
            lap_time_ms: Some(80_000),
            is_cancelled: true,
            ..Default::default()
        });
        assert_eq!(timed_laps(&laps), vec![95_000]);
    }
}
