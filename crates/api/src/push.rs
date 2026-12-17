//! Live data injection: engineers push events (HTTP or WebSocket), browsers
//! follow them through `/api/live/stream` (Server-Sent Events).

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json,
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use motogp_core::{
    live::LiveSnapshot,
    push::{LiveEvent, PushSession, SessionMeta},
    replay::{EQUAL_SPLITS, Splits},
    track::Track,
};
use motogp_store::{
    self as store,
    import::{EventIn, ImportPayload, ImportReport, SessionIn},
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::{ApiError, AppState, authorize, live::now_ms};

/// Maps the injector's session clock (`t_ms`) onto wall time, so a replay at
/// ×10 or a live feed both animate at the right pace.
#[derive(Default)]
struct Clock {
    last: Option<(u64, u64)>,   // (session ms, wall ms) of the latest event
    anchor: Option<(u64, u64)>, // older point to measure the rate
    rate: f64,
}

impl Clock {
    fn observe(&mut self, t: u64, wall: u64) {
        if self.last.is_none_or(|(lt, _)| t >= lt) {
            self.last = Some((t, wall));
        }
        match self.anchor {
            None => self.anchor = Some((t, wall)),
            Some((at, aw)) if wall >= aw + 1_000 && t > at => {
                let r = (t - at) as f64 / (wall - aw) as f64;
                self.rate = if self.rate == 0.0 {
                    r
                } else {
                    0.7 * self.rate + 0.3 * r
                }
                .clamp(0.05, 200.0);
                self.anchor = Some((t, wall));
            }
            _ => {}
        }
    }

    /// Session time now; extrapolates at most 10 s past the last event.
    fn now(&self, wall: u64) -> u64 {
        let rate = if self.rate == 0.0 { 1.0 } else { self.rate };
        self.last
            .map(|(t, w)| t + ((wall.saturating_sub(w)).min(10_000) as f64 * rate) as u64)
            .unwrap_or(0)
    }
}

#[derive(Default)]
pub struct Hub {
    session: Option<PushSession>,
    track: Option<Track>,
    splits: Option<Splits>,
    clock: Clock,
    updated_wall_ms: u64,
}

pub type SharedHub = Arc<Mutex<Hub>>;

pub struct Push {
    pub hub: SharedHub,
    pub version: watch::Sender<u64>,
}

impl Default for Push {
    fn default() -> Self {
        Self {
            hub: Default::default(),
            version: watch::channel(0).0,
        }
    }
}

/// Pushed data shown instead of the public feed for this long after the last event.
const PUSH_HOLD_MS: u64 = 30 * 60 * 1000;

impl Push {
    /// The pushed session's completed laps while it is shown, else none.
    pub fn laps(&self) -> Vec<motogp_core::Lap> {
        let hub = self.hub.lock().unwrap();
        match hub.session.as_ref() {
            Some(s) if now_ms().saturating_sub(hub.updated_wall_ms) <= PUSH_HOLD_MS => s.all_laps(),
            _ => Vec::new(),
        }
    }

    /// The pushed session's snapshot if it is recent, else `None`.
    pub fn snapshot(&self) -> Option<LiveSnapshot> {
        let hub = self.hub.lock().unwrap();
        let s = hub.session.as_ref()?;
        let wall = now_ms();
        if wall.saturating_sub(hub.updated_wall_ms) > PUSH_HOLD_MS {
            return None;
        }
        let splits = hub.splits.unwrap_or(EQUAL_SPLITS);
        let session_now = hub.clock.now(wall);
        let mut snap = s.snapshot(session_now, splits, hub.track.as_ref().map(|t| t.length_m));
        // The page works in server wall time: convert session-clock rates.
        let rate = if hub.clock.rate == 0.0 {
            1.0
        } else {
            hub.clock.rate
        };
        for r in &mut snap.riders {
            r.rate = r.rate.map(|x| x * rate);
        }
        snap.server_now_ms = wall;
        Some(snap)
    }
}

#[derive(Serialize, Default)]
pub struct PushReport {
    pub accepted: usize,
    pub errors: Vec<String>,
}

/// Accepts one JSON event, a JSON array, or NDJSON (one event per line).
fn parse_events(body: &str) -> Result<Vec<LiveEvent>, String> {
    let t = body.trim();
    if t.starts_with('[') {
        return serde_json::from_str(t).map_err(|e| format!("bad JSON array: {e}"));
    }
    t.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

fn apply_all(state: &AppState, events: Vec<LiveEvent>) -> PushReport {
    let mut report = PushReport::default();
    let wall = now_ms();
    {
        let mut hub = state.push.hub.lock().unwrap();
        for ev in events {
            if let LiveEvent::Session {
                event_short,
                event_name,
                year,
                session,
                category,
                restart,
            } = ev
            {
                let meta = SessionMeta {
                    event_short,
                    event_name,
                    year,
                    session,
                    category,
                };
                if restart || hub.session.as_ref().is_none_or(|s| s.meta != meta) {
                    let conn = state.db.lock().unwrap();
                    let track = state
                        .circuits
                        .for_event(&conn, &meta.event_short, &[])
                        .ok()
                        .flatten();
                    hub.splits = track.as_ref().map(|t| t.splits);
                    hub.track = track.map(|t| t.track);
                    hub.session = Some(PushSession::new(meta));
                    hub.clock = Clock::default();
                }
                report.accepted += 1;
                continue;
            }
            let t = match &ev {
                LiveEvent::Sector { t_ms, .. }
                | LiveEvent::Position { t_ms, .. }
                | LiveEvent::Pit { t_ms, .. } => Some(*t_ms),
                _ => None,
            };
            let splits = hub.splits.unwrap_or(EQUAL_SPLITS);
            let Hub {
                session,
                track,
                clock,
                ..
            } = &mut *hub;
            let Some(session) = session.as_mut() else {
                report.errors.push("send a `session` event first".into());
                continue;
            };
            match session.apply(ev, splits, track.as_ref()) {
                Ok(()) => {
                    report.accepted += 1;
                    if let Some(t) = t {
                        clock.observe(t, wall);
                    }
                }
                Err(e) => report.errors.push(e),
            }
        }
        hub.updated_wall_ms = wall;
    }
    report.errors.truncate(50);
    state.push.version.send_modify(|v| *v += 1);
    report
}

pub async fn post_events(
    State(s): State<AppState>,
    headers: HeaderMap,
    body: String,
) -> Result<Json<PushReport>, ApiError> {
    authorize(&s, &headers)?;
    let events = parse_events(&body).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(apply_all(&s, events)))
}

#[derive(Deserialize)]
pub struct WsQuery {
    token: Option<String>,
}

/// WebSocket ingest: each text message is an event, an array or NDJSON; the
/// server answers each message with a report. The token goes in the
/// Authorization header or, for clients that cannot set it, `?token=`.
pub async fn ws_ingest(
    State(s): State<AppState>,
    mut headers: HeaderMap,
    Query(q): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    if let Some(t) = q.token {
        headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {t}")
                .parse()
                .map_err(|_| (StatusCode::BAD_REQUEST, "bad token".into()))?,
        );
    }
    authorize(&s, &headers)?;
    Ok(ws
        .on_upgrade(move |socket| ws_loop(socket, s))
        .into_response())
}

