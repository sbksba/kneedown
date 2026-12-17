//! Types shared by the ingest tool, the API and the WASM front-end, plus the
//! stint analysis. No I/O here, so it compiles to `wasm32` as well.

use serde::{Deserialize, Serialize};

pub mod bests;
pub mod goal;
pub mod live;
pub mod logbook;
pub mod pit;
pub mod profile;
pub mod push;
pub mod replay;
pub mod report;
pub mod share;
pub mod stints;
pub mod track;
pub mod trackday;
pub mod trackday_live;
pub mod weather;
pub use stints::{Stint, build_stints};

/// One lap from Dorna's Analysis PDF.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lap {
    pub rider_number: u32,
    #[serde(default)]
    pub rider_name: String,
    pub team: Option<String>,
    pub lap_number: u32,
    pub lap_time_ms: Option<u32>,
    /// The four official timing sectors (T1..T4).
    #[serde(default)]
    pub sectors_ms: [Option<u32>; 4],
    pub top_speed_kmh: Option<f32>,
    pub front_tyre: Option<String>,
    pub rear_tyre: Option<String>,
    /// Laps already done on the tyre when the run started; 0 = new.
    pub front_tyre_age: Option<u32>,
    pub rear_tyre_age: Option<u32>,
    pub run_number: Option<u32>,
    /// Lap time cancelled by race direction (track limits, yellow flags...).
    #[serde(default)]
    pub is_cancelled: bool,
    #[serde(default)]
    pub is_pit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRef {
    pub id: String,
    /// PulseLive code: RAC, SPR, Q1, Q2, PR, FP1, WUP...
    pub kind: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSummary {
    pub id: String,
    pub year: u32,
    pub name: String,
    pub short_name: Option<String>,
    pub circuit: Option<String>,
    pub date_start: Option<String>,
    pub sessions: Vec<SessionRef>,
}

/// `113523` -> `1'53.523`
pub fn fmt_lap(ms: Option<u32>) -> String {
    match ms {
        None => "–".into(),
        Some(ms) => format!(
            "{}'{:02}.{:03}",
            ms / 60_000,
            (ms % 60_000) / 1000,
            ms % 1000
        ),
    }
}

/// Parses `1'53.523` (lap) or `24.123` (sector) into milliseconds.
pub fn parse_time_ms(s: &str) -> Option<u32> {
    let s = s.trim().trim_matches('*');
    let (min, rest) = match s.split_once('\'') {
        Some((m, r)) => (m.parse::<u32>().ok()?, r),
        None => (0, s),
    };
    let (sec, frac) = rest.split_once('.')?;
    let sec: u32 = sec.parse().ok()?;
    let frac = format!("{frac:0<3}");
    let ms: u32 = frac.get(..3)?.parse().ok()?;
    Some(min * 60_000 + sec * 1000 + ms)
}

/// `Slick-Medium` -> `Medium`
pub fn short_compound(c: &str) -> &str {
    c.strip_prefix("Slick-").unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_round_trip() {
        assert_eq!(parse_time_ms("1'53.523"), Some(113_523));
        assert_eq!(parse_time_ms("24.1"), Some(24_100));
        assert_eq!(parse_time_ms("*2'01.004*"), Some(121_004));
        assert_eq!(fmt_lap(Some(113_523)), "1'53.523");
        assert_eq!(parse_time_ms("abc"), None);
    }
}
