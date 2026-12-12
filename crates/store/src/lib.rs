//! SQLite storage shared by `motogp-api` and `motogp-ingest`, plus the
//! import formats engineers use to bring their own data (see `docs/IMPORT.md`).

use motogp_core::{EventSummary, Lap, SessionRef};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

pub mod geo;
pub mod import;

pub use rusqlite;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS events (
    id TEXT PRIMARY KEY,
    year INTEGER NOT NULL,
    name TEXT NOT NULL,
    short_name TEXT,
    circuit TEXT,
    date_start TEXT
);
CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id),
    category TEXT NOT NULL,
    kind TEXT NOT NULL,
    date TEXT,
    analysis_url TEXT
);
CREATE TABLE IF NOT EXISTS laps (
    session_id TEXT NOT NULL REFERENCES sessions(id),
    rider_number INTEGER NOT NULL,
    rider_name TEXT NOT NULL,
    team TEXT,
    lap_number INTEGER NOT NULL,
    lap_time_ms INTEGER,
    s1_ms INTEGER, s2_ms INTEGER, s3_ms INTEGER, s4_ms INTEGER,
    top_speed_kmh REAL,
    front_tyre TEXT, rear_tyre TEXT,
    front_tyre_age INTEGER, rear_tyre_age INTEGER,
    run_number INTEGER,
    is_cancelled INTEGER NOT NULL DEFAULT 0,
    is_pit INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (session_id, rider_number, lap_number)
);
-- Circuit layouts imported by users; they take precedence over circuits/ files.
CREATE TABLE IF NOT EXISTS circuits (
    event_short_name TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    geojson TEXT NOT NULL,
    splits TEXT,
    note TEXT
);
CREATE INDEX IF NOT EXISTS idx_events_year ON events(year);
CREATE INDEX IF NOT EXISTS idx_sessions_event ON sessions(event_id);
"#;

/// Opens (and creates if needed) the database. `read_only` for a public
/// deployment that never takes imports.
pub fn open(path: &str, read_only: bool) -> anyhow::Result<Connection> {
    if read_only {
        return Ok(Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?);
    }
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")?;
    conn.execute_batch(SCHEMA_SQL)?;
    Ok(conn)
}

pub fn open_in_memory() -> anyhow::Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA_SQL)?;
    Ok(conn)
}

// ── writes ──────────────────────────────────────────────────────────────────

pub struct EventRow<'a> {
    pub id: &'a str,
    pub year: u32,
    pub name: &'a str,
    pub short_name: Option<&'a str>,
    pub circuit: Option<&'a str>,
    pub date_start: Option<&'a str>,
}

pub fn upsert_event(conn: &Connection, e: &EventRow) -> anyhow::Result<()> {
    conn.execute(
        "INSERT INTO events (id, year, name, short_name, circuit, date_start) VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET year=?2, name=?3, short_name=?4, circuit=?5, date_start=?6",
        params![e.id, e.year, e.name, e.short_name, e.circuit, e.date_start],
    )?;
    Ok(())
}

pub struct SessionRow<'a> {
    pub id: &'a str,
    pub event_id: &'a str,
    pub category: &'a str,
    pub kind: &'a str,
    pub date: Option<&'a str>,
    pub analysis_url: Option<&'a str>,
}

