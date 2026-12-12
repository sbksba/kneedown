//! Import formats for engineers bringing their own data. The reference is
//! `docs/IMPORT.md`; keep the two in step.
//!
//! - JSON: `{ "event": {...}, "session": {...}, "laps": [...] }`, laps in the
//!   same shape the API returns (times in ms).
//! - CSV: one row per lap, times written `1'53.456`, `113.456` (seconds) or
//!   `113456` (ms); event and session given next to the file.

use std::collections::HashSet;

use anyhow::{Context, bail};
use motogp_core::Lap;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::{EventRow, SessionRow, replace_session, upsert_event};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventIn {
    /// Stable id; derived from year + short name (or name) when absent.
    pub id: Option<String>,
    pub year: u32,
    pub name: String,
    /// Short code (QAT, MUG, or your own). Also the key of the circuit layout.
    pub short_name: Option<String>,
    pub circuit: Option<String>,
    /// ISO date, used to sort events.
    pub date_start: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionIn {
    /// Stable id; `<event id>-<kind>` when absent.
    pub id: Option<String>,
    /// RAC, SPR, Q1, Q2, FP1, PR, WUP, TEST... any short code.
    pub kind: String,
    #[serde(default = "default_category")]
    pub category: String,
    pub date: Option<String>,
}

fn default_category() -> String {
    "motogp".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportPayload {
    pub event: EventIn,
    pub session: SessionIn,
    pub laps: Vec<Lap>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub event_id: String,
    pub session_id: String,
    pub riders: usize,
    pub laps: usize,
    pub warnings: Vec<String>,
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Parses `1'53.456`, `113.456` (seconds) or `113456` (ms). Empty = none.
pub fn parse_time(s: &str) -> Result<Option<u32>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if s.contains('\'') || s.contains('.') {
        let ms = if s.contains('\'') {
            motogp_core::parse_time_ms(s)
        } else {
            s.parse::<f64>()
                .ok()
                .filter(|v| *v >= 0.0)
                .map(|v| (v * 1000.0).round() as u32)
        };
        return ms.map(Some).ok_or_else(|| format!("bad time {s:?}"));
    }
    s.parse::<u32>()
        .map(Some)
        .map_err(|_| format!("bad time {s:?}"))
}

fn parse_bool(s: &str) -> Result<bool, String> {
    match s.trim().to_lowercase().as_str() {
        "" | "0" | "false" | "no" | "n" => Ok(false),
        "1" | "true" | "yes" | "y" | "*" | "p" => Ok(true),
        other => Err(format!("bad boolean {other:?}")),
    }
}

/// CSV columns. Only `rider_number`, `lap_number` and `lap_time` are required.
pub const CSV_COLUMNS: &[&str] = &[
    "rider_number",
    "rider_name",
    "team",
    "lap_number",
    "lap_time",
    "s1",
    "s2",
    "s3",
    "s4",
    "top_speed_kmh",
    "front_tyre",
    "rear_tyre",
    "front_tyre_age",
    "rear_tyre_age",
    "run_number",
    "cancelled",
    "pit",
];

/// Reads laps from CSV (comma or semicolon separated, header row required).
pub fn laps_from_csv(text: &str) -> anyhow::Result<Vec<Lap>> {
    let first_line = text.lines().next().unwrap_or_default();
    let delimiter = if first_line.matches(';').count() > first_line.matches(',').count() {
        b';'
    } else {
        b','
    };
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr
        .headers()?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    for required in ["rider_number", "lap_number", "lap_time"] {
        if !headers.iter().any(|h| h == required) {
            bail!(
                "missing column {required:?} (columns: {})",
                CSV_COLUMNS.join(", ")
            );
        }
    }
    let unknown: Vec<&String> = headers
        .iter()
        .filter(|h| !CSV_COLUMNS.contains(&h.as_str()))
        .collect();
    if !unknown.is_empty() {
        bail!(
            "unknown column(s) {unknown:?} (columns: {})",
            CSV_COLUMNS.join(", ")
        );
    }
    let col = |name: &str| headers.iter().position(|h| h == name);

    let mut laps = Vec::new();
    for (i, rec) in rdr.records().enumerate() {
        let line = i + 2; // header is line 1
        let rec = rec.with_context(|| format!("line {line}"))?;
        let get = |name: &str| col(name).and_then(|c| rec.get(c)).unwrap_or("").trim();
        let opt_str = |name: &str| Some(get(name)).filter(|s| !s.is_empty()).map(String::from);
        let opt_u32 = |name: &str| -> anyhow::Result<Option<u32>> {
            let v = get(name);
            if v.is_empty() {
                return Ok(None);
            }
            v.parse()
                .map(Some)
                .with_context(|| format!("line {line}: {name} must be a whole number, got {v:?}"))
        };
        let time = |name: &str| {
            parse_time(get(name)).map_err(|e| anyhow::anyhow!("line {line}: {name}: {e}"))
        };
        let rider_number = opt_u32("rider_number")?
            .with_context(|| format!("line {line}: rider_number is empty"))?;
        laps.push(Lap {
            rider_number,
            rider_name: opt_str("rider_name").unwrap_or_else(|| format!("#{rider_number}")),
            team: opt_str("team"),
            lap_number: opt_u32("lap_number")?
                .with_context(|| format!("line {line}: lap_number is empty"))?,
            lap_time_ms: time("lap_time")?,
            sectors_ms: [time("s1")?, time("s2")?, time("s3")?, time("s4")?],
            top_speed_kmh: match get("top_speed_kmh") {
                "" => None,
                v => Some(
                    v.parse()
                        .with_context(|| format!("line {line}: top_speed_kmh {v:?}"))?,
                ),
            },
            front_tyre: opt_str("front_tyre"),
            rear_tyre: opt_str("rear_tyre"),
            front_tyre_age: opt_u32("front_tyre_age")?,
            rear_tyre_age: opt_u32("rear_tyre_age")?,
            run_number: opt_u32("run_number")?,
            is_cancelled: parse_bool(get("cancelled"))
                .map_err(|e| anyhow::anyhow!("line {line}: cancelled: {e}"))?,
            is_pit: parse_bool(get("pit")).map_err(|e| anyhow::anyhow!("line {line}: pit: {e}"))?,
        });
    }
    Ok(laps)
}

/// Checks the payload and returns warnings for things that look wrong but
/// can still be stored.
pub fn validate(p: &ImportPayload) -> anyhow::Result<Vec<String>> {
    if p.event.name.trim().is_empty() {
        bail!("event.name is empty");
    }
    if !(1949..=2200).contains(&p.event.year) {
        bail!("event.year {} looks wrong", p.event.year);
    }
    if p.session.kind.trim().is_empty() {
        bail!("session.kind is empty");
    }
    if p.laps.is_empty() {
        bail!("no laps");
    }
    let mut seen = HashSet::new();
    let mut warnings = Vec::new();
    for l in &p.laps {
        if l.lap_number == 0 {
            bail!("rider #{}: lap_number starts at 1", l.rider_number);
        }
        if !seen.insert((l.rider_number, l.lap_number)) {
            bail!(
                "rider #{} lap {} appears twice",
                l.rider_number,
                l.lap_number
            );
        }
        if let (Some(t), true) = (l.lap_time_ms, l.sectors_ms.iter().all(Option::is_some)) {
            let sum: u32 = l.sectors_ms.iter().map(|s| s.unwrap()).sum();
            if sum.abs_diff(t) > 50 {
                warnings.push(format!(
                    "rider #{} lap {}: sectors add up to {} ms, lap time is {} ms",
                    l.rider_number, l.lap_number, sum, t
                ));
            }
        }
        if l.lap_time_ms
            .is_some_and(|t| !(10_000..=1_200_000).contains(&t))
        {
            warnings.push(format!(
                "rider #{} lap {}: lap time {:?} ms looks wrong",
                l.rider_number, l.lap_number, l.lap_time_ms
            ));
        }
    }
    warnings.truncate(20);
    Ok(warnings)
}

/// Validates and stores a payload (replacing a session with the same id).
pub fn import(conn: &mut Connection, p: &ImportPayload) -> anyhow::Result<ImportReport> {
    let warnings = validate(p)?;
    let event_id = p.event.id.clone().unwrap_or_else(|| {
        format!(
            "{}-{}",
            p.event.year,
            slug(p.event.short_name.as_deref().unwrap_or(&p.event.name))
        )
    });
    let kind = p.session.kind.trim().to_uppercase();
    let session_id = p
        .session
        .id
        .clone()
        .unwrap_or_else(|| format!("{event_id}-{}", slug(&kind)));
    upsert_event(
        conn,
        &EventRow {
            id: &event_id,
            year: p.event.year,
            name: p.event.name.trim(),
            short_name: p.event.short_name.as_deref().map(str::trim),
            circuit: p.event.circuit.as_deref(),
            date_start: p.event.date_start.as_deref(),
        },
    )?;
    replace_session(
        conn,
        &SessionRow {
            id: &session_id,
            event_id: &event_id,
            category: &p.session.category,
            kind: &kind,
            date: p.session.date.as_deref(),
            analysis_url: None,
        },
        &p.laps,
    )?;
    let riders = p
        .laps
        .iter()
        .map(|l| l.rider_number)
        .collect::<HashSet<_>>()
        .len();
    Ok(ImportReport {
        event_id,
        session_id,
        riders,
        laps: p.laps.len(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "rider_number,rider_name,team,lap_number,lap_time,s1,s2,s3,s4,front_tyre,rear_tyre,cancelled,pit
7,Test Rider,My Team,1,1'57.120,30.100,29.000,31.000,27.020,Medium,Soft,,
7,Test Rider,My Team,2,113.800,29100,28200,29600,26900,Medium,Soft,0,
7,Test Rider,My Team,3,113900,,,,,Medium,Soft,yes,
";

    #[test]
    fn csv_time_formats_and_flags() {
        let laps = laps_from_csv(CSV).unwrap();
        assert_eq!(laps.len(), 3);
        assert_eq!(laps[0].lap_time_ms, Some(117_120));
        assert_eq!(laps[0].sectors_ms[3], Some(27_020));
        assert_eq!(laps[1].lap_time_ms, Some(113_800));
        assert_eq!(laps[1].sectors_ms[0], Some(29_100));
        assert_eq!(laps[2].lap_time_ms, Some(113_900));
        assert!(laps[2].is_cancelled && !laps[2].is_pit);
        assert_eq!(laps[0].team.as_deref(), Some("My Team"));
    }

    #[test]
    fn csv_semicolons_and_minimal_columns() {
        let laps = laps_from_csv("rider_number;lap_number;lap_time\n12;1;1'40.000\n").unwrap();
        assert_eq!(
            (laps[0].rider_name.as_str(), laps[0].lap_time_ms),
            ("#12", Some(100_000))
        );
    }

    #[test]
    fn csv_errors_name_the_line_and_column() {
        let e = laps_from_csv("rider_number,lap_number,lap_time\n7,1,abc\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("line 2") && e.contains("lap_time"), "{e}");
        let e = laps_from_csv("rider,lap_number,lap_time\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("rider_number"), "{e}");
    }

    #[test]
    fn json_import_round_trip() {
        let json = r#"{
            "event": { "year": 2026, "name": "Private test", "short_name": "TST" },
            "session": { "kind": "test" },
            "laps": [ { "rider_number": 7, "lap_number": 1, "lap_time_ms": 100000 } ]
        }"#;
        let p: ImportPayload = serde_json::from_str(json).unwrap();
        let mut conn = crate::open_in_memory().unwrap();
        let r = import(&mut conn, &p).unwrap();
        assert_eq!(
            (r.event_id.as_str(), r.session_id.as_str()),
            ("2026-tst", "2026-tst-test")
        );
        let laps = crate::laps(&conn, &r.session_id, None).unwrap().unwrap();
        assert_eq!(laps[0].lap_time_ms, Some(100_000));
        assert!(crate::delete_session(&mut conn, &r.session_id).unwrap());
        assert!(crate::events(&conn, 2026).unwrap().is_empty());
    }

    #[test]
    fn duplicate_laps_rejected_and_sector_mismatch_warned() {
        let mut laps = laps_from_csv(CSV).unwrap();
        laps[1].sectors_ms[0] = Some(1);
        let p = ImportPayload {
            event: EventIn {
                id: None,
                year: 2026,
                name: "X".into(),
                short_name: None,
                circuit: None,
                date_start: None,
            },
            session: SessionIn {
                id: None,
                kind: "RAC".into(),
                category: "motogp".into(),
                date: None,
            },
            laps: laps.clone(),
        };
        assert_eq!(validate(&p).unwrap().len(), 1);
        let mut dup = p.clone();
        dup.laps.push(laps[0].clone());
        assert!(validate(&dup).is_err());
    }
}
