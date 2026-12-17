//! motogp-ingest: fill the SQLite database served by motogp-api.
//!
//!     motogp-ingest demo                                   # synthetic data, no network
//!     motogp-ingest official --year 2025 --event QAT       # motogp.com + Analysis PDFs
//!     motogp-ingest tribute                                # Valencia 2026, Marc Márquez's last race (+ OSM layout)
//!     motogp-ingest import laps.csv --year 2026 --event-name "Jerez test" --event-short JER --session TEST
//!     motogp-ingest import session.json                    # JSON carries event + session
//!     motogp-ingest circuit layout.geojson --event-short JER
//!     motogp-ingest parse-pdf Analysis.pdf                 # debug the PDF parser
//!     motogp-ingest inject --session demo-rac --speed 10 --gps-every-ms 500   # live push test
//!     my-logger | motogp-ingest inject --stdin             # relay NDJSON live events
//!
//! Formats: docs/IMPORT.md and docs/LIVE.md.

mod fixtures;
mod inject;
mod osm;
mod pdf;
mod pulselive;

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use motogp_core::Lap;
use motogp_store::{
    self as store, EventRow, SessionRow,
    import::{EventIn, ImportPayload, SessionIn},
};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// SQLite file to write.
    #[arg(long, global = true, env = "MOTOGP_DB", default_value = "motogp.db")]
    db: String,
    #[command(subcommand)]
    cmd: Cmd,
}

/// Marc Márquez's last MotoGP race: Valencia GP, 29 November 2026.
const TRIBUTE_YEAR: u32 = 2026;
const TRIBUTE_EVENT: &str = "VAL";

