//! Live timing: polls the motogp.com live feed (or a simulator fed from a
//! stored session) and keeps the latest state for `/api/live`.

use std::{
    sync::{Arc, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use motogp_core::{
    Lap,
    live::{LiveInput, LiveState, LiveTracker},
    parse_time_ms,
    replay::{EQUAL_SPLITS, build_timelines},
};
use serde_json::{Value, json};

const FEED_URL: &str = "https://api.motogp.pulselive.com/motogp/v1/timing-gateway/livetiming-lite";

pub type Shared = Arc<RwLock<LiveState>>;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn as_u32(v: &Value) -> Option<u32> {
    v.as_u64()
        .map(|n| n as u32)
        .or_else(|| v.as_str()?.trim().parse().ok())
}

/// Parses a `livetiming-lite` payload. Field names follow the unofficial docs
/// (github.com/robschmitt/MotoGP-API); numbers may come as strings, so every
/// field is read leniently.
pub fn parse_feed(v: &Value) -> (LiveState, Vec<LiveInput>) {
    let head = &v["head"];
    let state = LiveState {
        event_short_name: head["event_shortname"].as_str().map(str::to_uppercase),
        session_name: head["session_name"].as_str().map(String::from),
        status: head["session_status_name"].as_str().map(String::from),
        ..Default::default()
    };
    let riders = v["rider"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|r| {
            let name = [r["rider_name"].as_str(), r["rider_surname"].as_str()]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Some(LiveInput {
                number: as_u32(&r["rider_number"])?,
                name,
                pos: as_u32(&r["pos"]),
                laps: as_u32(&r["num_lap"]).unwrap_or(0),
                last_lap_ms: r["last_lap_time"].as_str().and_then(parse_time_ms),
                gap_ms: r["gap_first"].as_str().and_then(parse_time_ms),
                on_pit: r["on_pit"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    (state, riders)
}

/// Builds a `livetiming-lite`-shaped payload from a stored session, `t_ms`
/// after its start. Lets the whole live path be tested outside race weekends.
/// (progress, name, number, laps done, last lap ms, timeline index)
type FeedRow<'a> = (f64, &'a str, u32, u32, Option<u32>, usize);

pub fn simulate_feed(laps: &[Lap], event_short_name: &str, t_ms: u32) -> Value {
    let timelines = build_timelines(laps, EQUAL_SPLITS);
    let mut rows: Vec<FeedRow> = timelines
        .iter()
        .enumerate()
        .map(|(i, tl)| {
            let laps_done = tl
                .crossings
                .iter()
                .filter(|c| c.0 <= t_ms && (c.1 - c.1.round()).abs() < 1e-9)
                .count() as u32
                - 1;
            let last = laps
                .iter()
                .find(|l| l.rider_number == tl.rider_number && l.lap_number == laps_done)
                .and_then(|l| l.lap_time_ms);
            (
                tl.distance_at(t_ms),
                tl.rider_name.as_str(),
                tl.rider_number,
                laps_done,
                last,
                i,
            )
        })
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Gap at the last timing line the leader crossed, like the real feed.
    let leader_line = rows.first().and_then(|r| {
        timelines[r.5]
            .crossings
            .iter()
            .rfind(|c| c.0 <= t_ms)
            .copied()
    });
    let gap_of = |i: usize| -> u32 {
        let Some((lt, ld)) = leader_line else {
            return 0;
        };
        let tl = &timelines[i];
        match tl.crossings.iter().find(|c| (c.1 - ld).abs() < 1e-9) {
            Some(c) if c.0 <= t_ms => c.0.saturating_sub(lt),
            _ => t_ms.saturating_sub(lt),
        }
    };
    let riders: serde_json::Map<String, Value> = rows
        .iter()
        .enumerate()
        .map(|(i, (_, name, number, laps_done, last, tl_index))| {
            let gap = gap_of(*tl_index);
            (
                (i + 1).to_string(),
                json!({
                    "pos": i + 1,
                    "rider_number": number.to_string(),
                    "rider_name": name,
                    "rider_surname": "",
                    "num_lap": laps_done,
                    "last_lap_time": last.map(|ms| motogp_core::fmt_lap(Some(ms))).unwrap_or_default(),
                    "gap_first": if i == 0 { "".to_string() } else { format!("{}.{:03}", gap / 1000, gap % 1000) },
                    "on_pit": false,
                }),
            )
        })
        .collect();
    json!({
        "head": { "event_shortname": event_short_name, "session_name": "Simulated race", "session_status_name": "Running" },
        "rider": riders,
    })
}

pub enum Source {
    PulseLive(reqwest::Client),
    Simulated {
        laps: Vec<Lap>,
        event_short_name: String,
        started_ms: u64,
        speed: u32,
    },
}

impl Source {
    fn time_scale(&self) -> f64 {
        match self {
            Source::PulseLive(_) => 1.0,
            Source::Simulated { speed, .. } => *speed as f64,
        }
    }

    async fn fetch(&self) -> Result<Value, String> {
        match self {
            Source::PulseLive(http) => http
                .get(FEED_URL)
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string()),
            Source::Simulated {
                laps,
                event_short_name,
                started_ms,
                speed,
            } => {
                let t = (now_ms() - started_ms) * *speed as u64;
                Ok(simulate_feed(
                    laps,
                    event_short_name,
                    t.min(u32::MAX as u64) as u32,
                ))
            }
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Source::PulseLive(_) => "pulselive",
            Source::Simulated { .. } => "simulated",
        }
    }
}

/// Polls every 2 s while something is running, every 30 s otherwise.
pub fn spawn_poller(source: Source, shared: Shared) {
    tokio::spawn(async move {
        let mut tracker = LiveTracker::default();
        loop {
            let busy = match source.fetch().await {
                Ok(v) => {
                    let (mut state, inputs) = parse_feed(&v);
                    let busy = !inputs.is_empty();
                    state.time_scale = source.time_scale();
                    state.riders = tracker.update(inputs, now_ms(), state.time_scale);
                    state.source = source.name().into();
                    *shared.write().unwrap() = state;
                    busy
                }
                Err(e) => {
                    let mut s = shared.write().unwrap();
                    s.error = Some(e);
                    s.source = source.name().into();
                    false
                }
            };
            tokio::time::sleep(Duration::from_secs(if busy { 2 } else { 30 })).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_shape_with_string_numbers() {
        let v = json!({
            "head": { "event_shortname": "qat", "session_name": "RACE", "session_status_name": "Running" },
            "rider": { "1": { "pos": 1, "rider_number": "93", "rider_name": "Marc", "rider_surname": "MARQUEZ",
                              "num_lap": "5", "last_lap_time": "1'53.456", "gap_first": "", "on_pit": false },
                       "2": { "pos": "2", "rider_number": 1, "rider_name": "Francesco", "rider_surname": "BAGNAIA",
                              "num_lap": 5, "last_lap_time": "1'53.700", "gap_first": "1.234", "on_pit": false } }
        });
        let (state, riders) = parse_feed(&v);
        assert_eq!(state.event_short_name.as_deref(), Some("QAT"));
        let m = riders.iter().find(|r| r.number == 93).unwrap();
        assert_eq!((m.laps, m.last_lap_ms, m.gap_ms), (5, Some(113_456), None));
        let b = riders.iter().find(|r| r.number == 1).unwrap();
        assert_eq!(
            (b.pos, b.gap_ms, b.name.as_str()),
            (Some(2), Some(1_234), "Francesco BAGNAIA")
        );
    }
}

#[cfg(test)]
mod sim_tests {
    use super::*;

    fn lap(rider: u32, n: u32, ms: u32) -> Lap {
        Lap {
            rider_number: rider,
            rider_name: format!("R{rider}"),
            team: None,
            lap_number: n,
            lap_time_ms: Some(ms),
            sectors_ms: [None; 4],
            top_speed_kmh: None,
            front_tyre: None,
            rear_tyre: None,
            front_tyre_age: None,
            rear_tyre_age: None,
            run_number: None,
            is_cancelled: false,
            is_pit: false,
        }
    }

    #[test]
    fn simulated_feed_round_trips_through_parser() {
        let laps: Vec<Lap> = (1..=3)
            .flat_map(|n| [lap(1, n, 100_000), lap(2, n, 101_000)])
            .collect();
        let (state, riders) = parse_feed(&simulate_feed(&laps, "DEMO", 205_000));
        assert_eq!(state.event_short_name.as_deref(), Some("DEMO"));
        let r1 = riders.iter().find(|r| r.number == 1).unwrap();
        let r2 = riders.iter().find(|r| r.number == 2).unwrap();
        assert_eq!(
            (r1.pos, r1.laps, r1.last_lap_ms),
            (Some(1), 2, Some(100_000))
        );
        assert_eq!((r2.pos, r2.laps, r2.gap_ms), (Some(2), 2, Some(2_000)));
    }
}
