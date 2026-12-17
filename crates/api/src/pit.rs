//! Pit sharing: short-lived rooms that relay a rider's live track-day timing
//! to friends in the pits. Rooms live in memory only: nothing is written to
//! the database or the logs, and a room is gone when the rider stops, after
//! 30 minutes without updates, or after 12 hours. A room ended with a saved
//! session stays readable for 30 minutes more, so the pits can keep it.
//!
//! - `POST /api/pit` opens a room and returns its id and write key.
//! - `POST /api/pit/{room}` (header `x-pit-key`) sends an update.
//! - `DELETE /api/pit/{room}` (same header) closes it.
//! - `GET /api/pit/{room}` returns the latest update, `/stream` follows it (SSE).
//!
//! Pit boards gather several riders on one screen: the screen opens a board
//! and shows its QR code; each rider's phone opens its own room and joins.
//!
//! - `POST /api/board` (body `{"name": ...}`) opens a board: `{board, key}`.
//! - `GET /api/board/{board}` lists its riders and their rooms.
//! - `POST /api/board/{board}/join` (body `BoardJoin`, with the room's key) adds a rider.
//! - `DELETE /api/board/{board}/riders/{room}` (header `x-board-key`) removes one.
//! - `GET /api/board/{board}/day` returns the day's leaderboard: every rider's
//!   best lap over all their sessions on the board, kept after their rooms
//!   end, for as long as the board lives.
//!
//! Short links for a session sent to a friend (`motogp_core::share`):
//!
//! - `POST /api/share` (body `SharedSession`) keeps it 7 days: `{id}`.
//! - `GET /api/share/{id}` returns it.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::sse::{Event, KeepAlive, Sse},
};
use motogp_core::pit::{
    Board, BoardJoin, BoardOpened, BoardRider, DayBoard, DayRider, PIT_ENDED_KEEP_S, PIT_IDLE_S,
    PIT_MAX_AGE_S, PitRoom, PitUpdate, leaderboard, timed_laps,
};
use tokio::sync::watch;

use crate::{ApiError, AppState, live::now_ms};

/// Rooms open at once, on the whole server.
const MAX_ROOMS: usize = 500;
/// One update: status, laps and the layout fit well under this.
pub const MAX_UPDATE_BYTES: usize = 256 * 1024;
/// Updates closer than this are dropped (the phone sends about 1/s).
const MIN_INTERVAL: Duration = Duration::from_millis(200);

struct Room {
    key: String,
    created: Instant,
    touched: Instant,
    latest: Option<PitUpdate>,
    layout: Option<Vec<(f64, f64)>>,
    /// Set by the rider's last update: no more updates, kept a while to read.
    ended: Option<Instant>,
    tx: watch::Sender<u64>,
}

impl Room {
    fn expired(&self, now: Instant) -> bool {
        self.ended
            .is_some_and(|t| now.duration_since(t) > Duration::from_secs(PIT_ENDED_KEEP_S))
            || now.duration_since(self.touched) > Duration::from_secs(PIT_IDLE_S)
            || now.duration_since(self.created) > Duration::from_secs(PIT_MAX_AGE_S)
    }
}

/// Boards open at once, and riders on one board.
const MAX_BOARDS: usize = 200;
const MAX_BOARD_RIDERS: usize = 40;
/// Riders over the day, and sessions of one rider, on one board.
const MAX_DAY_RIDERS: usize = 200;
const MAX_DAY_SESSIONS: usize = 30;

/// Level groups on one board, and their length.
const MAX_GROUPS: usize = 6;
const MAX_GROUP_LEN: usize = 24;

struct BoardEntry {
    key: String,
    created: Instant,
    name: String,
    riders: Vec<BoardRider>,
    groups: Vec<String>,
    /// Every rider of the day, with the rooms of their sessions in order.
    day: Vec<DayEntry>,
}

struct DayEntry {
    /// Device key, or name and number.
    ident: String,
    rider: DayRider,
    rooms: Vec<String>,
}

/// Shared sessions kept at once, their size and how long they live.
/// shortcut: kept in memory, lost on restart; move to the store if links must last.
const MAX_SHARES: usize = 500;
pub const MAX_SHARE_BYTES: usize = 256 * 1024;
const SHARE_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

pub struct Pit {
    enabled: bool,
    rooms: Mutex<HashMap<String, Room>>,
    boards: Mutex<HashMap<String, BoardEntry>>,
    shares: Mutex<HashMap<String, (Instant, Bytes)>>,
}

