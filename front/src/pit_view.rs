//! The pits' view of riders sharing their live track-day timing: opened from
//! the link or QR code on a rider's phone (`/?pit=<room>`). Several riders
//! can be followed on one screen (`/?pit=<room>,<room>`), and a session the
//! rider saved can be kept on this device at the end.

use crate::fmt_lap;
use leptos::prelude::*;
use motogp_core::{pit::PitUpdate, trackday_live::LiveState};
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::spawn_local;

use motogp_core::pit::{Board, BoardOpened, DayBoard, LeaderRow, by_progress, group_rows};

use crate::{
    MapTools,
    i18n::use_i18n,
    track_view::MapView,
    trackday_live_view::{GoalBar, LiveMap, LiveTrackDay, MapShape, fmt_delta, qr_svg},
    trackday_view::{keep_session, load_all},
};

/// Riders followed on one screen, at most.
const MAX_RIDERS: usize = 8;

fn valid_room(r: &str) -> bool {
    r.len() >= 16 && r.len() <= 64 && r.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Room ids from `a,b`, from a pasted link (`…/?pit=a,b`) or a bare id.
pub fn parse_rooms(text: &str) -> Vec<String> {
    let text = text.trim();
    let list = text
        .split_once("pit=")
        .map(|(_, r)| r.split(['&', '#']).next().unwrap_or(""))
        .unwrap_or(text);
    let mut out: Vec<String> = Vec::new();
    for r in list.split([',', ' ']).map(str::trim) {
        if valid_room(r) && !out.iter().any(|x| x == r) && out.len() < MAX_RIDERS {
            out.push(r.to_string());
        }
    }
    out
}

fn set_url(rooms: &[String]) {
    if let Some(h) = web_sys::window().and_then(|w| w.history().ok()) {
        let url = if rooms.is_empty() {
            "/".to_string()
        } else {
            format!("/?pit={}", rooms.join(","))
        };
        let _ = h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url));
    }
}

/// Followed riders side by side; with many, only their timing (no map).
#[component]
fn PitGrid(
    rooms: Signal<Vec<String>>,
    #[prop(optional)] on_remove: Option<Callback<String>>,
    removable: Signal<bool>,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
) -> impl IntoView {
    let i = use_i18n();
    view! {
        <div class="pit-wall" class:multi=move || rooms.with(|r| r.len() > 1)
            class:many=move || rooms.with(|r| r.len() > 4)>
            <For each=move || rooms.get() key=|r| r.clone() let:room>
                <div class="pit-slot">
                    {let r = room.clone(); move || (removable.get() && on_remove.is_some()).then(|| {
                        let r = r.clone();
                        view! { <button class="icon-btn pit-remove" title=move || i.t("pit.remove") aria-label=move || i.t("pit.remove")
                            on:click=move |_| if let Some(cb) = on_remove { cb.run(r.clone()) }>"×"</button> }
                    })}
                    <PitView room=room map_view=map_view set_map_view=set_map_view/>
                </div>
            </For>
        </div>
    }
}

#[derive(serde::Deserialize)]
struct ServerConfig {
    #[serde(default)]
    public_url: Option<String>,
}

fn origin() -> String {
    crate::server_origin()
}

