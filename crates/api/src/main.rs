//! motogp-api: HTTP API over the SQLite database, the live feed, and the
//! built WASM front-end (STATIC_DIR), so one service runs the whole web-app.
//!
//! Imports (POST /api/import, /api/import/csv, PUT /api/circuits/{event},
//! DELETE /api/sessions/{id}) are off unless IMPORT_TOKEN is set; callers
//! then send `Authorization: Bearer <token>`. Formats: docs/IMPORT.md.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use motogp_core::{EventSummary, Lap, Stint, build_stints};
use motogp_store::{
    self as store,
    import::{EventIn, ImportPayload, ImportReport, SessionIn},
    rusqlite::Connection,
};
use serde::{Deserialize, Serialize};
use tower_http::{cors::CorsLayer, services::ServeDir};

mod circuits;
mod live;
mod pit;
mod push;

type Db = Arc<Mutex<Connection>>;

#[derive(Clone)]
pub struct AppState {
    db: Db,
    circuits: Arc<circuits::Circuits>,
    live: live::Shared,
    push: Arc<push::Push>,
    pit: Arc<pit::Pit>,
    import_token: Option<Arc<str>>,
    /// The address phones use to reach this server (QR codes), when it is not
    /// the one the pits' screen opened, e.g. a laptop behind an HTTPS tunnel.
    public_url: Option<Arc<str>>,
}

pub(crate) type ApiError = (StatusCode, String);
type ApiResult<T> = Result<Json<T>, ApiError>;