impl Pit {
    pub fn new(enabled: bool) -> Self {
        Pit {
            enabled,
            rooms: Mutex::new(HashMap::new()),
            boards: Mutex::new(HashMap::new()),
            shares: Mutex::new(HashMap::new()),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn sweep(rooms: &mut HashMap<String, Room>) {
        let now = Instant::now();
        rooms.retain(|_, r| !r.expired(now));
    }
}

impl Default for Pit {
    fn default() -> Self {
        Pit::new(true)
    }
}

/// 128 random bits, base32 (no padding, lowercase): unguessable, URL-safe.
fn random_id() -> Result<String, ApiError> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "no randomness".to_string(),
        )
    })?;
    const A: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0);
    for x in b {
        acc = (acc << 8) | x as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(A[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(A[((acc << (5 - bits)) & 31) as usize] as char);
    }
    Ok(out)
}

fn disabled() -> ApiError {
    (
        StatusCode::FORBIDDEN,
        "pit sharing is disabled on this server".into(),
    )
}

fn gone() -> ApiError {
    (StatusCode::NOT_FOUND, "room not found or expired".into())
}

/// Constant-time comparison of two keys.
fn same_key(given: &str, key: &str) -> bool {
    given.len() == key.len()
        && given
            .bytes()
            .zip(key.bytes())
            .fold(0u8, |a, (x, y)| a | (x ^ y))
            == 0
}

fn key_ok(room: &Room, headers: &HeaderMap) -> bool {
    let given = headers
        .get("x-pit-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    same_key(given, &room.key)
}

pub async fn open(State(s): State<AppState>) -> Result<Json<PitRoom>, ApiError> {
    if !s.pit.enabled {
        return Err(disabled());
    }
    let mut rooms = s.pit.rooms.lock().unwrap();
    Pit::sweep(&mut rooms);
    if rooms.len() >= MAX_ROOMS {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "too many shared sessions right now, try again later".into(),
        ));
    }
    let (room, key) = (random_id()?, random_id()?);
    let now = Instant::now();
    rooms.insert(
        room.clone(),
        Room {
            key: key.clone(),
            created: now,
            touched: now,
            latest: None,
            layout: None,
            ended: None,
            tx: watch::channel(0).0,
        },
    );
    Ok(Json(PitRoom {
        room,
        key,
        idle_s: PIT_IDLE_S,
        max_age_s: PIT_MAX_AGE_S,
    }))
}