/// A screen opened on the laptop itself, which phones cannot reach.
fn is_local(origin: &str) -> bool {
    let host = origin.split("://").nth(1).unwrap_or(origin);
    let host = host.rsplit_once(':').map_or(host, |(h, p)| {
        if p.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    host == "localhost"
        || host == "[::1]"
        || host.starts_with("127.")
        || host.ends_with(".localhost")
}

fn board_key_store(board: &str) -> String {
    format!("kneedown.board.{board}")
}

fn storage() -> Option<web_sys::Storage> {
    crate::store()
}

/// Runs `f` now and every `ms` while the component lives.
pub(crate) fn every(ms: i32, f: impl Fn() + 'static) {
    f();
    let cb = Closure::<dyn FnMut()>::new(f);
    if let Some(w) = web_sys::window()
        && let Ok(id) = w
            .set_interval_with_callback_and_timeout_and_arguments_0(cb.as_ref().unchecked_ref(), ms)
    {
        on_cleanup(move || {
            if let Some(w) = web_sys::window() {
                w.clear_interval_with_handle(id);
            }
        });
    }
    cb.forget();
}

/// The pits' screen: open a pit board, then riders join it from its QR code.
#[component]
pub fn BoardStart() -> impl IntoView {
    let i = use_i18n();
    let (name, set_name) = signal(String::new());
    let (groups, set_groups) = signal(i.t("board.groups_default"));
    let (err, set_err) = signal(None::<String>);
    let create = move || {
        set_err.set(None);
        let groups: Vec<String> = groups
            .get_untracked()
            .split([',', ';'])
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty())
            .collect();
        let body =
            serde_json::json!({ "name": name.get_untracked(), "groups": groups }).to_string();
        spawn_local(async move {
            let res = match gloo_net::http::Request::post(&crate::api("/api/board"))
                .header("content-type", "application/json")
                .body(body)
            {
                Ok(r) => r.send().await,
                Err(e) => Err(e),
            };
            match res {
                Ok(r) if r.ok() => match r.json::<BoardOpened>().await {
                    Ok(b) => {
                        if let Some(s) = storage() {
                            let _ = s.set_item(&board_key_store(&b.board), &b.key);
                        }
                        if let Some(w) = web_sys::window() {
                            let _ = w.location().set_href(&format!("/?board={}", b.board));
                        }
                    }
                    Err(e) => set_err.set(Some(e.to_string())),
                },
                Ok(r) if r.status() == 403 => set_err.set(Some(i.t("pit.disabled"))),
                _ => set_err.set(Some(i.t("pit.no_server"))),
            }
        });
    };
    let (link, set_link) = signal(String::new());
    let (link_bad, set_link_bad) = signal(false);
    let follow = move || {
        let rooms = parse_rooms(&link.get_untracked());
        if rooms.is_empty() {
            return set_link_bad.set(true);
        }
        if let Some(w) = web_sys::window() {
            let _ = w.location().set_href(&format!("/?pit={}", rooms.join(",")));
        }
    };
    let local = is_local(&origin());
    view! {
        <div class="page-head"><h1>{move || i.t("nav.pits")}</h1></div>
        <div class="grid-2 wide-left">
            <section class="card">
                <h2>{move || i.t("board.title")}</h2>
                <p class="hint">{move || i.t("board.intro")}</p>
                <form class="stack" on:submit=move |ev| { ev.prevent_default(); create(); }>
                    <label class="field">
                        <span>{move || i.t("board.name")}</span>
                        <input type="text" maxlength="80" prop:value=name on:input=move |ev| set_name.set(event_target_value(&ev))
                            placeholder=move || i.t("board.name_ph")/>
                    </label>
                    <label class="field">
                        <span>{move || i.t("board.groups")}</span>
                        <input type="text" maxlength="160" placeholder=move || i.t("board.groups_default") prop:value=groups on:input=move |ev| set_groups.set(event_target_value(&ev))/>
                    </label>
                    <p class="hint small">{move || i.t("board.groups_hint")}</p>
                    <div><button class="primary" type="submit">{move || i.t("board.create")}</button></div>
                </form>
                {move || err.get().map(|e| view! { <p class="error">{e}</p> })}
            </section>
            <section class="card">
                <h2>{move || i.t("pit.follow_title")}</h2>
                <p class="hint">{move || i.t("pit.follow_intro")}</p>
                <form class="pit-add" on:submit=move |ev| { ev.prevent_default(); follow(); }>
                    <label class="field">
                        <span>{move || i.t("pit.link")}</span>
                        <input type="text" prop:value=link on:input=move |ev| { set_link_bad.set(false); set_link.set(event_target_value(&ev)) }
                            placeholder=move || i.t("pit.add_ph")/>
                    </label>
                    <button class="primary" type="submit">{move || i.t("pit.add_go")}</button>
                </form>
                {move || link_bad.get().then(|| view! { <p class="hint warn">{move || i.t("pit.add_bad")}</p> })}
                {local.then(|| view! { <p class="warn-box">{move || i.t("board.local")}</p> })}
            </section>
        </div>
    }
}

/// A pit board on the pits' screen: its QR code and every rider who joined.
#[component]
pub fn BoardView(
    board: String,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
) -> impl IntoView {
    let i = use_i18n();
    let (info, set_info) = signal(None::<Board>);
    let (missing, set_missing) = signal(false);
    let key = storage().and_then(|s| s.get_item(&board_key_store(&board)).ok().flatten());
    let id = board.clone();
    every(3000, move || {
        let id = id.clone();
        spawn_local(async move {
            match gloo_net::http::Request::get(&crate::api(&format!("/api/board/{id}")))
                .send()
                .await
            {
                Ok(r) if r.ok() => {
                    if let Ok(b) = r.json::<Board>().await {
                        set_missing.set(false);
                        if info.get_untracked().as_ref() != Some(&b) {
                            set_info.set(Some(b));
                        }
                    }
                }
                Ok(r) if r.status() == 404 => set_missing.set(true),
                _ => {}
            }
        });
    });
    // Phones reach the server at PUBLIC_URL when it is set (a laptop behind an
    // HTTPS tunnel), else at the address this screen opened.
    let (base, set_base) = signal(origin());
    spawn_local(async move {
        if let Ok(c) = crate::get::<ServerConfig>("/api/config".into()).await
            && let Some(u) = c.public_url
        {
            set_base.set(u);
        }
    });
    let id = board.clone();
    let join = Memo::new(move |_| format!("{}/?join={id}", base.get()));
    let unreachable = Memo::new(move |_| is_local(&base.get()));
    let rooms = Signal::derive(move || {
        info.with(|b| {
            b.as_ref()
                .map(|b| b.riders.iter().map(|r| r.room.clone()).collect())
                .unwrap_or_default()
        })
    });
    let remove = {
        let board = board.clone();
        let key = key.clone();
        move |room: String| {
            let (board, key) = (board.clone(), key.clone().unwrap_or_default());
            set_info.update(|b| {
                if let Some(b) = b {
                    b.riders.retain(|r| r.room != room)
                }
            });
            spawn_local(async move {
                let _ = gloo_net::http::Request::delete(&crate::api(&format!(
                    "/api/board/{board}/riders/{room}"
                )))
                .header("x-board-key", &key)
                .send()
                .await;
            });
        }
    };
    let owner = key.is_some();
    // Close this board (two clicks) and go back to creating a new one.
    let (armed, set_armed) = signal(false);
    let close = {
        let board = board.clone();
        let key = key.clone().unwrap_or_default();
        move || {
            let (board, key) = (board.clone(), key.clone());
            spawn_local(async move {
                let _ =
                    gloo_net::http::Request::delete(&crate::api(&format!("/api/board/{board}")))
                        .header("x-board-key", &key)
                        .send()
                        .await;
                if let Some(s) = storage() {
                    let _ = s.remove_item(&board_key_store(&board));
                }
                if let Some(w) = web_sys::window() {
                    let _ = w.location().set_href("/?board=new");
                }
            });
        }
    };
    let code = board.to_uppercase();
    view! {
        <div class="page-head">
            <h1>{move || info.get().map(|b| b.name).filter(|n| !n.is_empty()).unwrap_or_else(|| i.t("board.title"))}</h1>
            <span class="chip accent">{move || i.tf("board.count", &[("n", rooms.with(Vec::len).to_string())])}</span>
        </div>
        <div class="stand-grid">
            <div class="main-col">
                {move || rooms.with(Vec::is_empty).then(|| view! { <section class="card"><p class="hint">{move || i.t("board.empty")}</p></section> })}
                <PitGrid rooms=rooms on_remove=Callback::new(remove) removable=Signal::derive(move || owner)
                    map_view=map_view set_map_view=set_map_view/>
            </div>
            <div class="side">
                <section class="card board-head">
                    <div class="pit-qr" inner_html=move || qr_svg(&join.get())></div>
                    {(code.len() <= 8).then(|| view! { <div class="board-code">{code.clone()}</div> })}
                    <p class="hint">{move || i.t("board.scan")}</p>
                    <a class="pit-link" href=move || join.get() target="_blank" rel="noopener">{move || join.get()}</a>
                    {move || unreachable.get().then(|| view! { <p class="hint warn">{move || i.t("board.local")}</p> })}
                    {move || missing.get().then(|| view! { <p class="hint warn">{move || i.t("board.missing")}</p> })}
                    {move || info.get().filter(|b| !b.riders.is_empty()).map(|b| view! {
                        <ul class="board-riders">
                            {b.riders.into_iter().map(|r| view! {
                                <li>{r.number.map(|n| format!("#{n} ")).unwrap_or_default()}{r.name}{r.group.map(|g| view! { <span class="muted">{format!(" · {g}")}</span> })}</li>
                            }).collect_view()}
                        </ul>
                    })}
                </section>
                <DayLeaderboard board=board.clone()/>
                <div class="board-actions">
                    {move || missing.get().then(|| view! {
                        <button class="ghost" on:click=move |_| {
                            if let Some(w) = web_sys::window() { let _ = w.location().set_href("/?board=new"); }
                        }>{move || i.t("board.new")}</button>
                    })}
                    {owner.then(|| {
                        let close = close.clone();
                        view! {
                            <button class="ghost danger" class:armed=armed
                                on:click=move |_| if armed.get_untracked() { close() } else { set_armed.set(true) }>
                                {move || if armed.get() { i.t("board.close_confirm") } else { i.t("board.close") }}
                            </button>
                        }
                    })}
                </div>
            </div>
        </div>
    }
}

#[component]
fn DayLeaderboard(board: String) -> impl IntoView {
    let i = use_i18n();
    let (day, set_day) = signal(None::<DayBoard>);
    let node = NodeRef::<leptos::html::Section>::new();
    every(5000, move || {
        let id = board.clone();
        spawn_local(async move {
            if let Ok(r) =
                gloo_net::http::Request::get(&crate::api(&format!("/api/board/{id}/day")))
                    .send()
                    .await
                && r.ok()
                && let Ok(d) = r.json::<DayBoard>().await
                && day.get_untracked().as_ref() != Some(&d)
            {
                set_day.set(Some(d));
            }
        });
    });
    let full = move || {
        if let Some(el) = node.get() {
            let el: &web_sys::Element = &el;
            let _ = el.request_fullscreen();
        }
    };
    let gap = |a: u32, b: u32| {
        if a == b {
            String::new()
        } else {
            format!("+{:.3}", (a - b) as f64 / 1000.0)
        }
    };
    let table = move |rows: Vec<LeaderRow>| {
        let best = rows.first().map(|r| r.best_ms).unwrap_or(0);
        view! {
            <table class="laps-table day-table">
                <thead><tr>
                    <th>"#"</th><th>{move || i.t("day.rider")}</th><th class="num">{move || i.t("day.best")}</th>
                    <th class="num">{move || i.t("day.gap")}</th><th class="num">{move || i.t("day.laps")}</th>
                </tr></thead>
                <tbody>
                    {rows.into_iter().enumerate().map(|(k, r)| view! {
                        <tr class:best=k == 0>
                            <td>{k + 1}</td>
                            <td>{r.number.map(|n| view! { <span class="muted">{format!("#{n} ")}</span> })}{r.name.clone()}</td>
                            <td class="num">{fmt_lap(Some(r.best_ms))}</td>
                            <td class="num muted">{gap(r.best_ms, best)}</td>
                            <td class="num">{r.laps}</td>
                        </tr>
                    }).collect_view()}
                </tbody>
            </table>
        }
    };
    // the group shown: None = every rider
    let (group, set_group) = signal(None::<Option<String>>);
    let _ = table;
    view! {
        <section class="card day-board" node_ref=node>
            <div class="card-head">
                <h2>{move || i.t("day.title")}</h2>
                <button class="ghost small" on:click=move |_| full()>{move || i.t("day.fullscreen")}</button>
            </div>
            {move || {
                let Some(d) = day.get() else { return view! { <p class="hint">{move || i.t("day.loading")}</p> }.into_any() };
                if d.rows.is_empty() {
                    return view! { <p class="hint">{move || i.t("day.empty")}</p> }.into_any();
                }
                // the board's groups in order, then riders without one
                let mut groups: Vec<Option<String>> = d.groups.iter().cloned().map(Some).collect();
                if d.rows.iter().any(|r| r.group.is_none()) && !groups.is_empty() {
                    groups.push(None);
                }
                let shown = group.get();
                let rows: Vec<LeaderRow> = match &shown {
                    None => d.rows.clone(),
                    Some(g) => group_rows(&d.rows, g.as_deref()).into_iter().cloned().collect(),
                };
                let refs: Vec<&LeaderRow> = rows.iter().collect();
                let top = by_progress(&refs).into_iter().next().map(|r| (r.name.clone(), r.progress_ms.unwrap_or(0)));
                let best = rows.first().map(|r| r.best_ms).unwrap_or(0);
                view! {
                    {(!groups.is_empty()).then(|| view! {
                        <div class="seg wide" role="group">
                            <button class:on=shown.is_none() on:click=move |_| set_group.set(None)>{move || i.t("day.all")}</button>
                            {groups.into_iter().map(|g| {
                                let on = shown.as_ref() == Some(&g);
                                let label = g.clone();
                                view! { <button class:on=on on:click=move |_| set_group.set(Some(g.clone()))>{move || label.clone().unwrap_or_else(|| i.t("day.no_group"))}</button> }
                            }).collect_view()}
                        </div>
                    })}
                    <ol class="rank">
                        {rows.into_iter().enumerate().map(|(k, r)| view! {
                            <li>
                                <span class=format!("medal m{}", k + 1)>{k + 1}</span>
                                <span class="name">{r.name.clone()}{r.number.map(|n| view! { <span class="muted">{format!(" #{n}")}</span> })}</span>
                                <span class="muted small">{if k == 0 { String::new() } else { gap(r.best_ms, best) }}</span>
                                <b>{fmt_lap(Some(r.best_ms))}</b>
                            </li>
                        }).collect_view()}
                    </ol>
                    {top.map(|(n, p)| view! {
                        <div class="day-prog">
                            <span class="label">{move || i.t("day.progress")}</span>
                            <div><b>{n}</b><span class="pill good">{format!("−{:.3} s", p as f64 / 1000.0)}</span></div>
                        </div>
                    })}
                }.into_any()
            }}
            <p class="hint small">{move || i.t("day.note")}</p>
        </section>
    }
}

/// A rider's phone after scanning a pit board's QR code: name, number,
/// consent, then live timing that shares into the board.
#[component]
pub fn JoinPage(
    board: String,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
) -> impl IntoView {
    let i = use_i18n();
    let (info, set_info) = signal(None::<Board>);
    let (missing, set_missing) = signal(false);
    {
        let id = board.clone();
        spawn_local(async move {
            match gloo_net::http::Request::get(&crate::api(&format!("/api/board/{id}")))
                .send()
                .await
            {
                Ok(r) if r.ok() => set_info.set(r.json::<Board>().await.ok()),
                _ => set_missing.set(true),
            }
        });
    }
    // filled from the rider's profile on this phone
    let me = crate::profile_view::load_profile();
    let (name, set_name) = signal(me.name);
    let (number, set_number) = signal(me.number.map(|n| n.to_string()).unwrap_or_default());
    let (circuit, set_circuit) = signal(String::new());
    let (group, set_group) = signal(
        storage()
            .and_then(|s| s.get_item(GROUP_KEY).ok().flatten())
            .unwrap_or_default(),
    );
    let groups = move || info.with(|b| b.as_ref().map(|b| b.groups.clone()).unwrap_or_default());
    // with groups, one must be chosen
    let group_ok = move || {
        let g = groups();
        g.is_empty() || g.contains(&group.get())
    };
    let (consent, set_consent) = signal(false);
    let (joined, set_joined) = signal(false);
    let (saved, set_saved) = signal(load_all());
    let board = StoredValue::new(board);
    view! {
        <section class="card">
            <div class="card-head">
                <h2>{move || i.t("join.title")}</h2>
                <span class="label">{move || info.get().map(|b| b.name).unwrap_or_default()}</span>
            </div>
            {move || missing.get().then(|| view! { <p class="hint warn">{move || i.t("board.missing")}</p> })}
            {move || (!joined.get()).then(|| view! {
                <p class="hint">{move || i.t("join.intro")}</p>
                <form on:submit=move |ev| { ev.prevent_default(); if consent.get_untracked() && !name.get_untracked().trim().is_empty() && group_ok() { remember_me(&name.get_untracked(), &number.get_untracked()); if let Some(s) = storage() { let _ = s.set_item(GROUP_KEY, &group.get_untracked()); } set_joined.set(true) } }>
                    <div class="grid-2">
                        <label class="field"><span>{move || i.t("td.name")}</span>
                            <input type="text" required maxlength="40" placeholder=move || i.t("join.name_ph") prop:value=name on:input=move |ev| set_name.set(event_target_value(&ev))/></label>
                        <label class="field"><span>{move || i.t("join.number")}</span>
                            <input type="text" inputmode="numeric" maxlength="3" placeholder=move || i.t("join.number_ph") prop:value=number on:input=move |ev| set_number.set(event_target_value(&ev))/></label>
                        <label class="field"><span>{move || i.t("td.circuit")}</span>
                            <input type="text" maxlength="60" prop:value=circuit on:input=move |ev| set_circuit.set(event_target_value(&ev))
                                placeholder=move || i.t("td.circuit_ph")/></label>
                        {move || (!groups().is_empty()).then(|| view! {
                            <label class="field"><span>{move || i.t("join.group")}</span>
                                <select required on:change=move |ev| set_group.set(event_target_value(&ev))>
                                    <option value="" selected=move || !groups().contains(&group.get_untracked())>{move || i.t("join.group_pick")}</option>
                                    {groups().into_iter().map(|g| { let v = g.clone(); view! {
                                        <option value=v.clone() selected=move || group.get_untracked() == v>{g}</option>
                                    }}).collect_view()}
                                </select>
                            </label>
                        })}
                    </div>
                    <label class="label inline consent">
                        <input type="checkbox" prop:checked=consent on:change=move |ev| set_consent.set(event_target_checked(&ev))/>
                        {move || i.t("join.consent")}
                    </label>
                    <button class="primary" type="submit" disabled=move || !consent.get() || name.get().trim().is_empty() || !group_ok()>{move || i.t("join.go")}</button>
                </form>
            })}
        </section>
        {move || joined.get().then(|| {
            let n = number.get_untracked().trim().parse::<u32>().ok();
            let g = Some(group.get_untracked()).filter(|g| !g.is_empty());
            view! {
                <LiveTrackDay saved=saved rider=name circuit=circuit map_view=map_view set_map_view=set_map_view
                    on_save=move |s| { let _ = keep_session(s, i); set_saved.set(load_all()); }
                    board=(board.get_value(), n, g)/>
            }
        })}
    }
}

/// The level group chosen last, offered first next time.
const GROUP_KEY: &str = "kneedown.board.group";

/// A first join fills the profile, so the next board knows the rider.
fn remember_me(name: &str, number: &str) {
    let mut p = crate::profile_view::load_profile();
    if p.name.trim().is_empty() {
        p.name = name.trim().to_string();
    }
    if p.number.is_none() {
        p.number = number.trim().parse().ok().filter(|n| *n < 1000);
    }
    crate::profile_view::save_profile(&p);
}

/// One screen for the pits: every followed rider, and a field to add one.
#[component]
pub fn PitWall(
    rooms: Vec<String>,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
) -> impl IntoView {
    let i = use_i18n();
    let (rooms, set_rooms) = signal(rooms);
    let (input, set_input) = signal(String::new());
    let (bad, set_bad) = signal(false);
    let add = move || {
        let new = parse_rooms(&input.get_untracked());
        if new.is_empty() {
            set_bad.set(true);
            return;
        }
        set_bad.set(false);
        set_input.set(String::new());
        set_rooms.update(|rs| {
            for r in new {
                if !rs.contains(&r) && rs.len() < MAX_RIDERS {
                    rs.push(r);
                }
            }
            set_url(rs);
        });
    };
    let remove = move |room: String| {
        set_rooms.update(|rs| {
            rs.retain(|r| *r != room);
            set_url(rs);
        });
    };
    view! {
        <PitGrid rooms=Signal::derive(move || rooms.get()) on_remove=Callback::new(remove)
            removable=Signal::derive(move || rooms.with(|r| r.len() > 1))
            map_view=map_view set_map_view=set_map_view/>
        <form class="card pit-add" on:submit=move |ev| { ev.prevent_default(); add(); }>
            <label class="field">
                <span>{move || i.t("pit.add")}</span>
                <input type="text" prop:value=input on:input=move |ev| set_input.set(event_target_value(&ev))
                    placeholder=move || i.t("pit.add_ph")/>
            </label>
            <button class="ghost" type="submit" disabled=move || rooms.with(|r| r.len() >= MAX_RIDERS)>{move || i.t("pit.add_go")}</button>
            {move || bad.get().then(|| view! { <span class="hint warn">{move || i.t("pit.add_bad")}</span> })}
        </form>
    }
}

/// The rider's report as a PDF on this laptop: the saved session when the
/// rider has stopped, else the laps received so far.
fn rider_pdf(i: crate::i18n::I18n, u: Option<PitUpdate>, map: Option<MapShape>) {
    let Some(u) = u else { return };
    if let Some(s) = &u.session {
        crate::pdf::save_session_report(i, s);
        return;
    }
    let layout = map.map(|(l, _)| l).unwrap_or_default();
    let s = motogp_core::trackday::StoredSession {
        version: motogp_core::trackday::StoredSession::VERSION,
        id: crate::trackday_view::new_id(),
        circuit: u.circuit.clone(),
        rider: u.rider.clone(),
        date: Some(crate::trackday_live_view::today()),
        source: "LIVE".into(),
        laps: u.laps.clone(),
        layout,
        splits: None,
        finish: None,
        length_m: None,
        notes: String::new(),
        logbook: None,
        utc_hours: None,
    };
    crate::pdf::save_report(i, &s, &[]);
}

/// Without news for this long, the rider counts as disconnected and the
/// automatic PDF is saved.
const LOST_MS: f64 = 30_000.0;
const AUTO_PDF_KEY: &str = "kneedown.pit.autopdf";

fn auto_pdf_on() -> bool {
    storage()
        .and_then(|s| s.get_item(AUTO_PDF_KEY).ok().flatten())
        .is_none_or(|v| v != "off")
}

fn set_auto_pdf_on(on: bool) {
    if let Some(s) = storage() {
        let _ = s.set_item(AUTO_PDF_KEY, if on { "on" } else { "off" });
    }
}

/// After this long without an update, the data is shown as stale.
const STALE_MS: f64 = 5_000.0;

#[component]
pub fn PitView(
    room: String,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
) -> impl IntoView {
    let i = use_i18n();
    let (update, set_update) = signal(None::<PitUpdate>);
    // local clock when the last update arrived, to run the lap timer
    let (got_at, set_got_at) = signal(0.0f64);
    let (now, set_now) = signal(js_sys::Date::now());
    let (gone, set_gone) = signal(false);
    let (connected, set_connected) = signal(false);
    let (map, set_map) = signal(None::<MapShape>);
    let (status_view, set_status_view) = signal(None::<motogp_core::trackday_live::LiveStatus>);

    // Automatic PDF: on by default, so nothing is lost when a rider stops,
    // drops out of coverage or closes the app.
    let (auto_pdf, set_auto_pdf) = signal(auto_pdf_on());
    // (laps, final session) already saved as a PDF
    let auto_saved = StoredValue::new((0usize, false));
    let (auto_note, set_auto_note) = signal(None::<usize>);

    let apply = move |mut u: PitUpdate| {
        set_connected.set(true);
        if let Some(l) = u.layout.take() {
            set_map.set(Some((l, true)));
        }
        // the stream repeats the last update every 15 s: only new data
        // counts as news from the rider
        let fresh =
            update.with_untracked(|o| o.as_ref().map(|o| o.received_ms)) != Some(u.received_ms);
        if !fresh && !u.ended {
            return;
        }
        set_status_view.set(Some(u.status.clone()));
        set_got_at.set(js_sys::Date::now());
        if u.ended {
            set_gone.set(true);
        }
        set_update.set(Some(u));
    };
    if let Ok(es) = web_sys::EventSource::new(&crate::api(&format!("/api/pit/{room}/stream"))) {
        let on_update =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
                if let Some(text) = e.data().as_string()
                    && let Ok(u) = serde_json::from_str::<PitUpdate>(&text)
                {
                    apply(u);
                }
            });
        let on_gone = Closure::<dyn FnMut()>::new(move || set_gone.set(true));
        let on_err = Closure::<dyn FnMut()>::new(move || set_connected.set(false));
        let _ = es.add_event_listener_with_callback("update", on_update.as_ref().unchecked_ref());
        let _ = es.add_event_listener_with_callback("gone", on_gone.as_ref().unchecked_ref());
        es.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        on_update.forget();
        on_gone.forget();
        on_err.forget();
        let es = send_wrapper::SendWrapper::new(es);
        Effect::new(move |_| {
            if gone.get() {
                es.close();
            }
        });
    }
    // Some tunnels (Cloudflare quick tunnels) do not pass Server-Sent Events:
    // when the stream stays silent, read the latest update every 2 seconds.
    let poll_room = room.clone();
    let poll = Closure::<dyn FnMut()>::new(move || {
        if gone.get_untracked() || js_sys::Date::now() - got_at.get_untracked() < 4_000.0 {
            return;
        }
        let room = poll_room.clone();
        spawn_local(async move {
            match gloo_net::http::Request::get(&crate::api(&format!("/api/pit/{room}")))
                .send()
                .await
            {
                Ok(r) if r.ok() => {
                    if let Ok(u) = r.json::<PitUpdate>().await {
                        // only newer data: the room repeats its last update
                        if update.with_untracked(|o| o.as_ref().map(|o| o.received_ms))
                            != Some(u.received_ms)
                        {
                            apply(u);
                        }
                    }
                }
                Ok(r) if r.status() == 404 => set_gone.set(true),
                _ => {}
            }
        });
    });
    if let Some(w) = web_sys::window()
        && let Ok(id) = w.set_interval_with_callback_and_timeout_and_arguments_0(
            poll.as_ref().unchecked_ref(),
            2_000,
        )
    {
        on_cleanup(move || {
            if let Some(w) = web_sys::window() {
                w.clear_interval_with_handle(id);
            }
        });
    }
    poll.forget();
    every(2_000, move || {
        if !auto_pdf.get_untracked() {
            return;
        }
        let Some(u) = update.get_untracked() else {
            return;
        };
        let n = u.laps.len();
        if n == 0 {
            return;
        }
        let lost = gone.get_untracked() || js_sys::Date::now() - got_at.get_untracked() > LOST_MS;
        let (done_laps, done_session) = auto_saved.get_value();
        let final_session = u.session.is_some();
        if (final_session && !done_session) || (lost && n > done_laps) {
            auto_saved.set_value((n, final_session));
            set_auto_note.set(Some(n));
            rider_pdf(i, Some(u), map.get_untracked());
        }
    });
    // ticks the lap timer between updates
    let tick = Closure::<dyn FnMut()>::new(move || set_now.set(js_sys::Date::now()));
    if let Some(w) = web_sys::window()
        && let Ok(id) = w.set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            100,
        )
    {
        on_cleanup(move || {
            if let Some(w) = web_sys::window() {
                w.clear_interval_with_handle(id);
            }
        });
    }
    tick.forget();

    let age = move || now.get() - got_at.get();
    let stale = move || update.get().is_some() && age() > STALE_MS;
    let st = move || update.get().map(|u| u.status);
    // the lap keeps running between updates, for up to 30 s
    let lap_ms = move || {
        let s = st()?;
        let base = s.lap_ms?;
        if s.state != LiveState::Timing || gone.get() {
            return Some(base);
        }
        Some(base + age().clamp(0.0, 30_000.0) as u32)
    };

    // only when a rider appears: rebuilding the screen on every update
    // would restart its animations each second
    let has_update = Memo::new(move |_| update.with(Option::is_some));
    let goal_ms = move || update.with(|u| u.as_ref().and_then(|u| u.goal_ms));
    view! {
        <section class="card live-td pit-view">
            <div class="tile-head">
                <div>
                    <h2>{move || update.get().map(|u| u.rider).unwrap_or_else(|| i.t("pit.title"))}</h2>
                    <div class="hint small">{move || {
                        let lap = st().map(|s| if s.lap == 0 { i.t("tdl.out_lap") } else { i.tf("tdl.lap_n", &[("n", s.lap.to_string())]) });
                        let c = update.get().map(|u| u.circuit).filter(|c| !c.trim().is_empty());
                        [lap, c].into_iter().flatten().collect::<Vec<_>>().join(" · ")
                    }}</div>
                </div>
                {move || if gone.get() {
                    view! { <span class="chip">{move || i.t("pit.ended")}</span> }.into_any()
                } else if stale() && st().and_then(|s| s.speed_kmh).is_some_and(|v| v < 10.0) {
                    view! { <span class="chip">{move || i.t("pit.idle")}</span> }.into_any()
                } else if stale() {
                    view! { <span class="chip warn">{move || i.tf("pit.stale", &[("s", format!("{:.0}", age() / 1000.0))])}</span> }.into_any()
                } else if connected.get() {
                    view! { <span class="chip good">{move || i.t("pit.on_track")}</span> }.into_any()
                } else {
                    view! { <span class="chip">{move || i.t("pit.connecting")}</span> }.into_any()
                }}
            </div>
            {move || (!has_update.get()).then(|| view! {
                <p class="hint">{move || if gone.get() { i.t("pit.not_found") } else { i.t("pit.waiting") }}</p>
            })}
            {move || has_update.get().then(|| view! {
                <div class="live-state hint small">{move || st().map(|s| match s.state {
                    LiveState::WaitingForGps => i.t("tdl.waiting"),
                    LiveState::FindingLine => i.t("tdl.finding"),
                    LiveState::Timing => String::new(),
                })}</div>
                <div class="live-board" class:stale=stale>
                    <div class="live-time">{move || if stale() { "—".to_string() } else { fmt_lap(lap_ms()) }}</div>
                    {move || st().and_then(|s| s.delta_ms).filter(|_| !stale()).map(|d| view! {
                        <span class="pill" class:good={d < 0} class:bad={d >= 0}>{fmt_delta(d)}</span>
                    })}
                </div>
                <div class="sector-bars" aria-hidden="true">
                    {(0..4).map(|k| view! {
                        <i class=format!("s{}", k + 1)
                            class:done=move || st().is_some_and(|s| s.lap > 0 && k < s.sector)
                            class:sector-best=move || st().is_some_and(|s| s.sectors_ms[k].is_some() && s.sectors_ms[k] == s.best_sectors_ms[k])
                            title=move || st().and_then(|s| s.sectors_ms[k]).map(crate::fmt_sector).unwrap_or_default()></i>
                    }).collect_view()}
                </div>
                <GoalBar
                    laps=Signal::derive(move || update.with(|u| u.as_ref().map(|u| u.laps.clone()).unwrap_or_default()))
                    goal=Signal::derive(goal_ms)/>
                <div class="tile-foot">
                    <span class="hint small">{move || goal_ms().map(|g| format!("{} {}", i.t("goal.short"), fmt_lap(Some(g)))).unwrap_or_else(|| i.tf("tdl.laps_done", &[("n", update.get().map(|u| u.laps.len()).unwrap_or(0).to_string())]))}</span>
                    <label class="check small" title=move || i.t("pdf.auto_hint")>
                        <input type="checkbox" prop:checked=auto_pdf
                            on:change=move |e| { let on = event_target_checked(&e); set_auto_pdf.set(on); set_auto_pdf_on(on); }/>
                        {move || i.t("pdf.auto")}
                    </label>
                    <button class="chip" title=move || i.t("pdf.rider_hint")
                        disabled=move || update.with(|u| u.as_ref().is_none_or(|u| u.laps.is_empty()))
                        on:click=move |_| rider_pdf(i, update.get_untracked(), map.get_untracked())>{move || i.t("pdf.button")}</button>
                </div>
                {move || auto_note.get().map(|n| view! { <p class="hint small">{move || i.tf("pdf.auto_saved", &[("n", n.to_string())])}</p> })}
                <details class="more pit-map">
                    <summary>{move || i.t("pit.details")}</summary>
                    <div class="card-head">
                        <span class="label">{move || i.tf("tdl.laps_done", &[("n", update.get().map(|u| u.laps.len()).unwrap_or(0).to_string())])}</span>
                        <div class="map-tools"><MapTools map_view=map_view set_map_view=set_map_view/></div>
                    </div>
                    <LiveMap map=map status=status_view map_view=map_view/>
                    <div class="table-scroll">
                    <table class="laps-table">
                        <thead><tr>
                            <th>{move || i.t("td.lap")}</th>
                            <th class="num">"S1"</th><th class="num">"S2"</th><th class="num">"S3"</th><th class="num">"S4"</th>
                            <th class="num">{move || i.t("td.time")}</th>
                        </tr></thead>
                        <tbody>
                            {move || {
                                let u = update.get();
                                let laps = u.as_ref().map(|u| u.laps.clone()).unwrap_or_default();
                                let best = u.as_ref().and_then(|u| u.status.best_ms);
                                let bests = u.as_ref().map(|u| u.status.best_sectors_ms).unwrap_or_default();
                                laps.into_iter().rev().map(|l| {
                                    let is_best = l.lap_time_ms.is_some() && l.lap_time_ms == best;
                                    view! {
                                        <tr class:best=is_best class:pit=l.is_pit>
                                            <td>{l.lap_number}</td>
                                            {(0..4).map(|k| {
                                                let v = l.sectors_ms[k];
                                                let txt = v.map(crate::fmt_sector).unwrap_or("–".into());
                                                if v.is_some() && v == bests[k] {
                                                    view! { <td class="num"><span class="best">{txt}</span></td> }.into_any()
                                                } else {
                                                    view! { <td class="num">{txt}</td> }.into_any()
                                                }
                                            }).collect_view()}
                                            <td class="num">{fmt_lap(l.lap_time_ms)}</td>
                                        </tr>
                                    }
                                }).collect_view()
                            }}
                        </tbody>
                    </table>
                    </div>
                    <p class="hint small">{move || i.t("pit.note")}</p>
                </details>
            })}
            {move || update.get().and_then(|u| u.session).map(|s| {
                let (kept, set_kept) = signal(None::<Result<bool, String>>);
                let s2 = s.clone();
                view! {
                    <div class="pit-keep">
                        <span class="label">{move || i.t("pit.session_ready")}</span>
                        {move || match kept.get() {
                            None => { let s = s2.clone(); view! {
                                <button class="primary" on:click=move |_| set_kept.set(Some(keep_session(s.clone(), i)))>
                                    {move || i.t("pit.keep")}</button>
                            }.into_any() }
                            Some(Ok(true)) => view! { <span class="ok-line">{move || i.t("pit.kept")}</span> }.into_any(),
                            Some(Ok(false)) => view! { <span class="hint">{move || i.t("pit.already")}</span> }.into_any(),
                            Some(Err(e)) => view! { <span class="error">{e}</span> }.into_any(),
                        }}
                    </div>
                }
            })}
        </section>
    }
}
