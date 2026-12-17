//! Integration tests: the real `motogp-api` binary, started as a process
//! with its environment variables, and called over real HTTP.
//!
//! The unit tests in `src/main.rs` call the router in memory. These tests
//! cover what they cannot: start-up from the environment, the SQLite file
//! kept across a restart, the web-app files, the SSE streams over a real
//! socket and the stop on SIGTERM.

use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use motogp_core::{
    pit::PitUpdate, profile::DeviceKey, share::SharedSession, trackday::StoredSession,
    trackday_live::LiveRun,
};
use serde_json::Value;

const TOKEN: &str = "it-token-0123456789abcdef";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One server process on a free port, killed when dropped.
struct Server {
    child: Child,
    base: String,
}

impl Server {
    fn start(dir: &Path, extra: &[(&str, &str)]) -> Server {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_motogp-api"));
        cmd.env_clear()
            .env("PORT", port.to_string())
            .env("MOTOGP_DB", dir.join("it.db"))
            .env("STATIC_DIR", dir.join("www"))
            .env("CIRCUITS_DIR", repo().join("circuits"))
            .env("LIVE_SOURCE", "off")
            .env("IMPORT_TOKEN", TOKEN)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in extra {
            cmd.env(k, v);
        }
        let server = Server {
            child: cmd.spawn().expect("start motogp-api"),
            base: format!("http://127.0.0.1:{port}"),
        };
        server.wait_ready();
        server
    }

    fn wait_ready(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if std::net::TcpStream::connect(self.base.trim_start_matches("http://")).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("motogp-api did not listen on {}", self.base);
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn temp_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("www")).unwrap();
    std::fs::write(
        dir.path().join("www/index.html"),
        "<!DOCTYPE html><title>Kneedown</title>",
    )
    .unwrap();
    dir
}