fn internal(e: impl std::fmt::Display) -> ApiError {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

fn bad_request(e: impl std::fmt::Display) -> ApiError {
    (StatusCode::BAD_REQUEST, format!("{e:#}"))
}

fn not_found(what: &str) -> ApiError {
    (StatusCode::NOT_FOUND, format!("{what} not found"))
}

/// 30 MB: a full season of laps as JSON is well under that.
const MAX_BODY: usize = 30 * 1024 * 1024;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/config", get(config))
        .route("/api/seasons", get(seasons))
        .route("/api/seasons/{year}/events", get(events))
        .route("/api/sessions/{id}", axum::routing::delete(delete_session))
        .route("/api/sessions/{id}/laps", get(laps))
        .route("/api/sessions/{id}/stints", get(stints))
        .route("/api/sessions/{id}/track", get(track))
        .route("/api/circuits", get(circuit_list))
        .route("/api/circuits/{event}", get(circuit).put(put_circuit))
        .route("/api/import", post(import_json))
        .route("/api/import/csv", post(import_csv))
        .route("/api/live", get(live_state))
        .route("/api/live/laps", get(live_laps))
        .route("/api/live/stream", get(push::stream))
        .route("/api/live/events", post(push::post_events))
        .route("/api/live/ingest", get(push::ws_ingest))
        .route("/api/live/save", post(push::save))
        .route("/api/pit", post(pit::open))
        .route(
            "/api/pit/{room}",
            get(pit::get_latest).post(pit::update).delete(pit::close),
        )
        .route("/api/pit/{room}/stream", get(pit::stream))
        .route("/api/board", post(pit::open_board))
        .route(
            "/api/board/{board}",
            get(pit::get_board).delete(pit::close_board),
        )
        .route("/api/board/{board}/join", post(pit::join_board))
        .route("/api/board/{board}/day", get(pit::day_board))
        .route("/api/share", post(pit::share_put))
        .route("/api/share/{id}", get(pit::share_get))
        .route(
            "/api/board/{board}/riders/{room}",
            axum::routing::delete(pit::remove_rider),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(state)
        .layer(CorsLayer::permissive())
}

#[derive(Serialize)]
struct Config {
    version: &'static str,
    imports_enabled: bool,
    pit_share: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    public_url: Option<String>,
}

/// `PUBLIC_URL`: an absolute http(s) origin, kept without its trailing slash.
fn public_url(raw: &str) -> anyhow::Result<Option<Arc<str>>> {
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty() {
        return Ok(None);
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| anyhow::anyhow!("PUBLIC_URL must start with https:// (got {url})"))?;
    anyhow::ensure!(
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-.:[]/_".contains(c)),
        "PUBLIC_URL is not a plain address: {url}"
    );
    Ok(Some(Arc::from(url)))
}

async fn config(State(s): State<AppState>) -> Json<Config> {
    Json(Config {
        version: env!("CARGO_PKG_VERSION"),
        imports_enabled: s.import_token.is_some(),
        pit_share: s.pit.enabled(),
        public_url: s.public_url.as_deref().map(str::to_owned),
    })
}

/// Constant-time comparison of the bearer token.
pub(crate) fn authorize(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let Some(expected) = &state.import_token else {
        return Err((
            StatusCode::FORBIDDEN,
            "imports are disabled on this server (set IMPORT_TOKEN)".into(),
        ));
    };
    let given = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    let same = a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0;
    if same {
        Ok(())
    } else {
        Err((
            StatusCode::UNAUTHORIZED,
            "missing or wrong bearer token".into(),
        ))
    }
}

async fn seasons(State(s): State<AppState>) -> ApiResult<Vec<u32>> {
    Ok(Json(
        store::seasons(&s.db.lock().unwrap()).map_err(internal)?,
    ))
}

async fn events(State(s): State<AppState>, Path(year): Path<u32>) -> ApiResult<Vec<EventSummary>> {
    Ok(Json(
        store::events(&s.db.lock().unwrap(), year).map_err(internal)?,
    ))
}

fn session_laps(conn: &Connection, id: &str, rider: Option<u32>) -> Result<Vec<Lap>, ApiError> {
    store::laps(conn, id, rider)
        .map_err(internal)?
        .ok_or_else(|| not_found("session"))
}

#[derive(Deserialize)]
struct LapsQuery {
    rider: Option<u32>,
}

async fn laps(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LapsQuery>,
) -> ApiResult<Vec<Lap>> {
    Ok(Json(session_laps(&s.db.lock().unwrap(), &id, q.rider)?))
}

async fn stints(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Vec<Stint>> {
    Ok(Json(build_stints(&session_laps(
        &s.db.lock().unwrap(),
        &id,
        None,
    )?)))
}

async fn track(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<circuits::SessionTrack> {
    let conn = s.db.lock().unwrap();
    let short = store::session_event_short_name(&conn, &id)
        .map_err(internal)?
        .ok_or_else(|| not_found("session"))?;
    let laps = session_laps(&conn, &id, None)?;
    s.circuits
        .for_event(&conn, &short, &laps)
        .map_err(internal)?
        .map(Json)
        .ok_or_else(|| not_found(&format!("layout for event {short:?}")))
}

async fn circuit(
    State(s): State<AppState>,
    Path(event): Path<String>,
) -> ApiResult<circuits::SessionTrack> {
    let conn = s.db.lock().unwrap();
    s.circuits
        .for_event(&conn, &event, &[])
        .map_err(internal)?
        .map(Json)
        .ok_or_else(|| not_found("layout"))
}

async fn circuit_list(State(s): State<AppState>) -> ApiResult<Vec<circuits::CircuitInfo>> {
    Ok(Json(
        s.circuits.list(&s.db.lock().unwrap()).map_err(internal)?,
    ))
}

async fn import_json(
    State(s): State<AppState>,
    headers: HeaderMap,
    body: String,
) -> ApiResult<ImportReport> {
    authorize(&s, &headers)?;
    let payload: ImportPayload = serde_json::from_str(&body).map_err(bad_request)?;
    Ok(Json(
        store::import::import(&mut s.db.lock().unwrap(), &payload).map_err(bad_request)?,
    ))
}

#[derive(Deserialize)]
struct CsvQuery {
    year: u32,
    event_name: String,
    event_short: Option<String>,
    event_date: Option<String>,
    session: String,
    category: Option<String>,
}

async fn import_csv(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CsvQuery>,
    body: String,
) -> ApiResult<ImportReport> {
    authorize(&s, &headers)?;
    let payload = ImportPayload {
        event: EventIn {
            id: None,
            year: q.year,
            name: q.event_name,
            short_name: q.event_short,
            circuit: None,
            date_start: q.event_date,
        },
        session: SessionIn {
            id: None,
            kind: q.session,
            category: q.category.unwrap_or_else(|| "motogp".into()),
            date: None,
        },
        laps: store::import::laps_from_csv(&body).map_err(bad_request)?,
    };
    Ok(Json(
        store::import::import(&mut s.db.lock().unwrap(), &payload).map_err(bad_request)?,
    ))
}

#[derive(Deserialize)]
struct CircuitQuery {
    name: Option<String>,
    #[serde(default)]
    reverse: bool,
    /// `0.27,0.52,0.78`
    splits: Option<String>,
    note: Option<String>,
}

async fn put_circuit(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(event): Path<String>,
    Query(q): Query<CircuitQuery>,
    body: String,
) -> ApiResult<circuits::CircuitInfo> {
    authorize(&s, &headers)?;
    let track = store::geo::track_from_geojson(&event, q.name.as_deref(), &body, q.reverse)
        .map_err(bad_request)?;
    let splits = match q.splits.as_deref() {
        None | Some("") => None,
        Some(txt) => {
            let v: Vec<f64> = txt
                .split(',')
                .map(|x| x.trim().parse())
                .collect::<Result<_, _>>()
                .map_err(bad_request)?;
            match v[..] {
                [a, b, c] if 0.0 < a && a < b && b < c && c < 1.0 => Some([a, b, c]),
                _ => {
                    return Err(bad_request(
                        "splits: three rising fractions between 0 and 1, e.g. 0.27,0.52,0.78",
                    ));
                }
            }
        }
    };
    let geojson = store::geo::normalized_line_string(&body, q.reverse).map_err(bad_request)?;
    store::put_circuit(
        &s.db.lock().unwrap(),
        &event,
        &track.name,
        &geojson,
        splits,
        q.note.as_deref(),
    )
    .map_err(internal)?;
    Ok(Json(circuits::CircuitInfo {
        event_short_name: event.to_uppercase(),
        name: track.name,
        length_m: track.length_m,
        source: "imported",
    }))
}

async fn delete_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    authorize(&s, &headers)?;
    if store::delete_session(&mut s.db.lock().unwrap(), &id).map_err(internal)? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found("session"))
    }
}

