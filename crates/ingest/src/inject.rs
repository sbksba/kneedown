//! `motogp-ingest inject`: push live events to a running motogp-api.
//!
//! Either replays recorded laps (a session in the database, or a CSV) as if
//! they were happening now, or relays NDJSON events read on stdin, so any
//! timing system, logger or script can feed the live map with a pipe:
//!
//!     my-logger | motogp-ingest inject --stdin --url http://host:8000

use std::{
    io::BufRead,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use clap::Args;
use motogp_core::{
    Lap,
    push::{LiveEvent, events_from_laps},
    replay::{Splits, estimate_splits},
    track::Track,
};
use motogp_store as store;
use serde::Deserialize;

#[derive(Args)]
pub struct InjectArgs {
    /// motogp-api base URL.
    #[arg(long, env = "MOTOGP_URL", default_value = "http://localhost:8000")]
    url: String,
    /// The server's IMPORT_TOKEN.
    #[arg(long, env = "IMPORT_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// Replay this session from the database (--db).
    #[arg(long, conflicts_with_all = ["csv", "stdin"])]
    session: Option<String>,
    /// Replay laps from a CSV (docs/IMPORT.md columns); needs --event-short.
    #[arg(long, conflicts_with = "stdin")]
    csv: Option<PathBuf>,
    /// Relay NDJSON events from stdin (docs/LIVE.md), as they arrive.
    #[arg(long)]
    stdin: bool,
    /// Circuit code for --csv (also picks the layout), or to override --session's.
    #[arg(long)]
    event_short: Option<String>,
    /// Session name shown on the live page.
    #[arg(long, default_value = "LIVE")]
    session_name: String,
    /// Replay speed (2 = twice real time).
    #[arg(long, default_value_t = 1.0)]
    speed: f64,
    /// Also send simulated GPS positions every N ms of session time (replays only).
    #[arg(long)]
    gps_every_ms: Option<u32>,
}

#[derive(Deserialize)]
struct Report {
    accepted: usize,
    errors: Vec<String>,
}

struct Client {
    http: reqwest::blocking::Client,
    url: String,
    token: Option<String>,
    accepted: usize,
}

impl Client {
    fn send(&mut self, events: &[LiveEvent]) -> anyhow::Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let body = events
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        self.send_raw(body)
    }

    fn send_raw(&mut self, body: String) -> anyhow::Result<()> {
        let mut req = self
            .http
            .post(format!("{}/api/live/events", self.url))
            .body(body);
        if let Some(t) = &self.token {
            req = req.bearer_auth(t);
        }
        let res = req
            .send()
            .with_context(|| format!("cannot reach {}", self.url))?;
        let status = res.status();
        if !status.is_success() {
            bail!("{status}: {}", res.text().unwrap_or_default());
        }
        let r: Report = res.json()?;
        self.accepted += r.accepted;
        for e in r.errors {
            eprintln!("rejected: {e}");
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct SessionTrack {
    track: Track,
    splits: Splits,
}

fn fetch_track(c: &Client, short: &str) -> Option<SessionTrack> {
    let res = c
        .http
        .get(format!("{}/api/circuits/{short}", c.url))
        .send()
        .ok()?;
    res.status().is_success().then(|| res.json().ok()).flatten()
}

pub fn run(db: &str, a: InjectArgs) -> anyhow::Result<()> {
    anyhow::ensure!(a.speed > 0.0, "--speed must be positive");
    let mut c = Client {
        http: reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?,
        url: a.url.trim_end_matches('/').to_string(),
        token: a.token.clone(),
        accepted: 0,
    };

    if a.stdin {
        return relay_stdin(&mut c);
    }

    let (laps, short): (Vec<Lap>, String) = if let Some(id) = &a.session {
        let conn = store::open(db, true)?;
        let laps =
            store::laps(&conn, id, None)?.with_context(|| format!("no session {id} in {db}"))?;
        let short = match &a.event_short {
            Some(s) => s.clone(),
            None => store::session_event_short_name(&conn, id)?
                .context("session has no event code: pass --event-short")?,
        };
        (laps, short)
    } else if let Some(path) = &a.csv {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        (
            store::import::laps_from_csv(&text)?,
            a.event_short.clone().context("--csv needs --event-short")?,
        )
    } else {
        bail!("choose a source: --session, --csv or --stdin");
    };
    anyhow::ensure!(!laps.is_empty(), "no laps to replay");

    let layout = fetch_track(&c, &short);
    let splits = layout
        .as_ref()
        .map_or_else(|| estimate_splits(&laps), |l| l.splits);
    if a.gps_every_ms.is_some() && layout.is_none() {
        eprintln!("no layout for {short} on the server: sending timing only");
    }
    let events = events_from_laps(
        &laps,
        splits,
        layout.as_ref().map(|l| &l.track),
        a.gps_every_ms,
    );
    let year = chrono_year();
    c.send(&[LiveEvent::Session {
        event_short: short.clone(),
        event_name: None,
        year: Some(year),
        session: a.session_name.clone(),
        category: None,
        restart: true,
    }])?;

    let riders = laps
        .iter()
        .map(|l| l.rider_number)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let total = events.iter().filter_map(LiveEvent::t_ms).max().unwrap_or(0);
    eprintln!(
        "replaying {} laps of {riders} riders at {short} ({} of session) at x{} to {}",
        laps.len(),
        fmt_dur(total),
        a.speed,
        c.url
    );

    let start = Instant::now();
    let mut batch: Vec<LiveEvent> = Vec::new();
    let mut last_report = Instant::now();
    for ev in events {
        if let Some(t) = ev.t_ms() {
            let due = Duration::from_secs_f64(t as f64 / 1000.0 / a.speed);
            let now = start.elapsed();
            // Send what is due, then sleep until this event (batches are ~100 ms).
            if due > now + Duration::from_millis(100) {
                c.send(&batch)?;
                batch.clear();
                std::thread::sleep(due - start.elapsed().min(due));
            }
            if last_report.elapsed() > Duration::from_secs(10) {
                eprintln!("  {} / {} sent", fmt_dur(t), fmt_dur(total));
                last_report = Instant::now();
            }
        }
        batch.push(ev);
    }
    c.send(&batch)?;
    eprintln!("done: {} events accepted", c.accepted);
    Ok(())
}

fn relay_stdin(c: &mut Client) -> anyhow::Result<()> {
    eprintln!("relaying NDJSON from stdin to {}", c.url);
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Err(e) = serde_json::from_str::<LiveEvent>(&line) {
            eprintln!("skipped (not an event: {e}): {line}");
            continue;
        }
        c.send_raw(line)?;
    }
    eprintln!("stdin closed: {} events accepted", c.accepted);
    Ok(())
}

fn fmt_dur(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn chrono_year() -> u32 {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    (1970 + days * 400 / 146_097) as u32
}