async fn ws_loop(mut socket: WebSocket, s: AppState) {
    while let Some(Ok(msg)) = socket.recv().await {
        let reply = match msg {
            Message::Text(t) => match parse_events(&t) {
                Ok(evs) => serde_json::to_string(&apply_all(&s, evs)).unwrap_or_default(),
                Err(e) => serde_json::json!({ "accepted": 0, "errors": [e] }).to_string(),
            },
            Message::Close(_) => break,
            _ => continue,
        };
        if socket.send(Message::Text(reply.into())).await.is_err() {
            break;
        }
    }
}

/// Server-Sent Events: a snapshot whenever data changes (at most 4 per second)
/// and at least once per second.
pub async fn stream(
    State(s): State<AppState>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let mut rx = s.push.version.subscribe();
    let stream = async_stream::stream! {
        loop {
            let snap = crate::current_snapshot(&s);
            yield Ok(Event::default().event("snapshot").data(serde_json::to_string(&snap).unwrap_or_default()));
            let _ = tokio::time::timeout(Duration::from_secs(1), rx.changed()).await;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    };
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// Archives the pushed session as a regular session (laps completed so far).
pub async fn save(
    State(s): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ImportReport>, ApiError> {
    authorize(&s, &headers)?;
    let payload = {
        let hub = s.push.hub.lock().unwrap();
        let session = hub
            .session
            .as_ref()
            .ok_or((StatusCode::NOT_FOUND, "no pushed session".to_string()))?;
        let m = &session.meta;
        ImportPayload {
            event: EventIn {
                id: None,
                year: m.year.unwrap_or(2026),
                name: m
                    .event_name
                    .clone()
                    .unwrap_or_else(|| m.event_short.clone()),
                short_name: Some(m.event_short.clone()),
                circuit: None,
                date_start: None,
            },
            session: SessionIn {
                id: None,
                kind: m.session.clone(),
                category: m.category.clone().unwrap_or_else(|| "motogp".into()),
                date: None,
            },
            laps: session.all_laps(),
        }
    };
    store::import::import(&mut s.db.lock().unwrap(), &payload)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("{e:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_follows_a_fast_replay() {
        let mut c = Clock::default();
        c.observe(0, 1_000);
        c.observe(10_000, 2_000); // 10 s of session in 1 s
        c.observe(20_000, 3_000);
        assert!((c.rate - 10.0).abs() < 1e-6, "{}", c.rate);
        assert_eq!(c.now(3_500), 25_000);
    }

    #[test]
    fn body_formats() {
        let one = r#"{"type":"end"}"#;
        assert_eq!(parse_events(one).unwrap().len(), 1);
        assert_eq!(parse_events(&format!("[{one},{one}]")).unwrap().len(), 2);
        assert_eq!(parse_events(&format!("{one}\n\n{one}\n")).unwrap().len(), 2);
        assert!(
            parse_events("{\"type\":\"nope\"}")
                .unwrap_err()
                .contains("line 1")
        );
    }
}