pub async fn update(
    State(s): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    if body.len() > MAX_UPDATE_BYTES {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "update too large".into()));
    }
    let mut u: PitUpdate = serde_json::from_slice(&body)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("bad update: {e}")))?;
    let mut rooms = s.pit.rooms.lock().unwrap();
    Pit::sweep(&mut rooms);
    let room = rooms.get_mut(&id).ok_or_else(gone)?;
    if !key_ok(room, &headers) {
        return Err((StatusCode::UNAUTHORIZED, "wrong key".into()));
    }
    let now = Instant::now();
    if room.ended.is_some() {
        return Err(gone());
    }
    if room.latest.is_some() && now.duration_since(room.touched) < MIN_INTERVAL && !u.ended {
        return Ok(StatusCode::TOO_MANY_REQUESTS);
    }
    room.touched = now;
    if let Some(l) = u.layout.take() {
        room.layout = Some(l);
    }
    u.received_ms = now_ms();
    if u.ended {
        room.ended = Some(now);
    }
    room.latest = Some(u);
    room.tx.send_modify(|v| *v += 1);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn close(
    State(s): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let mut rooms = s.pit.rooms.lock().unwrap();
    let room = rooms.get(&id).ok_or_else(gone)?;
    if !key_ok(room, &headers) {
        return Err((StatusCode::UNAUTHORIZED, "wrong key".into()));
    }
    // viewers are told by the stream, which sees the room gone
    if let Some(r) = rooms.remove(&id) {
        r.tx.send_modify(|v| *v += 1);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Latest update with the layout put back.
fn latest(s: &AppState, id: &str) -> Option<Option<PitUpdate>> {
    let mut rooms = s.pit.rooms.lock().unwrap();
    Pit::sweep(&mut rooms);
    let room = rooms.get(id)?;
    Some(room.latest.clone().map(|mut u| {
        u.layout = room.layout.clone();
        u
    }))
}

pub async fn get_latest(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Option<PitUpdate>>, ApiError> {
    latest(&s, &id).map(Json).ok_or_else(gone)
}

pub async fn stream(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>>, ApiError>
{
    let mut rx = {
        let rooms = s.pit.rooms.lock().unwrap();
        rooms.get(&id).ok_or_else(gone)?.tx.subscribe()
    };
    let stream = async_stream::stream! {
        let mut layout_sent = false;
        loop {
            match latest(&s, &id) {
                None => {
                    yield Ok(Event::default().event("gone").data("{}"));
                    break;
                }
                Some(Some(mut u)) => {
                    // the layout once per viewer, not with every update
                    if layout_sent { u.layout = None } else if u.layout.is_some() { layout_sent = true }
                    let ended = u.ended;
                    yield Ok(Event::default().event("update").data(serde_json::to_string(&u).unwrap_or_default()));
                    if ended {
                        break;
                    }
                }
                Some(None) => {}
            }
            // wake on the next update, or every 15 s to notice expiry
            if tokio::time::timeout(Duration::from_secs(15), rx.changed()).await.is_ok_and(|r| r.is_err()) {
                // sender dropped: room closed
                yield Ok(Event::default().event("gone").data("{}"));
                break;
            }
        }
    };
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

fn board_gone() -> ApiError {
    (StatusCode::NOT_FOUND, "board not found or expired".into())
}

fn sweep_boards(boards: &mut HashMap<String, BoardEntry>) {
    let now = Instant::now();
    boards.retain(|_, b| now.duration_since(b.created) <= Duration::from_secs(PIT_MAX_AGE_S));
}

fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(serde::Deserialize, Default)]
struct NewBoard {
    #[serde(default)]
    name: String,
    #[serde(default)]
    groups: Vec<String>,
}

fn clean_groups(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for g in v.iter().map(|g| clean(g, MAX_GROUP_LEN)) {
        if !g.is_empty()
            && !out.iter().any(|x| x.eq_ignore_ascii_case(&g))
            && out.len() < MAX_GROUPS
        {
            out.push(g);
        }
    }
    out
}

pub async fn open_board(
    State(s): State<AppState>,
    body: Bytes,
) -> Result<Json<BoardOpened>, ApiError> {
    if !s.pit.enabled {
        return Err(disabled());
    }
    let nb: NewBoard = if body.is_empty() {
        NewBoard::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| (StatusCode::BAD_REQUEST, format!("bad board: {e}")))?
    };
    let mut boards = s.pit.boards.lock().unwrap();
    sweep_boards(&mut boards);
    if boards.len() >= MAX_BOARDS {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "too many pit boards right now, try again later".into(),
        ));
    }
    let (board, key) = (random_id()?, random_id()?);
    boards.insert(
        board.clone(),
        BoardEntry {
            key: key.clone(),
            created: Instant::now(),
            name: clean(&nb.name, 80),
            riders: vec![],
            groups: clean_groups(&nb.groups),
            day: vec![],
        },
    );
    Ok(Json(BoardOpened { board, key }))
}

pub async fn get_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Board>, ApiError> {
    // riders whose room has expired drop off the board
    let live: Vec<String> = {
        let mut rooms = s.pit.rooms.lock().unwrap();
        Pit::sweep(&mut rooms);
        rooms.keys().cloned().collect()
    };
    let mut boards = s.pit.boards.lock().unwrap();
    sweep_boards(&mut boards);
    let b = boards.get_mut(&id).ok_or_else(board_gone)?;
    b.riders.retain(|r| live.contains(&r.room));
    Ok(Json(Board {
        board: id,
        name: b.name.clone(),
        riders: b.riders.clone(),
        groups: b.groups.clone(),
    }))
}

pub async fn join_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    if body.len() > 4096 {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "join too large".into()));
    }
    let j: BoardJoin = serde_json::from_slice(&body)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("bad join: {e}")))?;
    // only the phone that owns the room can put it on a board
    {
        let rooms = s.pit.rooms.lock().unwrap();
        let room = rooms.get(&j.room).ok_or_else(gone)?;
        if !same_key(&j.key, &room.key) {
            return Err((StatusCode::UNAUTHORIZED, "wrong key".into()));
        }
    }
    let mut boards = s.pit.boards.lock().unwrap();
    sweep_boards(&mut boards);
    let b = boards.get_mut(&id).ok_or_else(board_gone)?;
    // a group the board does not offer is dropped
    let group = j.group.map(|g| clean(&g, MAX_GROUP_LEN)).and_then(|g| {
        b.groups
            .iter()
            .find(|x| x.eq_ignore_ascii_case(&g))
            .cloned()
    });
    let rider = BoardRider {
        room: j.room,
        name: clean(&j.name, 40),
        number: j.number.filter(|n| *n < 1000),
        group,
    };
    let key: String = j
        .rider_key
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(64)
        .collect();
    let ident = if key.len() == 64 {
        key.to_lowercase()
    } else {
        format!(
            "{}#{}",
            rider.name.to_lowercase(),
            rider.number.map(|n| n.to_string()).unwrap_or_default()
        )
    };
    let day = match b.day.iter_mut().position(|d| d.ident == ident) {
        Some(k) => &mut b.day[k],
        None if b.day.len() >= MAX_DAY_RIDERS => {
            return Err((
                StatusCode::CONFLICT,
                "this board is full for the day".into(),
            ));
        }
        None => {
            b.day.push(DayEntry {
                ident,
                rider: DayRider::default(),
                rooms: vec![],
            });
            b.day.last_mut().expect("just pushed")
        }
    };
    day.rider.name = rider.name.clone();
    day.rider.number = rider.number;
    day.rider.group = rider.group.clone();
    if !day.rooms.contains(&rider.room) && day.rooms.len() < MAX_DAY_SESSIONS {
        day.rooms.push(rider.room.clone());
        day.rider.sessions.push(vec![]);
    }
    if let Some(r) = b.riders.iter_mut().find(|r| r.room == rider.room) {
        *r = rider;
    } else if b.riders.len() >= MAX_BOARD_RIDERS {
        return Err((StatusCode::CONFLICT, "this board is full".into()));
    } else {
        b.riders.push(rider);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_rider(
    State(s): State<AppState>,
    Path((id, room)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let mut boards = s.pit.boards.lock().unwrap();
    let b = boards.get_mut(&id).ok_or_else(board_gone)?;
    let given = headers
        .get("x-board-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !same_key(given, &b.key) {
        return Err((StatusCode::UNAUTHORIZED, "wrong key".into()));
    }
    b.riders.retain(|r| r.room != room);
    // a removed session leaves the day's leaderboard too
    for d in &mut b.day {
        if let Some(k) = d.rooms.iter().position(|r| *r == room) {
            d.rooms.remove(k);
            d.rider.sessions.remove(k);
        }
    }
    b.day.retain(|d| !d.rooms.is_empty());
    Ok(StatusCode::NO_CONTENT)
}

/// The day's leaderboard. Laps are copied from the riders' rooms while
/// they live, so a session still counts once its room has ended.
pub async fn day_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<DayBoard>, ApiError> {
    let laps: HashMap<String, Vec<u32>> = {
        let mut rooms = s.pit.rooms.lock().unwrap();
        Pit::sweep(&mut rooms);
        let boards = s.pit.boards.lock().unwrap();
        let b = boards.get(&id).ok_or_else(board_gone)?;
        b.day
            .iter()
            .flat_map(|d| d.rooms.iter())
            .filter_map(|r| {
                let u = rooms.get(r)?.latest.as_ref()?;
                Some((r.clone(), timed_laps(&u.laps)))
            })
            .collect()
    };
    let mut boards = s.pit.boards.lock().unwrap();
    sweep_boards(&mut boards);
    let b = boards.get_mut(&id).ok_or_else(board_gone)?;
    for d in &mut b.day {
        for (k, room) in d.rooms.iter().enumerate() {
            if let Some(l) = laps.get(room) {
                d.rider.sessions[k] = l.clone();
            }
        }
    }
    let riders: Vec<DayRider> = b.day.iter().map(|d| d.rider.clone()).collect();
    Ok(Json(DayBoard {
        name: b.name.clone(),
        groups: b.groups.clone(),
        rows: leaderboard(&riders),
    }))
}

/// Closes a board at once (its screen's key); riders keep sharing in their
/// own rooms, which end as usual.
pub async fn close_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let mut boards = s.pit.boards.lock().unwrap();
    let b = boards.get(&id).ok_or_else(board_gone)?;
    let given = headers
        .get("x-board-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !same_key(given, &b.key) {
        return Err((StatusCode::UNAUTHORIZED, "wrong key".into()));
    }
    boards.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_long_and_url_safe() {
        let a = random_id().unwrap();
        let b = random_id().unwrap();
        assert_eq!(a.len(), 26);
        assert_ne!(a, b);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        );
    }
}