/// Pushed data when there is a recent pushed session, else the public feed.
pub fn current_snapshot(s: &AppState) -> motogp_core::live::LiveSnapshot {
    s.push
        .snapshot()
        .unwrap_or_else(|| s.live.read().unwrap().to_snapshot(live::now_ms()))
}

/// Laps completed in the pushed live session, for the lap chart and the
/// stints. The public feed has no lap list: empty then.
async fn live_laps(State(s): State<AppState>) -> Json<Vec<Lap>> {
    Json(s.push.laps())
}

async fn live_state(State(s): State<AppState>) -> Json<motogp_core::live::LiveSnapshot> {
    Json(current_snapshot(&s))
}

/// LIVE_SOURCE: `pulselive` (default), `sim:<session id>` to replay a stored
/// session as a live feed (LIVE_SIM_SPEED, default 1), or `off`.
fn live_source(conn: &Connection) -> anyhow::Result<Option<live::Source>> {
    let spec = std::env::var("LIVE_SOURCE").unwrap_or_else(|_| "pulselive".into());
    if spec == "off" {
        return Ok(None);
    }
    if let Some(id) = spec.strip_prefix("sim:") {
        let laps = store::laps(conn, id, None)?
            .ok_or_else(|| anyhow::anyhow!("LIVE_SOURCE: no session {id}"))?;
        let event = store::session_event_short_name(conn, id)?.unwrap_or_default();
        let speed = std::env::var("LIVE_SIM_SPEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        return Ok(Some(live::Source::Simulated {
            laps,
            event_short_name: event,
            started_ms: live::now_ms(),
            speed,
        }));
    }
    let http = reqwest::Client::builder()
        .user_agent(concat!("motogp-stints/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    Ok(Some(live::Source::PulseLive(http)))
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.into())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = env_or("MOTOGP_DB", "motogp.db");
    let read_only = env_or("READ_ONLY", "false") == "true";
    let conn = store::open(&path, read_only)?;
    let import_token = std::env::var("IMPORT_TOKEN")
        .ok()
        .filter(|t| !t.is_empty() && !read_only);
    if let Some(t) = &import_token {
        anyhow::ensure!(t.len() >= 16, "IMPORT_TOKEN must be at least 16 characters");
    }
    let circuits =
        circuits::Circuits::load(std::path::Path::new(&env_or("CIRCUITS_DIR", "circuits")))?;
    let live_shared = live::Shared::default();
    if let Some(src) = live_source(&conn)? {
        live::spawn_poller(src, live_shared.clone());
    }
    let imports = if import_token.is_some() {
        "imports ON"
    } else {
        "imports off"
    };
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        circuits: Arc::new(circuits),
        live: live_shared,
        push: Default::default(),
        pit: Arc::new(pit::Pit::new(
            std::env::var("PIT_SHARE").map_or(true, |v| v != "off"),
        )),
        import_token: import_token.map(Arc::from),
        public_url: public_url(&env_or("PUBLIC_URL", ""))?,
    };
    let app = router(state).fallback_service(ServeDir::new(env_or("STATIC_DIR", "front/dist")));

    let port: u16 = env_or("PORT", "8000").parse()?;
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    eprintln!("listening on http://{addr} (db: {path}, {imports})");
    let server = axum::serve(tokio::net::TcpListener::bind(addr).await?, app);
    // Stop at once on SIGTERM (docker/podman stop) or Ctrl-C. A graceful drain
    // would wait for the live streams, which never end on their own.
    tokio::select! {
        r = server => r?,
        _ = shutdown_signal() => eprintln!("shutting down"),
    }
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = tokio::signal::ctrl_c() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const TOKEN: &str = "test-token-0123456789";

    fn test_db() -> Db {
        let conn = store::open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO events VALUES ('e1', 2025, 'Test GP', 'QAT', 'Circuit', '2025-03-01');
             INSERT INTO sessions VALUES ('s1', 'e1', 'motogp', 'RAC', NULL, NULL);
             INSERT INTO laps (session_id, rider_number, rider_name, lap_number, lap_time_ms, rear_tyre, run_number)
             VALUES ('s1', 93, 'M', 1, 117000, 'Slick-Soft', 1), ('s1', 93, 'M', 2, 113000, 'Slick-Soft', 1),
                    ('s1', 93, 'M', 3, 113100, 'Slick-Soft', 1), ('s1', 93, 'M', 4, 113200, 'Slick-Soft', 1);",
        )
        .unwrap();
        Arc::new(Mutex::new(conn))
    }

    fn state(token: Option<&str>) -> AppState {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../circuits");
        AppState {
            db: test_db(),
            circuits: Arc::new(circuits::Circuits::load(std::path::Path::new(dir)).unwrap()),
            live: Default::default(),
            push: Default::default(),
            pit: Default::default(),
            import_token: token.map(Arc::from),
            public_url: None,
        }
    }

    #[test]
    fn public_url_is_an_http_origin() {
        assert_eq!(public_url("").unwrap(), None);
        assert_eq!(
            public_url(" https://pits.example.org/ ")
                .unwrap()
                .as_deref(),
            Some("https://pits.example.org")
        );
        assert!(public_url("pits.example.org").is_err());
        assert!(public_url("https://x.org/\"><script>").is_err());
    }

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: &str,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = axum::http::Request::builder().method(method).uri(uri);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let res = app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                serde_json::Value::String(String::from_utf8_lossy(&bytes).into())
            }),
        )
    }

    async fn get_json(uri: &str) -> (StatusCode, serde_json::Value) {
        call(&router(state(None)), "GET", uri, None, "").await
    }

    #[tokio::test]
    async fn imports_need_the_token() {
        let off = router(state(None));
        let (st, _) = call(
            &off,
            "POST",
            "/api/import/csv?year=2026&event_name=T&session=RAC",
            None,
            "x",
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let on = router(state(Some(TOKEN)));
        let (st, _) = call(
            &on,
            "POST",
            "/api/import/csv?year=2026&event_name=T&session=RAC",
            Some("wrong-token-0123456789"),
            "x",
        )
        .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn csv_import_then_read_then_delete() {
        let app = router(state(Some(TOKEN)));
        let csv = "rider_number,rider_name,lap_number,lap_time\n7,A,1,1'45.000\n7,A,2,1'40.000\n8,B,1,1'46.000\n";
        let (st, rep) = call(
            &app,
            "POST",
            "/api/import/csv?year=2026&event_name=Jerez%20test&event_short=JER&session=TEST",
            Some(TOKEN),
            csv,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{rep}");
        assert_eq!(
            (rep["laps"].as_u64(), rep["riders"].as_u64()),
            (Some(3), Some(2))
        );
        let sid = rep["session_id"].as_str().unwrap().to_string();
        let (_, laps) = call(&app, "GET", &format!("/api/sessions/{sid}/laps"), None, "").await;
        assert_eq!(laps.as_array().unwrap().len(), 3);
        let (st, _) = call(
            &app,
            "DELETE",
            &format!("/api/sessions/{sid}"),
            Some(TOKEN),
            "",
        )
        .await;
        assert_eq!(st, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn bad_csv_is_a_400_with_the_line() {
        let app = router(state(Some(TOKEN)));
        let (st, v) = call(
            &app,
            "POST",
            "/api/import/csv?year=2026&event_name=T&session=RAC",
            Some(TOKEN),
            "rider_number,lap_number,lap_time\n7,1,oops\n",
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(v.as_str().unwrap().contains("line 2"), "{v}");
    }

    #[tokio::test]
    async fn imported_circuit_overrides_bundled() {
        let app = router(state(Some(TOKEN)));
        let pts: Vec<String> = (0..40)
            .map(|i| {
                let a = i as f64 / 40.0 * std::f64::consts::TAU;
                format!(
                    "[{:.6},{:.6}]",
                    51.45 + 0.01 * a.cos(),
                    25.49 + 0.008 * a.sin()
                )
            })
            .collect();
        let gj = format!(
            r#"{{"type":"LineString","coordinates":[{}]}}"#,
            pts.join(",")
        );
        let (st, v) = call(
            &app,
            "PUT",
            "/api/circuits/qat?name=My%20Losail&splits=0.3,0.5,0.8",
            Some(TOKEN),
            &gj,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let (_, t) = call(&app, "GET", "/api/sessions/s1/track", None, "").await;
        assert_eq!(
            (t["source"].as_str(), t["track"]["name"].as_str()),
            (Some("imported"), Some("My Losail"))
        );
        assert_eq!(t["splits_estimated"], false);
    }

    #[tokio::test]
    async fn events_with_sessions() {
        let (st, v) = get_json("/api/seasons/2025/events").await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v[0]["sessions"][0]["kind"], "RAC");
    }

    #[tokio::test]
    async fn stints_from_laps() {
        let (_, v) = get_json("/api/sessions/s1/stints").await;
        assert_eq!(v[0]["clean_laps"], 3);
        assert_eq!(v[0]["drop_off_ms_per_lap"], 100.0);
    }

    #[tokio::test]
    async fn track_for_session() {
        let (st, v) = get_json("/api/sessions/s1/track").await;
        assert_eq!(st, StatusCode::OK);
        let len = v["track"]["length_m"].as_f64().unwrap();
        assert!(
            (5000.0..5800.0).contains(&len),
            "Losail is 5380 m, got {len}"
        );
        assert_eq!(v["splits_estimated"], true);
    }

    #[tokio::test]
    async fn pushed_events_drive_live_and_can_be_saved() {
        let app = router(state(Some(TOKEN)));
        let mut lines = vec![
            r#"{"type":"session","event_short":"QAT","event_name":"Push GP","year":2026,"session":"FP1"}"#.to_string(),
            r#"{"type":"rider","rider_number":93,"rider_name":"M. Marquez"}"#.to_string(),
        ];
        let mut t = 0;
        for lap in 1..=2u32 {
            for sector in 1..=4u8 {
                t += 28_000;
                lines.push(format!(r#"{{"type":"sector","t_ms":{t},"rider_number":93,"lap":{lap},"sector":{sector},"time_ms":28000}}"#));
            }
        }
        let body = lines.join("\n");
        let (st, _) = call(&app, "POST", "/api/live/events", None, &body).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        let (st, rep) = call(&app, "POST", "/api/live/events", Some(TOKEN), &body).await;
        assert_eq!(st, StatusCode::OK, "{rep}");
        assert_eq!(rep["accepted"], 10, "{rep}");
        let (_, laps) = call(&app, "GET", "/api/live/laps", None, "").await;
        assert_eq!(laps.as_array().map(Vec::len), Some(2), "{laps}");
        let (_, snap) = call(&app, "GET", "/api/live", None, "").await;
        assert_eq!(snap["source"], "push");
        assert_eq!(snap["riders"][0]["laps"], 2);
        assert_eq!(snap["best_sectors"][0]["rider_number"], 93);
        let (st, rep) = call(&app, "POST", "/api/live/save", Some(TOKEN), "").await;
        assert_eq!(st, StatusCode::OK, "{rep}");
        assert_eq!(rep["laps"], 2, "{rep}");
    }

    #[tokio::test]
    async fn unknown_session_is_404() {
        let (st, _) = get_json("/api/sessions/nope/laps").await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    async fn pit_call(
        app: &Router,
        method: &str,
        uri: &str,
        key: &str,
        body: String,
    ) -> StatusCode {
        let req = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header("x-pit-key", key)
            .body(Body::from(body))
            .unwrap();
        app.clone().oneshot(req).await.unwrap().status()
    }

    #[tokio::test]
    async fn share_link_keeps_a_signed_session() {
        let app = router(state(None));
        let session: motogp_core::trackday::StoredSession = serde_json::from_str(include_str!(
            "../../../examples/import/trackday/kneedown-session.json"
        ))
        .unwrap();
        let key = motogp_core::profile::DeviceKey::from_seed([3; 32]);
        let body = serde_json::to_string(&motogp_core::share::SharedSession::new(
            &session,
            "Zoé",
            "",
            Some(&key),
        ))
        .unwrap();
        let (st, v) = call(&app, "POST", "/api/share", None, &body).await;
        assert_eq!(st, StatusCode::OK);
        let id = v["id"].as_str().unwrap();
        let (st, back) = call(&app, "GET", &format!("/api/share/{id}"), None, "").await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(back["rider"], "Zoé");
        let (st, _) = call(&app, "POST", "/api/share", None, "{\"format\":\"x\"}").await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, _) = call(&app, "GET", "/api/share/nope", None, "").await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn pit_room_relays_updates_until_closed() {
        let app = router(state(None));
        let (st, room) = call(&app, "POST", "/api/pit", None, "").await;
        assert_eq!(st, StatusCode::OK);
        let (id, key) = (
            room["room"].as_str().unwrap(),
            room["key"].as_str().unwrap(),
        );
        let run = motogp_core::trackday_live::LiveRun::new(1, "Me", &[]);
        let update = |layout: bool| {
            serde_json::to_string(&motogp_core::pit::PitUpdate {
                rider: "Me".into(),
                circuit: "Oval".into(),
                status: run.status(),
                laps: vec![],
                layout: layout.then(|| vec![(7.0, 45.0), (7.001, 45.0)]),
                received_ms: 0,
                ended: false,
                session: None,
                goal_ms: None,
            })
            .unwrap()
        };
        let uri = format!("/api/pit/{id}");
        assert_eq!(
            pit_call(&app, "POST", &uri, "wrong", update(true)).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            pit_call(&app, "POST", &uri, key, update(true)).await,
            StatusCode::NO_CONTENT
        );
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        // later updates without the layout keep the one sent first
        assert_eq!(
            pit_call(&app, "POST", &uri, key, update(false)).await,
            StatusCode::NO_CONTENT
        );
        let (st, latest) = get_json_on(&app, &uri).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(latest["rider"], "Me");
        assert_eq!(latest["layout"].as_array().map(Vec::len), Some(2));
        assert!(latest["received_ms"].as_u64().unwrap() > 0);
        assert_eq!(
            pit_call(&app, "DELETE", &uri, key, String::new()).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(get_json_on(&app, &uri).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn pit_room_keeps_the_saved_session_after_the_end() {
        let app = router(state(None));
        let (_, room) = call(&app, "POST", "/api/pit", None, "").await;
        let (id, key) = (
            room["room"].as_str().unwrap(),
            room["key"].as_str().unwrap(),
        );
        let run = motogp_core::trackday_live::LiveRun::new(1, "Me", &[]);
        let session = motogp_core::trackday::StoredSession {
            version: 1,
            id: "s1".into(),
            circuit: "Oval".into(),
            rider: "Me".into(),
            date: Some("2026-12-12".into()),
            source: "LIVE".into(),
            laps: vec![],
            layout: vec![(7.0, 45.0), (7.001, 45.0)],
            splits: None,
            finish: Some((7.0, 45.0)),
            length_m: Some(80.0),
            notes: String::new(),
            logbook: None,
            utc_hours: None,
        };
        let last = serde_json::to_string(&motogp_core::pit::PitUpdate {
            rider: "Me".into(),
            circuit: "Oval".into(),
            status: run.status(),
            laps: vec![],
            layout: None,
            received_ms: 0,
            ended: true,
            session: Some(session),
            goal_ms: None,
        })
        .unwrap();
        let uri = format!("/api/pit/{id}");
        assert_eq!(
            pit_call(&app, "POST", &uri, key, last.clone()).await,
            StatusCode::NO_CONTENT
        );
        // still readable, with the session, but closed to new updates
        let (st, latest) = get_json_on(&app, &uri).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(latest["ended"], true);
        assert_eq!(latest["session"]["id"], "s1");
        assert_eq!(
            pit_call(&app, "POST", &uri, key, last).await,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn riders_join_a_pit_board_with_their_room_key() {
        let app = router(state(None));
        let (st, b) = call(&app, "POST", "/api/board", None, r#"{"name":"Club day"}"#).await;
        assert_eq!(st, StatusCode::OK);
        let (board, bkey) = (b["board"].as_str().unwrap(), b["key"].as_str().unwrap());
        let (_, room) = call(&app, "POST", "/api/pit", None, "").await;
        let (rid, rkey) = (
            room["room"].as_str().unwrap(),
            room["key"].as_str().unwrap(),
        );
        let join = |key: &str| {
            serde_json::json!({"room": rid, "key": key, "name": "Alex", "number": 12}).to_string()
        };
        let uri = format!("/api/board/{board}/join");
        assert_eq!(
            pit_call(&app, "POST", &uri, "", join("not-the-key")).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            pit_call(&app, "POST", &uri, "", join(rkey)).await,
            StatusCode::NO_CONTENT
        );
        let (st, got) = get_json_on(&app, &format!("/api/board/{board}")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(got["name"], "Club day");
        assert_eq!(got["riders"][0]["name"], "Alex");
        assert_eq!(got["riders"][0]["number"], 12);
        // removing needs the board key
        let del = format!("/api/board/{board}/riders/{rid}");
        let req = |key: &str| {
            axum::http::Request::builder()
                .method("DELETE")
                .uri(&del)
                .header("x-board-key", key)
                .body(Body::empty())
                .unwrap()
        };
        let res = app.clone().oneshot(req("wrong")).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        let res = app.clone().oneshot(req(bkey)).await.unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let (_, got) = get_json_on(&app, &format!("/api/board/{board}")).await;
        assert_eq!(got["riders"].as_array().map(Vec::len), Some(0));
        // closing the board needs its key too
        let close = |key: &str| {
            axum::http::Request::builder()
                .method("DELETE")
                .uri(format!("/api/board/{board}"))
                .header("x-board-key", key)
                .body(Body::empty())
                .unwrap()
        };
        let res = app.clone().oneshot(close("wrong")).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        let res = app.clone().oneshot(close(bkey)).await.unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let (st, _) = get_json_on(&app, &format!("/api/board/{board}")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn pit_board_keeps_the_day_leaderboard_by_group() {
        let app = router(state(None));
        let (_, b) = call(
            &app,
            "POST",
            "/api/board",
            None,
            r#"{"name":"Club","groups":["Rouge"," Bleu ","rouge",""]}"#,
        )
        .await;
        let board = b["board"].as_str().unwrap().to_string();
        let (_, got) = get_json_on(&app, &format!("/api/board/{board}")).await;
        assert_eq!(got["groups"], serde_json::json!(["Rouge", "Bleu"]));
        let run = motogp_core::trackday_live::LiveRun::new(1, "Me", &[]);
        // two sessions of one rider (same device key), one of another
        let mut rooms = vec![];
        for (name, group, times) in [
            ("Alex", "bleu", vec![100_000u32, 98_000, 97_000, 95_000]),
            ("Alex", "Bleu", vec![94_000]),
            ("Bea", "Vert", vec![96_000]),
        ] {
            let (_, room) = call(&app, "POST", "/api/pit", None, "").await;
            let (rid, rkey) = (
                room["room"].as_str().unwrap().to_string(),
                room["key"].as_str().unwrap().to_string(),
            );
            let rider_key = if name == "Alex" {
                "ab".repeat(32)
            } else {
                String::new()
            };
            let join = serde_json::json!({"room": rid, "key": rkey, "name": name, "group": group, "rider_key": rider_key});
            assert_eq!(
                pit_call(
                    &app,
                    "POST",
                    &format!("/api/board/{board}/join"),
                    "",
                    join.to_string()
                )
                .await,
                StatusCode::NO_CONTENT
            );
            let laps = times
                .iter()
                .enumerate()
                .map(|(k, t)| motogp_core::Lap {
                    lap_number: k as u32 + 1,
                    lap_time_ms: Some(*t),
                    ..Default::default()
                })
                .collect();
            let u = motogp_core::pit::PitUpdate {
                rider: name.into(),
                circuit: "Oval".into(),
                status: run.status(),
                laps,
                layout: None,
                received_ms: 0,
                ended: false,
                session: None,
                goal_ms: None,
            };
            let uri = format!("/api/pit/{rid}");
            assert_eq!(
                pit_call(
                    &app,
                    "POST",
                    &uri,
                    &rkey,
                    serde_json::to_string(&u).unwrap()
                )
                .await,
                StatusCode::NO_CONTENT
            );
            rooms.push((uri, rkey));
        }
        let day = format!("/api/board/{board}/day");
        let (st, d) = get_json_on(&app, &day).await;
        assert_eq!(st, StatusCode::OK);
        let rows = d["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["name"], "Alex");
        assert_eq!(rows[0]["best_ms"], 94_000);
        assert_eq!(rows[0]["sessions"], 2);
        assert_eq!(rows[0]["group"], "Bleu");
        assert_eq!(rows[0]["progress_ms"], 97_000 - 94_000);
        // a group the board does not offer is dropped
        assert_eq!(rows[1]["group"], serde_json::Value::Null);
        // the rider's rooms close: the day keeps their laps
        for (uri, key) in &rooms {
            assert_eq!(
                pit_call(&app, "DELETE", uri, key, String::new()).await,
                StatusCode::NO_CONTENT
            );
        }
        let (_, d) = get_json_on(&app, &day).await;
        assert_eq!(d["rows"][0]["best_ms"], 94_000);
        assert_eq!(d["rows"].as_array().unwrap().len(), 2);
    }

    async fn get_json_on(app: &Router, uri: &str) -> (StatusCode, serde_json::Value) {
        call(app, "GET", uri, None, "").await
    }

    #[tokio::test]
    async fn pit_sharing_can_be_disabled() {
        let mut st = state(None);
        st.pit = Arc::new(pit::Pit::new(false));
        let (code, _) = call(&router(st), "POST", "/api/pit", None, "").await;
        assert_eq!(code, StatusCode::FORBIDDEN);
    }
}