#[derive(Subcommand)]
enum Cmd {
    /// Load synthetic demo data (no network).
    Demo,
    /// Fetch official sessions: motogp.com results API + Dorna Analysis PDFs (needs pdftotext).
    Official {
        #[arg(long)]
        year: u32,
        /// Event short names (QAT, POR...). Default: every finished event.
        #[arg(long = "event")]
        events: Vec<String>,
        /// Session codes. Default: RAC and SPR.
        #[arg(long = "session", default_values = ["RAC", "SPR"])]
        sessions: Vec<String>,
        #[arg(long, default_value = "motogp")]
        category: String,
    },
    /// Fetch the tribute demo: the 2026 Valencia GP (race and sprint), Marc
    /// Márquez's last MotoGP race. Same sources as `official`: the data is
    /// downloaded on this machine, it is not shipped with Kneedown.
    Tribute {
        /// Fetch only what the database lacks (results, circuit layout):
        /// safe to run at every start, it does nothing once both are there.
        #[arg(long)]
        if_missing: bool,
    },
    /// Import your own laps from a CSV or JSON file (see docs/IMPORT.md).
    Import {
        file: PathBuf,
        /// CSV only (JSON carries its own event and session).
        #[arg(long)]
        year: Option<u32>,
        #[arg(long)]
        event_name: Option<String>,
        /// Short code; also selects the circuit layout.
        #[arg(long)]
        event_short: Option<String>,
        #[arg(long)]
        event_date: Option<String>,
        /// Session code: RAC, SPR, Q2, FP1, TEST...
        #[arg(long)]
        session: Option<String>,
        #[arg(long, default_value = "motogp")]
        category: String,
    },
    /// Import a circuit layout (GeoJSON LineString, starting on the finish line, in race direction).
    Circuit {
        file: PathBuf,
        #[arg(long)]
        event_short: String,
        #[arg(long)]
        name: Option<String>,
        /// Flip the direction of the line.
        #[arg(long)]
        reverse: bool,
        /// Sector lines as lap fractions, e.g. 0.27,0.52,0.78.
        #[arg(long, value_delimiter = ',', num_args = 3)]
        splits: Option<Vec<f64>>,
    },
    /// Delete a session (and its event when it has no session left).
    Delete { session_id: String },
    /// Parse a local Analysis PDF and print a summary.
    ParsePdf { file: PathBuf },
    /// Read a track-day file (GPX, VBO, NMEA, GPS CSV, lap list), print the laps, and optionally store it.
    Trackday {
        file: PathBuf,
        #[arg(long, default_value = "Me")]
        rider: String,
        /// Circuit name (also the event name when stored).
        #[arg(long)]
        circuit: Option<String>,
        /// Store it in the database as a session, with its GPS layout as the circuit.
        #[arg(long)]
        save: bool,
    },
    /// Push live events to a running motogp-api (replay laps, or relay NDJSON from stdin).
    Inject(inject::InjectArgs),
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Inject(args) => inject::run(&cli.db, args)?,
        Cmd::Trackday {
            file,
            rider,
            circuit,
            save,
        } => trackday(&cli.db, &file, &rider, circuit, save)?,
        Cmd::ParsePdf { file } => {
            for r in pdf::parse_analysis_pdf(&file)? {
                let first = r
                    .laps
                    .first()
                    .map(|l| (l.tyres.front.clone(), l.tyres.rear.clone()));
                let nums: Vec<u32> = r.laps.iter().map(|l| l.lap_number).collect();
                let max = nums.iter().copied().max().unwrap_or(0);
                let missing: Vec<u32> = (1..=max).filter(|n| !nums.contains(n)).collect();
                println!(
                    "#{:<3} P{:<3} {:<28} {:<26} {:>2} laps (1..{max}, missing {missing:?})  tyres {:?}",
                    r.number.unwrap_or(0),
                    r.position.map_or("-".into(), |p| p.to_string()),
                    r.name,
                    r.team,
                    r.laps.len(),
                    first
                );
            }
        }
        Cmd::Demo => {
            let mut conn = store::open(&cli.db, false)?;
            fixtures::load(&mut conn)?;
            eprintln!("demo data written to {}", cli.db);
        }
        Cmd::Tribute { if_missing } => {
            let mut conn = store::open(&cli.db, false)?;
            let has_results = store::events(&conn, TRIBUTE_YEAR)?
                .iter()
                .any(|e| e.short_name.as_deref() == Some(TRIBUTE_EVENT) && !e.sessions.is_empty());
            let has_layout = store::circuit(&conn, TRIBUTE_EVENT)?.is_some();
            if if_missing && has_results && has_layout {
                return Ok(());
            }
            if !(if_missing && has_results) {
                official(
                    &mut conn,
                    TRIBUTE_YEAR,
                    &[TRIBUTE_EVENT.to_string()],
                    &["RAC".to_string(), "SPR".to_string()],
                    "motogp",
                )?;
                eprintln!("tribute: Valencia {TRIBUTE_YEAR} written to {}", cli.db);
            }
            if if_missing && has_layout {
                return Ok(());
            }
            // The replay needs the circuit: bacinger/f1-circuits has no
            // Valencia, so take it from OpenStreetMap, here too on the user's
            // machine. A failure keeps the results, without the map.
            match osm::fetch_layout(&osm::VALENCIA) {
                Ok(geojson) => {
                    store::put_circuit(
                        &conn,
                        TRIBUTE_EVENT,
                        "Circuit Ricardo Tormo",
                        &geojson,
                        None,
                        Some(&format!(
                            "Layout from OpenStreetMap, {}, downloaded on this machine. Finish line estimated at the middle of the main straight.",
                            osm::ATTRIBUTION
                        )),
                    )?;
                    eprintln!(
                        "tribute: Valencia layout from OpenStreetMap ({})",
                        osm::ATTRIBUTION
                    );
                }
                Err(e) => {
                    eprintln!("tribute: no Valencia layout ({e:#}); the replay map stays empty")
                }
            }
        }
        Cmd::Official {
            year,
            events,
            sessions,
            category,
        } => {
            let mut conn = store::open(&cli.db, false)?;
            official(&mut conn, year, &events, &sessions, &category)?;
        }
        Cmd::Import {
            file,
            year,
            event_name,
            event_short,
            event_date,
            session,
            category,
        } => {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            let payload = if file
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                serde_json::from_str::<ImportPayload>(&text)
                    .context("JSON does not match docs/IMPORT.md")?
            } else {
                let need = "CSV import needs --year, --event-name and --session";
                ImportPayload {
                    event: EventIn {
                        id: None,
                        year: year.context(need)?,
                        name: event_name.context(need)?,
                        short_name: event_short,
                        circuit: None,
                        date_start: event_date,
                    },
                    session: SessionIn {
                        id: None,
                        kind: session.context(need)?,
                        category,
                        date: None,
                    },
                    laps: store::import::laps_from_csv(&text)?,
                }
            };
            let mut conn = store::open(&cli.db, false)?;
            let report = store::import::import(&mut conn, &payload)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Cmd::Circuit {
            file,
            event_short,
            name,
            reverse,
            splits,
        } => {
            let text = std::fs::read_to_string(&file)?;
            let track =
                store::geo::track_from_geojson(&event_short, name.as_deref(), &text, reverse)?;
            let splits = splits.map(|s| [s[0], s[1], s[2]]);
            if let Some(s) = splits {
                anyhow::ensure!(
                    0.0 < s[0] && s[0] < s[1] && s[1] < s[2] && s[2] < 1.0,
                    "splits must rise between 0 and 1"
                );
            }
            let geojson = store::geo::normalized_line_string(&text, reverse)?;
            let conn = store::open(&cli.db, false)?;
            store::put_circuit(&conn, &event_short, &track.name, &geojson, splits, None)?;
            println!(
                "{}: {} ({:.0} m)",
                event_short.to_uppercase(),
                track.name,
                track.length_m
            );
        }
        Cmd::Delete { session_id } => {
            let mut conn = store::open(&cli.db, false)?;
            anyhow::ensure!(
                store::delete_session(&mut conn, &session_id)?,
                "no session {session_id}"
            );
            println!("deleted {session_id}");
        }
    }
    Ok(())
}

