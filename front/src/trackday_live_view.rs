//! "My track day", live: lap timing while riding, from this phone's GPS, or
//! from a file replayed as if it were live (to try it at home). Everything
//! runs in the browser; the session is saved on this device at the end.

use crate::fmt_lap;
use leptos::{prelude::*, task::spawn_local};
use motogp_core::{
    Lap,
    goal::goal_progress,
    pit::{PitRoom, PitUpdate},
    track::Track,
    trackday::{Fix, StoredSession, parse},
    trackday_live::{LiveRun, LiveState, LiveStatus},
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

use crate::{
    MapTools,
    i18n::use_i18n,
    track_view::{MapView, Proj},
    trackday_view::{ME, new_id, read, td_error},
};

/// Points `(lon, lat)` to draw, and whether they are a closed lap
/// (the circuit) or the open trace ridden so far.
pub(crate) type MapShape = (Vec<(f64, f64)>, bool);

/// Where the fixes come from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Phone,
    Replay,
}

/// A pit share in progress: where to send, and what was sent.
struct Share {
    room: PitRoom,
    in_flight: bool,
    last_sent: f64,
    layout_sent: usize,
}

/// Link friends open to follow the rider.
pub(crate) fn pit_link(room: &str) -> String {
    format!("{}/?pit={room}", crate::server_origin())
}

/// The same room, as a simple page for someone close to the rider.
pub(crate) fn follow_link(room: &str) -> String {
    format!("{}/?follow={room}", crate::server_origin())
}

pub(crate) fn qr_svg(text: &str) -> String {
    use qrcode::render::svg;
    qrcode::QrCode::new(text.as_bytes())
        .map(|c| {
            c.render::<svg::Color>()
                .min_dimensions(180, 180)
                .dark_color(svg::Color("#0b0612"))
                .light_color(svg::Color("#ffffff"))
                .build()
        })
        .unwrap_or_default()
}

/// Browser resources of a running session, dropped on stop.
#[derive(Default)]
struct Feed {
    watch_id: Option<i32>,
    timer_id: Option<i32>,
    geo_ok: Option<Closure<dyn FnMut(JsValue)>>,
    geo_err: Option<Closure<dyn FnMut(JsValue)>>,
    tick: Option<Closure<dyn FnMut()>>,
    wake_lock: Option<JsValue>,
}

impl Feed {
    fn stop(&mut self) {
        if let Some(w) = web_sys::window() {
            if let (Some(id), Ok(geo)) = (self.watch_id.take(), w.navigator().geolocation()) {
                geo.clear_watch(id);
            }
            if let Some(id) = self.timer_id.take() {
                w.clear_interval_with_handle(id);
            }
        }
        if let Some(lock) = self.wake_lock.take() {
            call0(&lock, "release");
        }
        *self = Feed::default();
    }
}

