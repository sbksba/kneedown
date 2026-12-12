//! Circuit layouts: bundled files in `circuits/`, overridden by layouts
//! imported into the database, plus the sector-line estimate.

use std::{collections::HashMap, path::Path};

use anyhow::Context;
use motogp_core::{
    Lap,
    replay::{Splits, estimate_splits},
    track::Track,
};
use motogp_store::{self as store, rusqlite::Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize)]
struct IndexEntry {
    file: String,
    note: Option<String>,
    splits: Option<Splits>,
    #[serde(default)]
    reverse: bool,
}

struct Circuit {
    track: Track,
    note: Option<String>,
    splits: Option<Splits>,
}

#[derive(Default)]
pub struct Circuits(HashMap<String, Circuit>);

#[derive(Serialize)]
pub struct SessionTrack {
    pub track: Track,
    /// Lap fractions where sectors 2, 3 and 4 start.
    pub splits: Splits,
    /// True when the sector lines are estimated from sector times.
    pub splits_estimated: bool,
    pub note: Option<String>,
    /// `bundled` (circuits/ folder) or `imported` (database).
    pub source: &'static str,
}

#[derive(Serialize)]
pub struct CircuitInfo {
    pub event_short_name: String,
    pub name: String,
    pub length_m: f64,
    pub source: &'static str,
}

impl Circuits {
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let index_path = dir.join("index.json");
        if !index_path.exists() {
            return Ok(Self::default());
        }
        let index: HashMap<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(&index_path)?)
                .context("circuits/index.json")?;
        let mut out = HashMap::new();
        for (event, v) in index {
            let Ok(entry) = serde_json::from_value::<IndexEntry>(v) else {
                continue;
            }; // _comment
            let raw = std::fs::read_to_string(dir.join(&entry.file))?;
            let id = entry.file.trim_end_matches(".geojson");
            let track = store::geo::track_from_geojson(id, None, &raw, entry.reverse)
                .with_context(|| format!("circuits/{}", entry.file))?;
            out.insert(
                event.to_uppercase(),
                Circuit {
                    track,
                    note: entry.note,
                    splits: entry.splits,
                },
            );
        }
        Ok(Self(out))
    }

    pub fn for_event(
        &self,
        conn: &Connection,
        event_short_name: &str,
        laps: &[Lap],
    ) -> anyhow::Result<Option<SessionTrack>> {
        let key = event_short_name.to_uppercase();
        if let Some(row) = store::circuit(conn, &key)? {
            let track = store::geo::track_from_geojson(&key, Some(&row.name), &row.geojson, false)?;
            return Ok(Some(SessionTrack {
                track,
                splits: row.splits.unwrap_or_else(|| estimate_splits(laps)),
                splits_estimated: row.splits.is_none(),
                note: row.note,
                source: "imported",
            }));
        }
        Ok(self.0.get(&key).map(|c| SessionTrack {
            track: c.track.clone(),
            splits: c.splits.unwrap_or_else(|| estimate_splits(laps)),
            splits_estimated: c.splits.is_none(),
            note: c.note.clone(),
            source: "bundled",
        }))
    }

    pub fn list(&self, conn: &Connection) -> anyhow::Result<Vec<CircuitInfo>> {
        let mut out: HashMap<String, CircuitInfo> = self
            .0
            .iter()
            .map(|(k, c)| {
                (
                    k.clone(),
                    CircuitInfo {
                        event_short_name: k.clone(),
                        name: c.track.name.clone(),
                        length_m: c.track.length_m,
                        source: "bundled",
                    },
                )
            })
            .collect();
        let mut stmt = conn.prepare("SELECT event_short_name FROM circuits")?;
        let keys: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for k in keys {
            if let Some(t) = self.for_event(conn, &k, &[])? {
                out.insert(
                    k.clone(),
                    CircuitInfo {
                        event_short_name: k,
                        name: t.track.name,
                        length_m: t.track.length_m,
                        source: "imported",
                    },
                );
            }
        }
        let mut v: Vec<CircuitInfo> = out.into_values().collect();
        v.sort_by(|a, b| a.event_short_name.cmp(&b.event_short_name));
        Ok(v)
    }
}