#[derive(serde::Serialize)]
pub struct ShareId {
    id: String,
}

pub async fn share_put(State(s): State<AppState>, body: Bytes) -> Result<Json<ShareId>, ApiError> {
    if !s.pit.enabled {
        return Err(disabled());
    }
    if body.len() > MAX_SHARE_BYTES {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "session too large".into()));
    }
    let text = std::str::from_utf8(&body)
        .map_err(|_| (StatusCode::BAD_REQUEST, "not UTF-8".to_string()))?;
    motogp_core::share::SharedSession::parse(text).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("not a shared session: {e:?}"),
        )
    })?;
    let mut shares = s.pit.shares.lock().unwrap();
    let now = Instant::now();
    shares.retain(|_, (t, _)| now.duration_since(*t) < SHARE_KEEP);
    if shares.len() >= MAX_SHARES {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "too many shared sessions right now, try again later".into(),
        ));
    }
    let id = random_id()?;
    shares.insert(id.clone(), (now, body));
    Ok(Json(ShareId { id }))
}

pub async fn share_get(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<([(axum::http::HeaderName, &'static str); 1], Bytes), ApiError> {
    let shares = s.pit.shares.lock().unwrap();
    match shares.get(&id) {
        Some((t, b)) if t.elapsed() < SHARE_KEEP => Ok((
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            b.clone(),
        )),
        _ => Err((StatusCode::NOT_FOUND, "link not found or expired".into())),
    }
}
