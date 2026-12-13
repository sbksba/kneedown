//! The pits' view of riders sharing their live track-day timing: opened from
//! the link or QR code on a rider's phone (`/?pit=<room>`). Several riders
//! can be followed on one screen (`/?pit=<room>,<room>`), and a session the
//! rider saved can be kept on this device at the end.

use leptos::prelude::*;
use motogp_core::{fmt_lap, pit::PitUpdate, trackday_live::LiveState};
use wasm_bindgen::{JsCast, closure::Closure};

use crate::{
    MapTools,
    i18n::use_i18n,
    track_view::MapView,
    trackday_live_view::{LiveMap, MapShape, fmt_delta},
    trackday_view::keep_session,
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
        <div class="pit-wall" class:multi=move || rooms.with(|r| r.len() > 1)>
            <For each=move || rooms.get() key=|r| r.clone() let:room>
                <div class="pit-slot">
                    {let r = room.clone(); move || (rooms.with(Vec::len) > 1).then(|| {
                        let r = r.clone();
                        view! { <button class="icon-btn pit-remove" title=move || i.t("pit.remove") aria-label=move || i.t("pit.remove")
                            on:click=move |_| remove(r.clone())>"×"</button> }
                    })}
                    <PitView room=room map_view=map_view set_map_view=set_map_view/>
                </div>
            </For>
        </div>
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

    if let Ok(es) = web_sys::EventSource::new(&format!("/api/pit/{room}/stream")) {
        let on_update =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
                if let Some(text) = e.data().as_string()
                    && let Ok(mut u) = serde_json::from_str::<PitUpdate>(&text)
                {
                    set_connected.set(true);
                    if let Some(l) = u.layout.take() {
                        set_map.set(Some((l, true)));
                    }
                    set_status_view.set(Some(u.status.clone()));
                    set_got_at.set(js_sys::Date::now());
                    if u.ended {
                        set_gone.set(true);
                    }
                    set_update.set(Some(u));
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

    view! {
        <section class="card live-td pit-view">
            <div class="card-head">
                <h2>{move || update.get().map(|u| {
                    let c = if u.circuit.trim().is_empty() { String::new() } else { format!(" · {}", u.circuit) };
                    format!("{}{c}", u.rider)
                }).unwrap_or_else(|| i.t("pit.title"))}</h2>
                {move || if gone.get() {
                    view! { <span class="label">{move || i.t("pit.ended")}</span> }.into_any()
                } else if stale() {
                    view! { <span class="label warn">{move || i.tf("pit.stale", &[("s", format!("{:.0}", age() / 1000.0))])}</span> }.into_any()
                } else if connected.get() {
                    view! { <span class="label live-on">{move || i.t("tdl.on")}</span> }.into_any()
                } else {
                    view! { <span class="label">{move || i.t("pit.connecting")}</span> }.into_any()
                }}
            </div>
            {move || update.get().is_none().then(|| view! {
                <p class="hint">{move || if gone.get() { i.t("pit.not_found") } else { i.t("pit.waiting") }}</p>
            })}
            {move || update.get().is_some().then(|| view! {
                <div class="live-state label">{move || st().map(|s| match s.state {
                    LiveState::WaitingForGps => i.t("tdl.waiting"),
                    LiveState::FindingLine => i.t("tdl.finding"),
                    LiveState::Timing => String::new(),
                })}</div>
                <div class="live-board" class:stale=stale>
                    <div class="live-main">
                        <div class="label">{move || st().map(|s| if s.lap == 0 { i.t("tdl.out_lap") } else { i.tf("tdl.lap_n", &[("n", s.lap.to_string())]) })}</div>
                        <div class="live-time">{move || fmt_lap(lap_ms())}</div>
                        <div class="live-delta"
                            class:ahead=move || st().and_then(|s| s.delta_ms).is_some_and(|d| d < 0)
                            class:behind=move || st().and_then(|s| s.delta_ms).is_some_and(|d| d >= 0)>
                            {move || st().and_then(|s| s.delta_ms).map(fmt_delta).unwrap_or_else(|| "–".into())}
                        </div>
                    </div>
                    <div class="live-side">
                        <div><span class="label">{move || i.t("tdl.last")}</span><b>{move || fmt_lap(st().and_then(|s| s.last_ms))}</b></div>
                        <div><span class="label">{move || i.t("td.best")}</span><b>{move || fmt_lap(st().and_then(|s| s.best_ms))}</b></div>
                        <div><span class="label">{move || i.t("tdl.speed_now")}</span><b>{move || st().and_then(|s| s.speed_kmh).map(|v| format!("{v:.0} km/h")).unwrap_or("–".into())}</b></div>
                    </div>
                </div>
                <div class="live-sectors">
                    {(0..4).map(|k| view! {
                        <div class="live-sector"
                            class:now=move || st().is_some_and(|s| s.lap > 0 && s.sector == k)
                            class:sector-best=move || st().is_some_and(|s| s.sectors_ms[k].is_some() && s.sectors_ms[k] == s.best_sectors_ms[k])>
                            <span class="label">{format!("S{}", k + 1)}</span>
                            <b>{move || st().and_then(|s| s.sectors_ms[k]).map(|x| format!("{:.2}", x as f64 / 1000.0)).unwrap_or("–".into())}</b>
                        </div>
                    }).collect_view()}
                </div>
                <div class="card-head">
                    <span class="label">{move || i.tf("tdl.laps_done", &[("n", update.get().map(|u| u.laps.len()).unwrap_or(0).to_string())])}</span>
                    <div class="map-tools"><MapTools map_view=map_view set_map_view=set_map_view/></div>
                </div>
                <LiveMap map=map status=status_view map_view=map_view/>
                <table class="laps-table">
                    <thead><tr>
                        <th>{move || i.t("td.lap")}</th><th class="num">{move || i.t("td.time")}</th>
                        <th class="num">"S1"</th><th class="num">"S2"</th><th class="num">"S3"</th><th class="num">"S4"</th>
                        <th class="num">{move || i.t("td.top")}</th>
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
                                        <td class="num">{fmt_lap(l.lap_time_ms)}</td>
                                        {(0..4).map(|k| {
                                            let v = l.sectors_ms[k];
                                            view! { <td class="num" class:sector-best=v.is_some() && v == bests[k]>{v.map(|x| format!("{:.3}", x as f64 / 1000.0)).unwrap_or("–".into())}</td> }
                                        }).collect_view()}
                                        <td class="num">{l.top_speed_kmh.map(|v| format!("{v:.0}")).unwrap_or_default()}</td>
                                    </tr>
                                }
                            }).collect_view()
                        }}
                    </tbody>
                </table>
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
            <p class="hint small">{move || i.t("pit.note")}</p>
        </section>
    }
}