fn official(
    conn: &mut store::rusqlite::Connection,
    year: u32,
    events: &[String],
    sessions: &[String],
    category: &str,
) -> anyhow::Result<()> {
    let api = pulselive::Client::new()?;
    let season = api.season(year)?;
    let season_id = season["id"].as_str().unwrap_or_default();
    let cat = api.category(season_id, category)?;
    let category_id = cat["id"].as_str().unwrap_or_default();
    let tmp = tempfile::tempdir()?;
    let wanted_events: Vec<String> = events.iter().map(|e| e.to_uppercase()).collect();

    for ev in api.finished_events(season_id)? {
        if ev["test"].as_bool() == Some(true) {
            continue;
        }
        let short = ev["short_name"].as_str().unwrap_or_default();
        if !wanted_events.is_empty() && !wanted_events.contains(&short.to_uppercase()) {
            continue;
        }
        let event_id = ev["id"].as_str().unwrap_or_default();
        store::upsert_event(
            conn,
            &EventRow {
                id: event_id,
                year,
                name: ev["name"].as_str().unwrap_or(short),
                short_name: Some(short),
                circuit: ev["circuit"]["name"].as_str(),
                date_start: ev["date_start"].as_str(),
            },
        )?;

        for s in api.sessions(event_id, category_id)? {
            let kind = pulselive::session_kind(&s);
            let base = s["type"].as_str().unwrap_or_default();
            if !sessions
                .iter()
                .any(|w| w.eq_ignore_ascii_case(&kind) || w.eq_ignore_ascii_case(base))
            {
                continue;
            }
            let Some(url) = pulselive::analysis_url(&s) else {
                eprintln!("{short} {kind}: no Analysis PDF");
                continue;
            };
            let session_id = s["id"].as_str().unwrap_or_default();
            let pdf_path = tmp.path().join(format!("{year}_{short}_{kind}.pdf"));
            if let Err(e) = api.download(&url, &pdf_path) {
                eprintln!("{short} {kind}: download failed: {e:#}");
                continue;
            }
            let riders = pdf::parse_analysis_pdf(&pdf_path)?;
            let teams = api.teams(session_id).unwrap_or_default();
            let laps: Vec<Lap> = riders
                .iter()
                .flat_map(|r| {
                    let number = r.number.unwrap_or_default();
                    let team = teams
                        .get(&number)
                        .cloned()
                        .or_else(|| (!r.team.is_empty()).then(|| r.team.clone()));
                    r.laps.iter().map(move |l| Lap {
                        rider_number: number,
                        rider_name: r.name.clone(),
                        team: team.clone(),
                        lap_number: l.lap_number,
                        lap_time_ms: Some(l.lap_time_ms),
                        sectors_ms: l.sectors_ms,
                        top_speed_kmh: l.top_speed_kmh,
                        front_tyre: l.tyres.front.clone(),
                        rear_tyre: l.tyres.rear.clone(),
                        front_tyre_age: l.tyres.front_age,
                        rear_tyre_age: l.tyres.rear_age,
                        run_number: l.tyres.run_number,
                        is_cancelled: l.is_cancelled,
                        is_pit: l.is_pit,
                    })
                })
                .collect();
            store::replace_session(
                conn,
                &SessionRow {
                    id: session_id,
                    event_id,
                    category,
                    kind: &kind,
                    date: s["date"].as_str(),
                    analysis_url: Some(&url),
                },
                &laps,
            )?;
            eprintln!(
                "{short} {kind}: {} riders, {} laps",
                riders.len(),
                laps.len()
            );
        }
    }
    Ok(())
}