fn get(obj: &JsValue, key: &str) -> JsValue {
    js_sys::Reflect::get(obj, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

fn num(obj: &JsValue, key: &str) -> Option<f64> {
    get(obj, key).as_f64().filter(|x| x.is_finite())
}

fn call0(obj: &JsValue, method: &str) -> Option<JsValue> {
    let f = js_sys::Reflect::get(obj, &JsValue::from_str(method)).ok()?;
    f.dyn_ref::<js_sys::Function>()?.call0(obj).ok()
}

/// Keeps the screen on while timing (Screen Wake Lock API, where available).
async fn wake_lock() -> Option<JsValue> {
    let nav = web_sys::window()?.navigator();
    let wl = js_sys::Reflect::get(&nav, &JsValue::from_str("wakeLock")).ok()?;
    if wl.is_undefined() {
        return None;
    }
    let req = js_sys::Reflect::get(&wl, &JsValue::from_str("request")).ok()?;
    let p = req
        .dyn_ref::<js_sys::Function>()?
        .call1(&wl, &JsValue::from_str("screen"))
        .ok()?;
    wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(p))
        .await
        .ok()
}

pub(crate) fn today() -> String {
    let iso: String = js_sys::Date::new_0().to_iso_string().into();
    iso.chars().take(10).collect()
}

pub(crate) fn fmt_delta(ms: i32) -> String {
    let sign = if ms < 0 { "−" } else { "+" };
    format!("{sign}{:.2}", ms.unsigned_abs() as f64 / 1000.0)
}

const GOAL_KEY: &str = "kneedown.goal.v1";

/// Today's goal, kept as `[date, ms]`: it is forgotten the next day.
pub(crate) fn load_goal() -> Option<u32> {
    let s = crate::store()?;
    let (day, ms): (String, u32) = serde_json::from_str(&s.get_item(GOAL_KEY).ok()??).ok()?;
    (day == today()).then_some(ms)
}

fn save_goal(ms: Option<u32>) {
    if let Some(s) = crate::store() {
        let _ = match ms {
            Some(ms) => s.set_item(GOAL_KEY, &serde_json::json!([today(), ms]).to_string()),
            None => s.remove_item(GOAL_KEY),
        };
    }
}

/// `1'45.000`, `1:45.0` or `1'45` -> ms.
fn parse_goal(text: &str) -> Option<u32> {
    let t = text.trim().replace(':', "'");
    let t = if t.contains('.') { t } else { format!("{t}.0") };
    motogp_core::parse_time_ms(&t).filter(|&ms| ms >= 10_000)
}

/// Bar from the first laps to today's goal (phone and pits).
#[component]
pub(crate) fn GoalBar(
    #[prop(into)] laps: Signal<Vec<Lap>>,
    #[prop(into)] goal: Signal<Option<u32>>,
) -> impl IntoView {
    let i = use_i18n();
    move || {
        let goal_ms = goal.get()?;
        let p = laps.with(|l| goal_progress(l, goal_ms));
        let pct = p.map_or(0.0, |p| p.pct * 100.0);
        let text = match p {
            None => i.t("goal.first_lap"),
            Some(p) if p.left_ms == 0 => i.t("goal.reached"),
            Some(p) => i.tf(
                "goal.left",
                &[("s", format!("{:.3}", f64::from(p.left_ms) / 1000.0))],
            ),
        };
        Some(view! {
            <div class="goal" class:reached=p.is_some_and(|p| p.left_ms == 0)>
                <div class="goal-head">
                    <span class="label">{i.t("goal.label")}" "{fmt_lap(Some(goal_ms))}</span>
                    <b>{text}</b>
                </div>
                <div class="goal-track" role="progressbar" aria-valuemin="0" aria-valuemax="100"
                    aria-valuenow=format!("{pct:.0}")>
                    <div class="goal-fill" style=format!("width:{pct:.1}%")></div>
                </div>
            </div>
        })
    }
}

/// Today's goal as a ring: full when reached (session screen and phone).
#[component]
pub(crate) fn GoalRing(
    #[prop(into)] laps: Signal<Vec<Lap>>,
    #[prop(into)] goal: Signal<Option<u32>>,
    /// The phone: the goal time inside the ring, nothing beside it.
    #[prop(optional)]
    inside: bool,
) -> impl IntoView {
    let i = use_i18n();
    const C: f64 = 2.0 * std::f64::consts::PI * 44.0;
    move || {
        let Some(goal_ms) = goal.get() else {
            return view! {
                <div class="goal-ring">
                    <div class="ring-text"><span class="label">{i.t("goal.label")}</span><b>"–"</b><small>{i.t("goal.none")}</small></div>
                </div>
            }
            .into_any();
        };
        let p = laps.with(|l| goal_progress(l, goal_ms));
        let reached = p.is_some_and(|p| p.left_ms == 0);
        let pct = p.map_or(0.0, |p| p.pct.clamp(0.0, 1.0));
        let at = laps.with(|l| {
            l.iter()
                .filter(|l| !l.is_pit && !l.is_cancelled)
                .find(|l| l.lap_time_ms.is_some_and(|t| t <= goal_ms))
                .map(|l| l.lap_number)
        });
        let text = match (p, at) {
            (None, _) => i.t("goal.first_lap"),
            (Some(_), Some(n)) if reached => i.tf("goal.reached_at", &[("n", n.to_string())]),
            (Some(_), _) if reached => i.t("goal.reached"),
            (Some(p), _) => i.tf(
                "goal.left",
                &[("s", format!("{:.3}", f64::from(p.left_ms) / 1000.0))],
            ),
        };
        let centre = if inside {
            view! { <b>{fmt_lap(Some(goal_ms))}</b><small>{text.clone()}</small> }.into_any()
        } else if reached {
            view! { <span class="good-text">{i.t("goal.reached_short")}</span> }.into_any()
        } else {
            view! { <span>{format!("{:.0} %", pct * 100.0)}</span> }.into_any()
        };
        view! {
            <div class="goal-ring" class:reached=reached class:inside=inside>
                <svg viewBox="0 0 100 100" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow=format!("{:.0}", pct * 100.0)>
                    <circle cx="50" cy="50" r="44" class="ring-bg"/>
                    <circle cx="50" cy="50" r="44" class="ring-fill" transform="rotate(-90 50 50)"
                        stroke-dasharray=format!("{:.1} {C:.1}", pct * C)/>
                </svg>
                <div class="ring-centre">{centre}</div>
                {(!inside).then(|| view! {
                    <div class="ring-text"><span class="label">{i.t("goal.label")}</span><b>{fmt_lap(Some(goal_ms))}</b><small>{text}</small></div>
                })}
            </div>
        }
        .into_any()
    }
}

/// Sends the follow link with the phone's share sheet, else copies it.
fn send_follow(link: String, i: crate::i18n::I18n) {
    let Some(w) = web_sys::window() else { return };
    let nav = w.navigator();
    let data = web_sys::ShareData::new();
    data.set_title(&i.t("follow.title"));
    data.set_url(&link);
    if js_sys::Reflect::has(&nav, &"share".into()).unwrap_or(false) {
        let _ = nav.share_with_data(&data);
    } else {
        let _ = nav.clipboard().write_text(&link);
    }
}

/// Puts this phone's pit room on a pit board.
fn join_board(
    board: String,
    room: PitRoom,
    number: Option<u32>,
    group: Option<String>,
    name: String,
    i: crate::i18n::I18n,
) {
    let name = if name.trim().is_empty() {
        i.t("td.default_name")
    } else {
        name.trim().to_string()
    };
    let body = motogp_core::pit::BoardJoin {
        room: room.room,
        key: room.key,
        name,
        number,
        group,
        rider_key: Some(crate::profile_view::load_profile().public_key).filter(|k| !k.is_empty()),
    };
    spawn_local(async move {
        if let Ok(req) =
            gloo_net::http::Request::post(&crate::api(&format!("/api/board/{board}/join")))
                .header("content-type", "application/json")
                .body(serde_json::to_string(&body).unwrap_or_default())
        {
            let _ = req.send().await;
        }
    });
}

#[component]
pub fn LiveTrackDay(
    saved: ReadSignal<Vec<StoredSession>>,
    rider: ReadSignal<String>,
    circuit: ReadSignal<String>,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
    #[prop(into)] on_save: Callback<StoredSession>,
    /// Joined from a pit board's QR code: `(board, rider number, group)`. Sharing
    /// then starts with the timing and the room is put on the board.
    #[prop(optional)]
    board: Option<(String, Option<u32>, Option<String>)>,
) -> impl IntoView {
    let i = use_i18n();
    let run = StoredValue::new(None::<LiveRun>);
    let feed = StoredValue::new_local(Feed::default());
    let (running, set_running) = signal(None::<Source>);
    let (status, set_status) = signal(None::<LiveStatus>);
    let (map, set_map) = signal(None::<MapShape>);
    let (laps, set_laps) = signal(Vec::<motogp_core::Lap>::new());
    let (error, set_error) = signal(None::<String>);
    // The session just saved, offered as a PDF on this phone.
    let (finished, set_finished) = signal(None::<StoredSession>);
    let (speed, set_speed) = signal(10.0f64);
    let replay_ref = NodeRef::<leptos::html::Input>::new();
    let share = StoredValue::new(None::<Share>);
    let (sharing, set_sharing) = signal(None::<String>); // room id
    // Some(true) last update went through, Some(false) it did not
    let (share_ok, set_share_ok) = signal(None::<bool>);
    let (share_err, set_share_err) = signal(None::<String>);
    let (goal, set_goal) = signal(load_goal());
    let (goal_bad, set_goal_bad) = signal(false);

    // Sends the latest status to the pit room, at most once a second and
    // one request at a time: on a weak network updates are simply skipped.
    let send_share = move |force_end: bool, session: Option<StoredSession>| {
        let now = js_sys::Date::now();
        let Some((room, key, layout)) = share.with_value(|sh| {
            let sh = sh.as_ref()?;
            if !force_end && (sh.in_flight || now - sh.last_sent < 1000.0) {
                return None;
            }
            let layout = run.with_value(|r| {
                r.as_ref()
                    .map(|r| r.layout().to_vec())
                    .filter(|l| l.len() > 10 && l.len() != sh.layout_sent)
            });
            Some((sh.room.room.clone(), sh.room.key.clone(), layout))
        }) else {
            return;
        };
        let Some(st) = status.get_untracked() else {
            return;
        };
        let me = laps.with_untracked(|l| l.first().map(|l| l.rider_name.clone()));
        let update = PitUpdate {
            rider: me
                .or_else(|| Some(rider.get_untracked()))
                .filter(|r| !r.trim().is_empty())
                .unwrap_or_else(|| i.t("td.default_name")),
            circuit: circuit.get_untracked(),
            status: st,
            laps: laps.get_untracked(),
            layout: layout.clone(),
            received_ms: 0,
            ended: force_end,
            session,
            goal_ms: goal.get_untracked(),
        };
        let sent_layout = layout.as_ref().map(Vec::len);
        share.update_value(|sh| {
            if let Some(sh) = sh {
                sh.in_flight = true;
                sh.last_sent = now;
            }
        });
        spawn_local(async move {
            let body = serde_json::to_string(&update).unwrap_or_default();
            let res = gloo_net::http::Request::post(&crate::api(&format!("/api/pit/{room}")))
                .header("x-pit-key", &key)
                .header("content-type", "application/json")
                .body(body);
            let ok = match res {
                Ok(r) => r.send().await.is_ok_and(|r| r.ok() || r.status() == 429),
                Err(_) => false,
            };
            set_share_ok.set(Some(ok));
            share.update_value(|sh| {
                if let Some(sh) = sh {
                    sh.in_flight = false;
                    if ok && let Some(n) = sent_layout {
                        sh.layout_sent = n;
                    }
                }
            });
        });
    };

    let board = StoredValue::new(board);
    let start_share = move || {
        set_share_err.set(None);
        spawn_local(async move {
            let res = gloo_net::http::Request::post(&crate::api("/api/pit"))
                .send()
                .await;
            match res {
                Ok(r) if r.ok() => match r.json::<PitRoom>().await {
                    Ok(room) => {
                        let room_for_board = room.clone();
                        set_sharing.set(Some(room.room.clone()));
                        share.set_value(Some(Share {
                            room,
                            in_flight: false,
                            last_sent: 0.0,
                            layout_sent: 0,
                        }));
                        send_share(false, None);
                        if let Some((b, number, group)) = board.get_value() {
                            join_board(b, room_for_board, number, group, rider.get_untracked(), i);
                        }
                    }
                    Err(e) => set_share_err.set(Some(e.to_string())),
                },
                Ok(r) if r.status() == 403 => set_share_err.set(Some(i.t("pit.disabled"))),
                _ => set_share_err.set(Some(i.t("pit.no_server"))),
            }
        });
    };

    // Ends sharing. With a saved session, the room stays readable a while so
    // the pits can keep the session; otherwise it is closed at once.
    let stop_share = move |session: Option<StoredSession>| {
        let Some(sh) = share.with_value(|s| s.as_ref().map(|s| s.room.clone())) else {
            return;
        };
        let keep = session.is_some();
        send_share(true, session);
        share.set_value(None);
        set_sharing.set(None);
        set_share_ok.set(None);
        if keep {
            return;
        }
        spawn_local(async move {
            let _ = gloo_net::http::Request::delete(&crate::api(&format!("/api/pit/{}", sh.room)))
                .header("x-pit-key", &sh.key)
                .send()
                .await;
        });
    };

    // Pushes fixes into the run and refreshes what the screen shows.
    let push = move |fixes: &[Fix]| {
        run.update_value(|r| {
            if let Some(r) = r {
                for f in fixes {
                    r.push(*f);
                }
                set_status.set(Some(r.status()));
                let layout = r.layout();
                if layout.len() > 10 {
                    set_map.set(Some((layout.to_vec(), true)));
                } else if r.fix_count() > 10 {
                    set_map.set(Some((r.trace(r.fix_count() / 600 + 1), false)));
                }
                if laps.with_untracked(Vec::len) != r.laps().len() {
                    set_laps.set(r.laps().to_vec());
                }
            }
        });
        send_share(false, None);
    };

    let begin = move |source: Source| {
        let me = rider.get_untracked();
        let me = if me.trim().is_empty() {
            i.t("td.default_name")
        } else {
            me
        };
        set_finished.set(None);
        run.set_value(Some(LiveRun::new(ME, &me, &saved.get_untracked())));
        set_status.set(run.with_value(|r| r.as_ref().map(LiveRun::status)));
        set_map.set(None);
        set_laps.set(Vec::new());
        set_error.set(None);
        set_running.set(Some(source));
        if board.with_value(Option::is_some) && sharing.get_untracked().is_none() {
            start_share();
        }
        spawn_local(async move {
            if let Some(lock) = wake_lock().await {
                feed.update_value(|f| f.wake_lock = Some(lock));
            }
        });
    };

    let start_phone = move |_| {
        let Some(geo) = web_sys::window().and_then(|w| w.navigator().geolocation().ok()) else {
            set_error.set(Some(i.t("tdl.no_gps")));
            return;
        };
        begin(Source::Phone);
        // GeolocationPosition is read field by field: its web-sys binding is
        // still behind the unstable-APIs flag.
        let ok = Closure::<dyn FnMut(JsValue)>::new(move |p: JsValue| {
            let c = get(&p, "coords");
            if let (Some(t), Some(lat), Some(lon)) = (
                num(&p, "timestamp"),
                num(&c, "latitude"),
                num(&c, "longitude"),
            ) {
                push(&[Fix {
                    t: t / 1000.0,
                    lat,
                    lon,
                    speed_kmh: num(&c, "speed").map(|s| s * 3.6),
                }]);
            }
        });
        let err = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
            // 1 = PERMISSION_DENIED
            let key = if num(&e, "code") == Some(1.0) {
                "tdl.denied"
            } else {
                "tdl.gps_error"
            };
            set_error.set(Some(i.t(key)));
        });
        let opts = web_sys::PositionOptions::new();
        opts.set_enable_high_accuracy(true);
        opts.set_maximum_age(0);
        match geo.watch_position_with_error_callback_and_options(
            ok.as_ref().unchecked_ref(),
            Some(err.as_ref().unchecked_ref()),
            &opts,
        ) {
            Ok(id) => feed.update_value(|f| {
                f.watch_id = Some(id);
                f.geo_ok = Some(ok);
                f.geo_err = Some(err);
            }),
            Err(_) => set_error.set(Some(i.t("tdl.no_gps"))),
        }
    };

    let start_replay = move |file: web_sys::File| {
        spawn_local(async move {
            let parsed = match read(file, i).await {
                Ok((_, text)) => parse(&text).map_err(|e| td_error(i, &e)),
                Err(e) => Err(e),
            };
            let fixes = match parsed {
                Ok(p) if p.fixes.len() > 50 => p.fixes,
                Ok(_) => return set_error.set(Some(i.t("tdl.replay_no_gps"))),
                Err(e) => return set_error.set(Some(e)),
            };
            begin(Source::Replay);
            let t0 = fixes[0].t;
            let wall0 = js_sys::Date::now();
            let mut next = 0usize;
            let tick = Closure::<dyn FnMut()>::new(move || {
                let t = t0 + (js_sys::Date::now() - wall0) / 1000.0 * speed.get_untracked();
                let end = fixes.partition_point(|f| f.t <= t);
                if end > next {
                    push(&fixes[next..end]);
                    next = end;
                }
            });
            if let Some(w) = web_sys::window()
                && let Ok(id) = w.set_interval_with_callback_and_timeout_and_arguments_0(
                    tick.as_ref().unchecked_ref(),
                    100,
                )
            {
                feed.update_value(|f| {
                    f.timer_id = Some(id);
                    f.tick = Some(tick);
                });
            }
        });
    };

    let stop = move |save: bool| {
        feed.update_value(Feed::stop);
        set_running.set(None);
        let r = run.with_value(|r| r.as_ref().map(LiveRun::finish));
        run.set_value(None);
        if !save {
            stop_share(None);
            return;
        }
        match r {
            Some(Ok(mut td)) if !td.laps.is_empty() => {
                td.date = Some(today());
                let c = circuit.get_untracked();
                let c = if c.trim().is_empty() {
                    i.t("tdl.session_name")
                } else {
                    c.trim().to_string()
                };
                let me = laps
                    .get_untracked()
                    .first()
                    .map(|l| l.rider_name.clone())
                    .unwrap_or_else(|| i.t("td.default_name"));
                let session = StoredSession::from_track_day(td, new_id(), c, me);
                stop_share(Some(session.clone()));
                set_finished.set(Some(session.clone()));
                on_save.run(session);
                set_status.set(None);
                set_map.set(None);
            }
            Some(Err(e)) => {
                stop_share(None);
                set_error.set(Some(td_error(i, &e)));
            }
            _ => {
                stop_share(None);
                set_error.set(Some(i.t("td.err.no_lap")));
            }
        }
    };
    on_cleanup(move || {
        stop_share(None);
        feed.update_value(Feed::stop);
    });

    let best_sectors = move || status.get().map(|s| s.best_sectors_ms).unwrap_or_default();

    let (share_at_start, set_share_at_start) = signal(false);
    Effect::new(move |_| {
        // the "share with the pits" switch of the start screen
        if running.get().is_some()
            && share_at_start.get_untracked()
            && sharing.get_untracked().is_none()
        {
            start_share();
        }
    });
    let lap_line = move || {
        let c = circuit.get();
        let c = if c.trim().is_empty() {
            i.t("tdl.session_name")
        } else {
            c
        };
        let lap = status.get().map(|s| {
            if s.lap == 0 {
                i.t("tdl.out_lap")
            } else {
                i.tf("tdl.lap_n", &[("n", s.lap.to_string())])
                    .to_lowercase()
            }
        });
        format!("{c}{}", lap.map(|l| format!(" · {l}")).unwrap_or_default())
    };
    let timing = move || {
        status
            .get()
            .is_some_and(|s| matches!(s.state, LiveState::Timing))
    };

    view! {
        <section class="card live-td">
            {move || running.get().is_none().then(|| view! {
                <div class="phone-screen setup">
                    <h2>{move || i.t("tdl.card_title")}</h2>
                    <p class="hint">{move || i.t("tdl.intro_short")}</p>
                    <label class="field">{move || i.t("goal.label")}
                        <input type="text" inputmode="decimal" placeholder=move || i.t("goal.placeholder")
                            prop:value=move || goal.get_untracked().map(|ms| fmt_lap(Some(ms))).unwrap_or_default()
                            on:change=move |e| {
                                let v = event_target_value(&e);
                                let ms = parse_goal(&v);
                                set_goal_bad.set(ms.is_none() && !v.trim().is_empty());
                                set_goal.set(ms);
                                save_goal(ms);
                            }/>
                    </label>
                    <p class="hint small" class:warn=goal_bad>{move || if goal_bad.get() { i.t("goal.bad") } else { i.t("goal.hint") }}</p>
                    {board.with_value(Option::is_none).then(|| view! {
                        <div class="toggle-box">
                            <label class="toggle">
                                <input type="checkbox" role="switch" prop:checked=share_at_start on:change=move |e| set_share_at_start.set(event_target_checked(&e))/>
                                <span class="knob"></span>{move || i.t("pit.share")}
                            </label>
                            <p class="hint small">{move || i.t("pit.share_short")}</p>
                        </div>
                    })}
                    <button class="primary wide" on:click=start_phone>{move || i.t("tdl.start")}</button>
                    <p class="hint small">{move || i.t("tdl.accuracy_short")}</p>
                    <details class="more">
                        <summary>{move || i.t("tdl.start_replay")}</summary>
                        <div class="live-actions">
                            <button class="ghost" on:click=move |_| { if let Some(input) = replay_ref.get() { input.click(); } }>{move || i.t("tdl.start_replay")}</button>
                            <select class="chip" aria-label=move || i.t("tdl.speed") on:change=move |e| set_speed.set(event_target_value(&e).parse().unwrap_or(10.0))>
                                <option value="1">"×1"</option>
                                <option value="10" selected>"×10"</option>
                                <option value="30">"×30"</option>
                            </select>
                        </div>
                        <input type="file" class="hidden" node_ref=replay_ref
                            on:change=move |_| {
                                if let Some(f) = replay_ref.get().and_then(|input| input.files()).and_then(|l| l.get(0)) { start_replay(f); }
                                if let Some(input) = replay_ref.get() { input.set_value(""); }
                            }/>
                    </details>
                </div>
            })}
            {move || error.get().map(|e| view! { <pre class="error">{e}</pre> })}
            {move || finished.get().filter(|_| running.get().is_none()).map(|f| {
                let laps = f.laps.len();
                let best = fmt_lap(f.laps.iter().filter(|l| !l.is_pit && !l.is_cancelled).filter_map(|l| l.lap_time_ms).min());
                let joined = board.with_value(Option::is_some);
                view! {
                    <div class="session-done">
                        <p><strong>{move || i.t("pdf.done")}</strong>" "{move || i.tf("pdf.done_detail", &[("n", laps.to_string()), ("best", best.clone())])}</p>
                        {joined.then(|| view! { <p class="hint small">{move || i.t("pdf.done_board")}</p> })}
                        <div class="live-actions">
                            <button class="primary" on:click={let f = f.clone(); move |_| crate::pdf::save_session_report(i, &f)}>{move || i.t("pdf.save")}</button>
                            <button class="ghost" on:click=move |_| set_finished.set(None)>{move || i.t("pdf.dismiss")}</button>
                        </div>
                    </div>
                }
            })}
            {move || running.get().map(|src| view! {
                <div class="phone-screen running">
                <div class="run-top">
                    <span class="label">{lap_line}</span>
                    <span class="chip">{move || if sharing.get().is_some() { i.t("tdl.chip_pit") } else { i.t("tdl.on") }}{(src == Source::Replay).then_some(move || format!(" · {}", i.t("tdl.replaying")))}</span>
                </div>
                {move || (!timing()).then(|| view! {
                    <div class="searching">
                        <div class="radar" aria-hidden="true"><i></i><i></i><b></b></div>
                        <h2>{move || status.get().map(|s| if matches!(s.state, LiveState::WaitingForGps) { i.t("tdl.waiting") } else { i.t("tdl.finding_title") })}</h2>
                        <p class="hint">{move || i.t("tdl.finding")}</p>
                        <span class="chip">{move || i.tf("tdl.laps_done", &[("n", laps.get().len().to_string())])}</span>
                    </div>
                })}
                <div class:hidden=move || !timing()>
                    <div class="live-time">{move || { let t = fmt_lap(status.get().and_then(|s| s.lap_ms)); if t.len() > 2 && t.contains('.') { t[..t.len() - 2].to_string() } else { t } }}</div>
                    <div class="live-pills">
                        {move || status.get().and_then(|s| s.delta_ms).map(|d| view! {
                            <span class="pill" class:good={d < 0} class:bad={d >= 0}>{fmt_delta(d)}</span>
                        })}
                        <span class="chip">{move || i.t("tdl.last_short")}" "{move || fmt_lap(status.get().and_then(|s| s.last_ms))}</span>
                    </div>
                    <div class="live-sectors">
                        {(0..4).map(|k| view! {
                            <div class="live-sector"
                                class:now=move || status.get().is_some_and(|s| s.lap > 0 && s.sector == k)
                                class:sector-best=move || { let s = status.get(); let v = s.as_ref().and_then(|s| s.sectors_ms[k]); v.is_some() && v == best_sectors()[k] }>
                                <i class=format!("sdot s{}", k + 1)></i>
                                <b>{move || status.get().and_then(|s| s.sectors_ms[k]).map(|x| format!("{:.2}", x as f64 / 1000.0)).unwrap_or("…".into())}</b>
                                {move || {
                                    let v = status.get().and_then(|s| s.sectors_ms[k])?;
                                    let b = best_sectors()[k]?;
                                    let d = v as i64 - b as i64;
                                    Some(view! { <small class:good-text={d < 0} class:bad-text={d > 0}>{format!("{}{:.2}", if d < 0 { "−" } else { "+" }, d.unsigned_abs() as f64 / 1000.0)}</small> })
                                }}
                            </div>
                        }).collect_view()}
                    </div>
                    <GoalRing laps=laps goal=goal inside=true/>
                </div>
                <details class="more">
                    <summary>{move || i.t("tdl.map_share")}</summary>
                <div class="card-head">
                    <span class="label">{move || i.tf("tdl.laps_done", &[("n", laps.get().len().to_string())])}</span>
                    <div class="map-tools"><MapTools map_view=map_view set_map_view=set_map_view/></div>
                </div>
                <LiveMap map=map status=status map_view=map_view/>
                <div class="pit-share">
                    {move || match sharing.get() {
                        None => view! {
                            <div>
                                <button class="ghost" on:click=move |_| start_share()>{move || i.t("pit.share")}</button>
                                <p class="hint small">{move || i.t("pit.share_hint")}</p>
                                {move || share_err.get().map(|e| view! { <pre class="error">{e}</pre> })}
                            </div>
                        }.into_any(),
                        Some(room) => {
                            let link = pit_link(&room);
                            let qr = qr_svg(&link);
                            let copy = link.clone();
                            let follow = follow_link(&room);
                            view! {
                                <div class="pit-on">
                                    <div class="pit-qr" inner_html=qr></div>
                                    <div class="pit-text">
                                        <div class="label">{move || i.t("pit.on")}</div>
                                        <a class="pit-link" href=link.clone() target="_blank" rel="noopener">{link.clone()}</a>
                                        <div class="live-actions">
                                            <button class="ghost" on:click=move |_| {
                                                if let Some(w) = web_sys::window() {
                                                    let _ = w.navigator().clipboard().write_text(&copy);
                                                }
                                            }>{move || i.t("pit.copy")}</button>
                                            <button class="ghost" on:click=move |_| send_follow(follow.clone(), i)>{move || i.t("follow.send")}</button>
                                            <button class="ghost danger" on:click=move |_| stop_share(None)>{move || i.t("pit.stop")}</button>
                                        </div>
                                        <p class="hint small" class:warn=move || share_ok.get() == Some(false)>{move || match share_ok.get() {
                                            Some(false) => i.t("pit.offline"),
                                            _ => i.t("pit.private"),
                                        }}</p>
                                    </div>
                                </div>
                            }.into_any()
                        }
                    }}
                </div>
                </details>
                <div class="run-actions">
                    <button class="ghost" on:click=move |_| stop(false)>{move || i.t("tdl.cancel")}</button>
                    <button class="primary" class:hidden=move || !timing() on:click=move |_| stop(true)>{move || i.t("tdl.stop_save")}</button>
                </div>
                </div>
            })}
        </section>
    }
}