async fn json(res: reqwest::Response) -> Value {
    let status = res.status();
    let text = res.text().await.unwrap();
    assert!(status.is_success(), "{status}: {text}");
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

/// Read an SSE stream until a chunk holds `needle`, or fail after 10 s.
async fn wait_in_stream(res: &mut reqwest::Response, needle: &str) -> String {
    let mut seen = String::new();
    let read = async {
        while let Some(chunk) = res.chunk().await.unwrap() {
            seen.push_str(&String::from_utf8_lossy(&chunk));
            if seen.contains(needle) {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .unwrap_or_else(|_| panic!("{needle:?} not in the stream"));
    seen
}

#[tokio::test]
async fn serves_the_app_and_its_config() {
    let dir = temp_dir();
    let s = Server::start(dir.path(), &[]);
    let http = reqwest::Client::new();

    let page = http.get(s.url("/")).send().await.unwrap();
    assert!(page.text().await.unwrap().contains("<title>Kneedown"));
    let health = http.get(s.url("/api/health")).send().await.unwrap();
    assert_eq!(health.text().await.unwrap(), "ok");

    let cfg = json(http.get(s.url("/api/config")).send().await.unwrap()).await;
    assert_eq!(cfg["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(cfg["imports_enabled"], true);
    assert_eq!(cfg["pit_share"], true);

    // The bundled circuits come from CIRCUITS_DIR.
    let circuits = json(http.get(s.url("/api/circuits")).send().await.unwrap()).await;
    assert!(!circuits.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn imported_laps_stay_after_a_restart() {
    let dir = temp_dir();
    let http = reqwest::Client::new();
    let csv = std::fs::read_to_string(repo().join("examples/laps.csv")).unwrap();

    let sid = {
        let s = Server::start(dir.path(), &[]);
        let denied = http
            .post(s.url("/api/import/csv?year=2026&event_name=IT&session=RAC"))
            .body(csv.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 401);
        let rep = json(
            http.post(s.url(
                "/api/import/csv?year=2026&event_name=Integration%20GP&event_short=ITG&session=RAC",
            ))
            .bearer_auth(TOKEN)
            .body(csv)
            .send()
            .await
            .unwrap(),
        )
        .await;
        assert!(rep["laps"].as_u64().unwrap() > 0, "{rep}");
        rep["session_id"].as_str().unwrap().to_string()
    }; // the first server stops here

    let s = Server::start(dir.path(), &[]);
    let events = json(
        http.get(s.url("/api/seasons/2026/events"))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert!(events.to_string().contains("Integration GP"), "{events}");
    let laps = json(
        http.get(s.url(&format!("/api/sessions/{sid}/laps")))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert!(!laps.as_array().unwrap().is_empty());
    let stints = json(
        http.get(s.url(&format!("/api/sessions/{sid}/stints")))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert!(!stints.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn pushed_live_events_reach_the_stream() {
    let dir = temp_dir();
    let s = Server::start(dir.path(), &[]);
    let http = reqwest::Client::new();

    let mut stream = http.get(s.url("/api/live/stream")).send().await.unwrap();
    assert_eq!(stream.status(), 200);
    let events = [
        r#"{"type":"session","event_short":"ITG","event_name":"Stream GP","year":2026,"session":"FP1"}"#,
        r#"{"type":"rider","rider_number":93,"rider_name":"Stream Rider"}"#,
        r#"{"type":"sector","t_ms":28000,"rider_number":93,"lap":1,"sector":1,"time_ms":28000}"#,
    ]
    .join("\n");
    let rep = json(
        http.post(s.url("/api/live/events"))
            .bearer_auth(TOKEN)
            .body(events)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(rep["accepted"], 3, "{rep}");
    wait_in_stream(&mut stream, "Stream Rider").await;
}

#[tokio::test]
async fn a_pit_room_streams_the_phone_updates() {
    let dir = temp_dir();
    let s = Server::start(dir.path(), &[]);
    let http = reqwest::Client::new();

    let room = json(http.post(s.url("/api/pit")).send().await.unwrap()).await;
    let (id, key) = (
        room["room"].as_str().unwrap(),
        room["key"].as_str().unwrap(),
    );
    let mut stream = http
        .get(s.url(&format!("/api/pit/{id}/stream")))
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);

    let run = LiveRun::new(1, "Pit Rider", &[]);
    let update = PitUpdate {
        rider: "Pit Rider".into(),
        circuit: "Oval".into(),
        status: run.status(),
        laps: vec![],
        layout: None,
        received_ms: 0,
        ended: false,
        session: None,
        goal_ms: Some(95_000),
    };
    let sent = http
        .post(s.url(&format!("/api/pit/{id}")))
        .header("x-pit-key", key)
        .json(&update)
        .send()
        .await
        .unwrap();
    assert_eq!(sent.status(), 204);
    let seen = wait_in_stream(&mut stream, "Pit Rider").await;
    assert!(seen.contains("event: update"), "{seen}");

    // The follow link reads the same room.
    let latest = json(
        http.get(s.url(&format!("/api/pit/{id}")))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(latest["goal_ms"], 95_000);

    let closed = http
        .delete(s.url(&format!("/api/pit/{id}")))
        .header("x-pit-key", key)
        .send()
        .await
        .unwrap();
    assert_eq!(closed.status(), 204);
    wait_in_stream(&mut stream, "event: gone").await;
}

#[tokio::test]
async fn a_share_link_gives_back_the_signed_session() {
    let dir = temp_dir();
    let s = Server::start(dir.path(), &[]);
    let http = reqwest::Client::new();

    let text =
        std::fs::read_to_string(repo().join("examples/import/trackday/kneedown-session.json"))
            .unwrap();
    let session: StoredSession = serde_json::from_str(&text).unwrap();
    let key = DeviceKey::from_seed([7; 32]);
    let shared = SharedSession::new(&session, "Zoé", "R6", Some(&key));
    let put = json(
        http.post(s.url("/api/share"))
            .json(&shared)
            .send()
            .await
            .unwrap(),
    )
    .await;
    let id = put["id"].as_str().unwrap();
    let back = http
        .get(s.url(&format!("/api/share/{id}")))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let (back, kept) = SharedSession::parse(&back).expect("signature still valid");
    assert_eq!(back.rider, "Zoé");
    assert_eq!(kept.laps.len(), session.laps.len());
}

#[tokio::test]
async fn pit_share_off_closes_the_relay() {
    let dir = temp_dir();
    let s = Server::start(dir.path(), &[("PIT_SHARE", "off")]);
    let http = reqwest::Client::new();
    let cfg = json(http.get(s.url("/api/config")).send().await.unwrap()).await;
    assert_eq!(cfg["pit_share"], false);
    let room = http.post(s.url("/api/pit")).send().await.unwrap();
    assert!(room.status().is_client_error(), "{}", room.status());
}

#[cfg(unix)]
#[tokio::test]
async fn stops_at_once_on_sigterm_even_with_open_streams() {
    let dir = temp_dir();
    let mut s = Server::start(dir.path(), &[]);
    let http = reqwest::Client::new();
    let _stream = http.get(s.url("/api/live/stream")).send().await.unwrap();

    let pid = s.child.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = s.child.try_wait().unwrap() {
            assert!(status.success(), "{status}");
            break;
        }
        assert!(Instant::now() < deadline, "still running 5 s after SIGTERM");
        std::thread::sleep(Duration::from_millis(50));
    }
}