/// Replaces the session and all its laps in one transaction.
pub fn replace_session(conn: &mut Connection, s: &SessionRow, laps: &[Lap]) -> anyhow::Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO sessions (id, event_id, category, kind, date, analysis_url) VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET event_id=?2, category=?3, kind=?4, date=?5, analysis_url=?6",
        params![s.id, s.event_id, s.category, s.kind, s.date, s.analysis_url],
    )?;
    tx.execute("DELETE FROM laps WHERE session_id = ?1", [s.id])?;
    {
        let mut stmt = tx.prepare(
            "INSERT OR REPLACE INTO laps (session_id, rider_number, rider_name, team, lap_number, lap_time_ms,
             s1_ms, s2_ms, s3_ms, s4_ms, top_speed_kmh, front_tyre, rear_tyre, front_tyre_age, rear_tyre_age,
             run_number, is_cancelled, is_pit) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
        )?;
        for l in laps {
            stmt.execute(params![
                s.id,
                l.rider_number,
                l.rider_name,
                l.team,
                l.lap_number,
                l.lap_time_ms,
                l.sectors_ms[0],
                l.sectors_ms[1],
                l.sectors_ms[2],
                l.sectors_ms[3],
                l.top_speed_kmh,
                l.front_tyre,
                l.rear_tyre,
                l.front_tyre_age,
                l.rear_tyre_age,
                l.run_number,
                l.is_cancelled,
                l.is_pit,
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Deletes a session and its laps, then the event if it has no session left.
/// Returns false when the session does not exist.
pub fn delete_session(conn: &mut Connection, id: &str) -> anyhow::Result<bool> {
    let tx = conn.transaction()?;
    let event: Option<String> = tx
        .query_row("SELECT event_id FROM sessions WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(event) = event else { return Ok(false) };
    tx.execute("DELETE FROM laps WHERE session_id = ?1", [id])?;
    tx.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
    tx.execute("DELETE FROM events WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM sessions WHERE event_id = ?1)", [&event])?;
    tx.commit()?;
    Ok(true)
}

pub fn put_circuit(
    conn: &Connection,
    event_short_name: &str,
    name: &str,
    geojson: &str,
    splits: Option<[f64; 3]>,
    note: Option<&str>,
) -> anyhow::Result<()> {
    conn.execute(
        "INSERT INTO circuits (event_short_name, name, geojson, splits, note) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(event_short_name) DO UPDATE SET name=?2, geojson=?3, splits=?4, note=?5",
        params![
            event_short_name.to_uppercase(),
            name,
            geojson,
            splits.map(|s| serde_json::to_string(&s).unwrap()),
            note
        ],
    )?;
    Ok(())
}

// ── reads ───────────────────────────────────────────────────────────────────

pub fn seasons(conn: &Connection) -> anyhow::Result<Vec<u32>> {
    let mut stmt = conn.prepare("SELECT DISTINCT year FROM events ORDER BY year DESC")?;
    Ok(stmt
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

pub fn events(conn: &Connection, year: u32) -> anyhow::Result<Vec<EventSummary>> {
    let mut stmt = conn.prepare(
        "SELECT id, year, name, short_name, circuit, date_start FROM events WHERE year = ?1 ORDER BY date_start, name",
    )?;
    let mut events: Vec<EventSummary> = stmt
        .query_map([year], |r| {
            Ok(EventSummary {
                id: r.get(0)?,
                year: r.get(1)?,
                name: r.get(2)?,
                short_name: r.get(3)?,
                circuit: r.get(4)?,
                date_start: r.get(5)?,
                sessions: vec![],
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut s = conn.prepare(
        "SELECT id, kind, category FROM sessions WHERE event_id = ?1 ORDER BY date, kind",
    )?;
    for e in &mut events {
        e.sessions = s
            .query_map([&e.id], |r| {
                Ok(SessionRef {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    category: r.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
    }
    Ok(events)
}

/// Event short name of a session; `None` if the session does not exist.
pub fn session_event_short_name(
    conn: &Connection,
    session_id: &str,
) -> anyhow::Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(e.short_name, '') FROM sessions s JOIN events e ON e.id = s.event_id WHERE s.id = ?1",
            [session_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Laps of a session, `None` if the session does not exist.
pub fn laps(
    conn: &Connection,
    session_id: &str,
    rider: Option<u32>,
) -> anyhow::Result<Option<Vec<Lap>>> {
    if conn
        .query_row("SELECT 1 FROM sessions WHERE id = ?1", [session_id], |_| {
            Ok(())
        })
        .optional()?
        .is_none()
    {
        return Ok(None);
    }
    let mut stmt = conn.prepare(
        "SELECT rider_number, rider_name, team, lap_number, lap_time_ms, s1_ms, s2_ms, s3_ms, s4_ms,
                top_speed_kmh, front_tyre, rear_tyre, front_tyre_age, rear_tyre_age, run_number,
                is_cancelled, is_pit
         FROM laps WHERE session_id = ?1 AND (?2 IS NULL OR rider_number = ?2)
         ORDER BY rider_number, lap_number",
    )?;
    let laps = stmt
        .query_map(params![session_id, rider], |r| {
            Ok(Lap {
                rider_number: r.get(0)?,
                rider_name: r.get(1)?,
                team: r.get(2)?,
                lap_number: r.get(3)?,
                lap_time_ms: r.get(4)?,
                sectors_ms: [r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?],
                top_speed_kmh: r.get(9)?,
                front_tyre: r.get(10)?,
                rear_tyre: r.get(11)?,
                front_tyre_age: r.get(12)?,
                rear_tyre_age: r.get(13)?,
                run_number: r.get(14)?,
                is_cancelled: r.get(15)?,
                is_pit: r.get(16)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Some(laps))
}

pub struct CircuitRow {
    pub name: String,
    pub geojson: String,
    pub splits: Option<[f64; 3]>,
    pub note: Option<String>,
}

pub fn circuit(conn: &Connection, event_short_name: &str) -> anyhow::Result<Option<CircuitRow>> {
    Ok(conn
        .query_row(
            "SELECT name, geojson, splits, note FROM circuits WHERE event_short_name = ?1",
            [event_short_name.to_uppercase()],
            |r| {
                let splits: Option<String> = r.get(2)?;
                Ok(CircuitRow {
                    name: r.get(0)?,
                    geojson: r.get(1)?,
                    splits: splits.and_then(|s| serde_json::from_str(&s).ok()),
                    note: r.get(3)?,
                })
            },
        )
        .optional()?)
}