/// The circuit (or the trace so far) with the rider's position.
#[component]
pub(crate) fn LiveMap(
    map: ReadSignal<Option<MapShape>>,
    status: ReadSignal<Option<LiveStatus>>,
    map_view: ReadSignal<MapView>,
) -> impl IntoView {
    let track = Memo::new(move |_| {
        map.get()
            .map(|(pts, closed)| (Track::from_lon_lat("live", "live", &pts), closed))
    });
    move || {
        let (t, closed) = track.get()?;
        let proj = Proj::new(&t, map_view.get());
        let (vb, scale) = proj.frame(&t);
        let d = proj.d(&t.points);
        let w = format!("{:.1}", 6.0 * scale);
        let plinth = closed.then(|| proj.plinth(&t, scale));
        // one circle whose cx/cy change, so CSS can glide it between fixes
        let pos = move || {
            let (lon, lat) = status.get()?.position?;
            Some(proj.pt(t.to_xy(lon, lat)))
        };
        let pos2 = pos.clone();
        let pos3 = pos.clone();
        let dot = view! {
            <circle class="live-me" class:hidden=move || pos().is_none()
                cx=move || pos2().map(|(x, _)| format!("{x:.1}")).unwrap_or_default()
                cy=move || pos3().map(|(_, y)| format!("{:.1}", -y)).unwrap_or_default()
                r=format!("{:.1}", 12.0 * scale)/>
        };
        Some(view! {
            <svg class="map live-map" class:iso=proj.is_iso() viewBox=vb role="img">
                {plinth}
                <path d=d.clone() class="track-base" stroke-width=format!("{:.1}", 22.0 * scale)/>
                <path d=d class="live-line" class:open=!closed class:draw-in=closed pathLength="1" stroke-width=w/>
                {dot}
            </svg>
        })
    }
}