fn trackday(
    db: &str,
    file: &std::path::Path,
    rider: &str,
    circuit: Option<String>,
    save: bool,
) -> anyhow::Result<()> {
    use motogp_core::trackday::{analyse, parse};
    let text =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let parsed = parse(&text)?;
    let td = analyse(&parsed, 1, rider)?;
    let circuit = circuit.unwrap_or_else(|| {
        file.file_stem().map_or("Track day".into(), |s| {
            s.to_string_lossy().replace(['_', '-'], " ")
        })
    });
    println!(
        "{} · {} · {} laps{}",
        td.format,
        circuit,
        td.laps.len(),
        td.date
            .as_deref()
            .map(|d| format!(" · {d}"))
            .unwrap_or_default()
    );
    for l in &td.laps {
        let s: Vec<String> = l
            .sectors_ms
            .iter()
            .map(|s| s.map_or("–".into(), |v| format!("{:.3}", v as f64 / 1000.0)))
            .collect();
        println!(
            "  lap {:>2}  run {}  {}  [{}]  {:.0} km/h{}",
            l.lap_number,
            l.run_number.unwrap_or(1),
            motogp_core::fmt_lap(l.lap_time_ms),
            s.join(" "),
            l.top_speed_kmh.unwrap_or(0.0),
            if l.is_pit { "  slow" } else { "" }
        );
    }
    for w in &td.warnings {
        eprintln!("note: {w}");
    }
    if save {
        let short: String = circuit
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect::<String>()
            .to_uppercase();
        let short = if short.is_empty() {
            "TRACK".to_string()
        } else {
            short
        };
        let year = td
            .date
            .as_deref()
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse().ok())
            .unwrap_or(2026);
        let payload = ImportPayload {
            event: EventIn {
                id: None,
                year,
                name: circuit.clone(),
                short_name: Some(short.clone()),
                circuit: Some(circuit.clone()),
                date_start: td.date.clone(),
            },
            session: SessionIn {
                id: None,
                kind: "TRACKDAY".into(),
                category: "amateur".into(),
                date: td.date.clone(),
            },
            laps: td.laps.clone(),
        };
        let mut conn = store::open(db, false)?;
        let report = store::import::import(&mut conn, &payload)?;
        if td.layout.len() > 10 {
            let coords: Vec<[f64; 2]> = td.layout.iter().map(|p| [p.0, p.1]).collect();
            let geojson =
                serde_json::json!({"type": "LineString", "coordinates": coords}).to_string();
            store::put_circuit(
                &conn,
                &short,
                &circuit,
                &geojson,
                td.splits,
                Some("Drawn from the GPS trace of the fastest lap"),
            )?;
        }
        println!("{}", serde_json::to_string_pretty(&report)?);
    }
    Ok(())
}
