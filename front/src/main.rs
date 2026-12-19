//! WASM front-end (Leptos, client-side rendered). Uses the same types and
//! formatting as the API through `motogp-core`.

use leptos::prelude::*;
use motogp_core::{EventSummary, Lap, Stint, short_compound};
use serde::de::DeserializeOwned;

mod follow_view;
mod i18n;
mod import_view;
use i18n::{LangPicker, provide_i18n, use_i18n};
mod live_view;
mod logbook_view;
mod pdf;
mod pit_view;
mod profile_view;
mod share_view;
mod theme;
use import_view::ImportPage;
mod track_view;
mod trackday_live_view;
mod trackday_view;
use live_view::LiveMap;
use track_view::{MapView, SessionTrack, TrackReplay};
use trackday_view::TrackDayPage;

/// Product name, shown in the header and the tab title. Change it here only.
pub const APP_NAME: &str = "Kneedown";

/// Version of this build: `[workspace.package] version` of the root
/// Cargo.toml, the one place a release changes it. Shown in the footer and
/// names the service worker's cache.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Riders on the chart at once: the first three palette slots stay
/// distinguishable for colour-blind readers.
const MAX_RIDERS: usize = 3;
const PALETTE: [&str; 8] = [
    "var(--series-1)",
    "var(--series-2)",
    "var(--series-3)",
    "var(--series-4)",
    "var(--series-5)",
    "var(--series-6)",
    "var(--series-7)",
    "var(--series-8)",
];

/// Each rider keeps one colour everywhere (chart, table, map, live), keyed
/// on the race number. With 20+ riders and 8 hues, two riders can share a
/// colour: the map and the labels always show the number as well.
pub(crate) fn rider_colour(n: u32) -> &'static str {
    PALETTE[(n as usize) % PALETTE.len()]
}

/// Moves to another page of the app (0 MotoGP, 1 my track day, 2 import,
/// 4 pit board, 7 profile).
#[derive(Clone, Copy)]
pub(crate) struct Nav(pub WriteSignal<u8>);

/// "14" and "juin" for a date `YYYY-MM-DD`, in the app's language.
pub(crate) fn day_month(date: &str) -> Option<(String, String)> {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(date.get(..10)?));
    if d.get_time().is_nan() {
        return None;
    }
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &"month".into(), &"short".into());
    let _ = js_sys::Reflect::set(&opts, &"timeZone".into(), &"UTC".into());
    let month: String = d
        .to_locale_date_string(use_i18n().lang.get_untracked(), &opts)
        .into();
    Some((d.get_utc_date().to_string(), month))
}

/// A lap time as the screens show it: `1:53.525` (the PDF report keeps
/// `1'53.525`).
pub(crate) fn fmt_lap(ms: Option<u32>) -> String {
    motogp_core::fmt_lap(ms).replacen('\'', ":", 1)
}

/// A sector or a time under a minute: `27.846`.
pub(crate) fn fmt_sector(ms: u32) -> String {
    let t = fmt_lap(Some(ms));
    t.strip_prefix("0:").map(str::to_string).unwrap_or(t)
}

/// The rider's number in a dot of their colour.
pub(crate) fn rider_dot(n: u32) -> impl IntoView {
    view! { <span class="rdot" style=format!("background:{}", rider_colour(n))>{n}</span> }
}

/// A tyre compound, translated ("Tendre"), or the raw name.
pub(crate) fn tyre_name(compound: Option<&str>) -> String {
    let Some(c) = compound.map(short_compound) else {
        return "–".into();
    };
    let key = format!("tyre.{c}");
    let t = use_i18n().t(&key);
    if t == key { c.to_string() } else { t }
}

/// A tyre as a ring with its first letter, coloured by compound.
pub(crate) fn tyre_dot(compound: Option<String>) -> impl IntoView {
    compound.is_some().then(|| tyre_ring(compound))
}

fn tyre_ring(compound: Option<String>) -> impl IntoView {
    let label = compound
        .as_deref()
        .map(short_compound)
        .unwrap_or("?")
        .to_lowercase();
    let name = tyre_name(compound.as_deref());
    let letter = name.chars().next().unwrap_or('?').to_string();
    view! { <span class=format!("tdot tyre-{label}") title=name>{letter}</span> }
}

/// The Kneedown server the app talks to. Empty means this page's own origin
/// (the web-app and the installed PWA). A native shell (Tauri, later), whose
/// page is local, sets it in `localStorage` under `kneedown.server` or in a
/// `<meta name="kneedown-server">` tag.
pub(crate) fn server() -> String {
    let w = web_sys::window();
    let saved = w
        .as_ref()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("kneedown.server").ok().flatten());
    let meta = || {
        w.as_ref()?
            .document()?
            .query_selector("meta[name=kneedown-server]")
            .ok()??
            .get_attribute("content")
    };
    saved
        .or_else(meta)
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
        .unwrap_or_default()
}

/// The online demo on the showcase site: its page carries
/// `<meta name="kneedown-demo">` (added by scripts/build-demo.sh).
pub(crate) fn demo() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector("meta[name=kneedown-demo]").ok().flatten())
        .is_some()
}

/// Full URL of an API path on [`server`]. The demo has no server: it reads
/// the answers saved next to its page (`api/seasons.json`, ...).
pub(crate) fn api(path: &str) -> String {
    if demo() {
        return format!(".{path}.json");
    }
    format!("{}{path}", server())
}

/// Where the rider's data stays: the browser, or in the demo only this tab,
/// so a visitor leaves nothing behind.
pub(crate) fn store() -> Option<web_sys::Storage> {
    let w = web_sys::window()?;
    if demo() {
        w.session_storage().ok().flatten()
    } else {
        w.local_storage().ok().flatten()
    }
}

/// Address others use to reach the server, for links and QR codes.
pub(crate) fn server_origin() -> String {
    let s = server();
    if !s.is_empty() {
        return s;
    }
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_default()
}

pub(crate) async fn get<T: DeserializeOwned>(path: String) -> Result<T, String> {
    let res = gloo_net::http::Request::get(&api(&path))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.ok() {
        return Err(format!("{} {}", res.status(), path));
    }
    res.json().await.map_err(|e| e.to_string())
}

fn session_label(kind: &str) -> String {
    let i = use_i18n();
    match kind {
        "RAC" | "SPR" | "WUP" | "TRACKDAY" => i.t(&format!("session.{kind}")),
        k => k.to_string(),
    }
}

/// Line dashes of the 3 riders picked for the chart, in pick order. Two
/// riders can have the same colour: the line and the point shape tell them
/// apart (solid + circle, dashes + square, dots + diamond).
const CHART_DASH: [&str; 3] = ["", "9 6", "2 5"];

/// The point of a chart line for pick `slot`, centred on (x, y).
fn chart_mark(slot: usize, x: f64, y: f64, r: f64, colour: &'static str) -> AnyView {
    match slot % 3 {
        0 => view! { <circle cx=x cy=y r=r fill=colour class="dot"/> }.into_any(),
        1 => view! { <rect x=x - r y=y - r width=2.0 * r height=2.0 * r fill=colour class="dot"/> }
            .into_any(),
        _ => {
            let r = r * 1.3;
            let d = format!(
                "M{x:.1},{:.1}L{:.1},{y:.1}L{x:.1},{:.1}L{:.1},{y:.1}Z",
                y - r,
                x + r,
                y + r,
                x - r
            );
            view! { <path d=d fill=colour class="dot"/> }.into_any()
        }
    }
}

/// A small sample of the line and point of pick `slot`, for the legend.
pub(crate) fn chart_key(slot: usize, colour: &'static str) -> impl IntoView {
    view! {
        <svg class="chart-key" viewBox="0 0 30 12" width="30" height="12" aria-hidden="true">
            <line x1="1" x2="29" y1="6" y2="6" stroke=colour stroke-width="2" stroke-dasharray=CHART_DASH[slot % 3]/>
            {chart_mark(slot, 15.0, 6.0, 3.5, colour)}
        </svg>
    }
}

/// (colour slot, rider number, label, (lap, time ms) points)
type Series = (usize, u32, String, Vec<(u32, u32)>);

#[component]
pub(crate) fn LapChart(laps: Vec<Lap>, selected: Vec<u32>) -> impl IntoView {
    const W: f64 = 1000.0;
    const H: f64 = 320.0;
    const PAD_L: f64 = 56.0;
    const PAD_B: f64 = 28.0;
    const PAD_T: f64 = 10.0;
    const PAD_R: f64 = 40.0;

    // Lap 1 (standing start) and cancelled laps are left out.
    let series: Vec<Series> = selected
        .iter()
        .enumerate()
        .map(|(slot, &n)| {
            let pts: Vec<(u32, u32)> = laps
                .iter()
                .filter(|l| l.rider_number == n && l.lap_number > 1 && !l.is_cancelled)
                .filter_map(|l| Some((l.lap_number, l.lap_time_ms?)))
                .collect();
            let name = laps
                .iter()
                .find(|l| l.rider_number == n)
                .map(|l| l.rider_name.clone())
                .unwrap_or_default();
            (slot, n, name, pts)
        })
        .collect();

    let all: Vec<(u32, u32)> = series.iter().flat_map(|s| s.3.iter().copied()).collect();
    if all.is_empty() {
        return view! { <p class="hint">{move || use_i18n().t("chart.pick")}</p> }.into_any();
    }
    let (min_lap, max_lap) = (
        all.iter().map(|p| p.0).min().unwrap(),
        all.iter().map(|p| p.0).max().unwrap(),
    );
    let mut times: Vec<u32> = all.iter().map(|p| p.1).collect();
    times.sort_unstable();
    // Clip the y range to the 95th percentile so one slow lap doesn't flatten the rest.
    let lo = (times[0] as f64 / 100.0).floor() * 100.0 - 100.0;
    let hi = (times[(times.len() * 95 / 100).min(times.len() - 1)] as f64 / 100.0).ceil() * 100.0
        + 100.0;
    let x = move |lap: u32| {
        PAD_L + (lap - min_lap) as f64 / (max_lap - min_lap).max(1) as f64 * (W - PAD_L - PAD_R)
    };
    let y =
        move |ms: u32| PAD_T + (1.0 - ((ms as f64).min(hi) - lo) / (hi - lo)) * (H - PAD_T - PAD_B);

    // at most ~7 gridlines, on round steps
    let step = [
        100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0, 20_000.0, 60_000.0,
    ]
    .into_iter()
    .find(|st| (hi - lo) / st <= 7.0)
    .unwrap_or(120_000.0);
    let y_ticks: Vec<f64> = (0..)
        .map(|i| (lo / step).ceil() * step + i as f64 * step)
        .take_while(|v| *v <= hi)
        .collect();
    let x_step = if max_lap - min_lap > 15 { 2 } else { 1 };
    let x_ticks: Vec<u32> = (min_lap..=max_lap).step_by(x_step).collect();

    view! {
        <svg viewBox=format!("0 0 {W} {H}") class="chart" role="img" aria-label=move || use_i18n().t("chart.aria")>
            {y_ticks.into_iter().map(|v| view! {
                <line x1=PAD_L x2=W - PAD_R y1=y(v as u32) y2=y(v as u32) class="grid"/>
                <text x=PAD_L - 8.0 y=y(v as u32) + 4.0 class="tick" text-anchor="end">{format!("{:.1}", v / 1000.0)}</text>
            }).collect_view()}
            {x_ticks.into_iter().map(|l| view! {
                <text x=x(l) y=H - 8.0 class="tick" text-anchor="middle">{l}</text>
            }).collect_view()}
            <line x1=PAD_L x2=W - PAD_R y1=H - PAD_B y2=H - PAD_B class="axis"/>
            {series.into_iter().map(|(slot, n, name, pts)| {
                let d = pts.iter().map(|(l, t)| format!("{:.1},{:.1}", x(*l), y(*t))).collect::<Vec<_>>().join(" ");
                // the rider's number after the last point
                let end = pts.last().map(|(l, t)| (x(*l), y(*t)));
                view! {
                    <g>
                        <polyline points=d fill="none" stroke=rider_colour(n) stroke-width="2" stroke-dasharray=CHART_DASH[slot % 3]/>
                        {pts.into_iter().map(|(l, t)| view! {
                            <g>
                                {chart_mark(slot, x(l), y(t), 4.0, rider_colour(n))}
                                <title>{format!("#{n} {name} · lap {l} · {}", fmt_lap(Some(t)))}</title>
                            </g>
                        }).collect_view()}
                        {end.map(|(ex, ey)| view! {
                            <text x=ex + 8.0 y=ey - 8.0 class="end-label" fill=rider_colour(n)>{format!("#{n}")}</text>
                        })}
                    </g>
                }
            }).collect_view()}
        </svg>
    }
    .into_any()
}

/// Marc Márquez's last MotoGP race (Valencia GP, 29 November 2026), shown
/// first with a tribute line when `motogp-ingest tribute` loaded it.
const TRIBUTE: (u32, &str) = (2026, "VAL");

#[component]
fn App() -> impl IntoView {
    provide_i18n();
    let seasons = LocalResource::new(|| get::<Vec<u32>>("/api/seasons".into()));
    let (year, set_year) = signal(None::<u32>);
    Effect::new(move |_| {
        if let Some(Ok(y)) = seasons.get()
            && year.get_untracked().is_none()
        {
            // the tribute race, when it was downloaded, is what the demo opens on
            let tribute = y.contains(&TRIBUTE.0).then_some(TRIBUTE.0);
            set_year.set(tribute.or_else(|| y.first().copied()));
        }
    });

    let events = LocalResource::new(move || async move {
        match year.get() {
            Some(y) => get::<Vec<EventSummary>>(format!("/api/seasons/{y}/events")).await,
            None => Ok(vec![]),
        }
    });
    let (event_id, set_event_id) = signal(None::<String>);
    let (session_id, set_session_id) = signal(None::<String>);
    let event = move || -> Option<EventSummary> {
        let evs = events.get()?.as_ref().ok()?.clone();
        let id = event_id.get();
        evs.iter()
            .find(|e| Some(&e.id) == id.as_ref())
            .cloned()
            .or_else(|| evs.last().cloned())
    };
    Effect::new(move |_| {
        if let Some(e) = event() {
            let s = e
                .sessions
                .iter()
                .find(|s| s.kind == "RAC")
                .or(e.sessions.first());
            set_session_id.set(s.map(|s| s.id.clone()));
        }
    });

    let data = LocalResource::new(move || async move {
        let Some(id) = session_id.get() else {
            return Ok((vec![], vec![]));
        };
        let stints = get::<Vec<Stint>>(format!("/api/sessions/{id}/stints")).await?;
        let laps = get::<Vec<Lap>>(format!("/api/sessions/{id}/laps")).await?;
        Ok::<_, String>((stints, laps))
    });

    // The layout may be missing for an event: that is not an error.
    let track = LocalResource::new(move || async move {
        let id = session_id.get()?;
        get::<SessionTrack>(format!("/api/sessions/{id}/track"))
            .await
            .ok()
    });

    let (selected, set_selected) = signal(Vec::<u32>::new());
    let (live, set_live) = signal(false);
    let (map_view, set_map_view) = signal(MapView::default());
    // Friends following riders from the pits: `/?pit=<room>[,<room>...]`
    let params = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|q| web_sys::UrlSearchParams::new_with_str(&q).ok());
    let param = |k: &str| {
        params
            .as_ref()
            .and_then(|p| p.get(k))
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty() && v.len() <= 64)
    };
    let pit_room = param("pit")
        .map(|r| pit_view::parse_rooms(&r))
        .filter(|r| !r.is_empty());
    // A pit board on the pits' PC (`?board=`) and a rider joining it (`?join=`)
    // `?board=new` opens the pits' screen ready to create a board
    let new_board = param("board").is_some_and(|b| b == "new");
    let board = param("board").filter(|b| b != "new");
    let join = param("join");
    // A session sent by a friend: `?share=<id>`
    let share = param("share");
    // Someone close to the rider following them: `?follow=<room>`
    let follow = param("follow").filter(|r| !pit_view::parse_rooms(r).is_empty());
    // 0 analysis (MotoGP), 1 my track day (amateurs), 2 import (engineers),
    // 3 following riders from the pits, 4 pit board, 5 joining a pit board,
    // 6 someone close following one rider
    let first = if follow.is_some() {
        6u8
    } else if join.is_some() {
        5
    } else if pit_room.is_some() {
        3
    } else if board.is_some() || new_board {
        4
    } else if share.is_some() {
        1
    } else {
        0
    };
    let (page, set_page) = signal(first);
    provide_context(Nav(set_page));
    let importing = Memo::new(move |_| page.get() != 0);
    // The lap chart and the stints follow the map: the laps done at the
    // replay clock, or the laps of the live session.
    let (replay_laps, set_replay_laps) = signal(None::<Vec<Lap>>);
    let live_laps = RwSignal::new(None::<Vec<Lap>>);
    let all_laps = move || {
        data.get()
            .and_then(|d| d.as_ref().ok().map(|d| d.1.clone()))
            .unwrap_or_default()
    };
    let shown_laps = Memo::new(move |_| -> Option<Vec<Lap>> {
        if live.get() {
            Some(live_laps.get().unwrap_or_default())
        } else {
            replay_laps.get()
        }
    });
    // Sort stints by median pace and pre-select the two fastest riders.
    let sorted = |mut s: Vec<Stint>| {
        s.sort_by_key(|s| s.median_ms.unwrap_or(u32::MAX));
        s
    };
    let all_stints = move || {
        sorted(
            data.get()
                .and_then(|d| d.as_ref().ok().map(|d| d.0.clone()))
                .unwrap_or_default(),
        )
    };
    let stints = move || -> Vec<Stint> {
        match shown_laps.get() {
            Some(laps) => sorted(motogp_core::build_stints(&laps)),
            None => all_stints(),
        }
    };
    Effect::new(move |_| {
        let mut firsts = Vec::new();
        for s in all_stints() {
            if !firsts.contains(&s.rider_number) && firsts.len() < 2 {
                firsts.push(s.rider_number);
            }
        }
        set_selected.set(firsts);
    });
    // Live riders are not those of the session on screen: when none of the
    // selected riders is in the live laps, pick the two fastest there.
    Effect::new(move |_| {
        let Some(laps) = shown_laps.get().filter(|_| live.get()) else {
            return;
        };
        let st = sorted(motogp_core::build_stints(&laps));
        if selected
            .with_untracked(|sel| sel.iter().any(|n| st.iter().any(|s| s.rider_number == *n)))
        {
            return;
        }
        let mut firsts = Vec::new();
        for s in st {
            if !firsts.contains(&s.rider_number) && firsts.len() < 2 {
                firsts.push(s.rider_number);
            }
        }
        set_selected.set(firsts);
    });
    let toggle = move |n: u32| {
        set_selected.update(|sel| {
            if let Some(i) = sel.iter().position(|x| *x == n) {
                sel.remove(i);
            } else if sel.len() < MAX_RIDERS {
                sel.push(n);
            }
        })
    };

    let error = move || {
        [
            seasons.get().and_then(|r| r.as_ref().err().cloned()),
            data.get().and_then(|r| r.as_ref().err().cloned()),
        ]
        .into_iter()
        .flatten()
        .next()
    };

    let stats = move || -> Option<SessionStats> {
        let laps = data.get()?.as_ref().ok()?.1.clone();
        let length_m = track.get().flatten().map(|t| t.track.length_m);
        SessionStats::from(&laps, length_m)
    };

    let i = use_i18n();
    Effect::new(move |_| {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            doc.set_title(&format!("{APP_NAME} · {}", i.t("tagline")));
        }
    });

    // the avatar shows the rider's number, else their initial
    let avatar = move || {
        page.get();
        let p = profile_view::load_profile();
        p.number
            .map(|n| n.to_string())
            .or_else(|| p.name.chars().next().map(|c| c.to_uppercase().to_string()))
            .unwrap_or_else(|| "?".into())
    };
    let tab = move |n: u8, key: &'static str, short: &'static str, hide: bool| {
        view! {
            <button class:hidden=hide class:on=move || page.get() == n aria-current=move || (page.get() == n).then_some("page")
                on:click=move |_| set_page.set(n)>
                <span class="long">{move || i.t(key)}</span><span class="short">{move || i.t(short)}</span>
            </button>
        }
    };
    let pick = move |label: &'static str, sel: AnyView| {
        view! {
            <span class="pick" title=move || i.t(label)>{sel}</span>
        }
    };

    view! {
        <main class="viz-root">
            <header>
                <div class="logo" title=move || i.t("tagline")>
                    <Logo/>
                    <h1>{APP_NAME}</h1>
                </div>
                <nav class="seg tabs" aria-label=move || i.t("nav.label")>
                    {tab(0, "nav.motogp", "nav.motogp", false)}
                    {tab(1, "nav.trackday", "nav.trackday_short", false)}
                    {tab(4, "nav.pits", "nav.pits", demo())}
                    {tab(2, "nav.import", "nav.import", demo())}
                </nav>
                <div class="header-right">
                    <LangPicker/>
                    <theme::ThemePicker/>
                    <button class="avatar" class:on=move || page.get() == 7 title=move || i.t("profile.open")
                        aria-label=move || i.t("profile.open") on:click=move |_| set_page.set(7)>{avatar}</button>
                </div>
            </header>
            {demo().then(|| view! { <p class="demo-note">{move || i.t("demo.note")}</p> })}
            <div class="subbar" class:hidden=move || importing.get()>
                <div class="filters">
                    {pick("filter.year", view! {
                    <select on:change=move |ev| set_year.set(event_target_value(&ev).parse().ok())>
                        {move || seasons.get().and_then(|r| r.as_ref().ok().cloned()).unwrap_or_default().into_iter().map(|y| {
                            view! { <option value=y selected=move || year.get() == Some(y)>{y}</option> }
                        }).collect_view()}
                    </select>
                    }.into_any())}
                    {pick("filter.event", view! {
                    <select on:change=move |ev| set_event_id.set(Some(event_target_value(&ev)))>
                        {move || {
                            let current = event().map(|e| e.id);
                            events.get().and_then(|r| r.as_ref().ok().cloned()).unwrap_or_default().into_iter().map(|e| {
                                let sel = current.as_ref() == Some(&e.id);
                                view! { <option value=e.id.clone() selected=sel>{e.name}</option> }
                            }).collect_view()
                        }}
                    </select>
                    }.into_any())}
                    {pick("filter.session", view! {
                    <select on:change=move |ev| set_session_id.set(Some(event_target_value(&ev)))>
                        {move || event().map(|e| e.sessions).unwrap_or_default().into_iter().map(|s| {
                            let sel = session_id.get().as_ref() == Some(&s.id);
                            view! { <option value=s.id.clone() selected=sel>{session_label(&s.kind)}</option> }
                        }).collect_view()}
                    </select>
                    }.into_any())}
                </div>
                <div class="seg mode" role="group" aria-label=move || i.t("map.mode")>
                    <button class:on=move || !live.get() on:click=move |_| set_live.set(false)>{move || i.t("map.replay")}</button>
                    <button class:on=move || live.get() on:click=move |_| set_live.set(true)>{move || i.t("map.live")}</button>
                </div>
            </div>
            {move || (page.get() == 1).then(|| view! { <TrackDayPage map_view=map_view set_map_view=set_map_view share=share.clone()/> })}
            {let rooms = pit_room.clone(); move || (page.get() == 3).then(|| rooms.clone()).flatten().map(|rooms| view! { <pit_view::PitWall rooms=rooms map_view=map_view set_map_view=set_map_view/> })}
            {let b = board.clone(); move || (page.get() == 4).then(|| match b.clone() {
                Some(b) => view! { <pit_view::BoardView board=b map_view=map_view set_map_view=set_map_view/> }.into_any(),
                None => view! { <pit_view::BoardStart/> }.into_any(),
            })}
            {let f = follow.clone(); move || (page.get() == 6).then(|| f.clone()).flatten().map(|room| view! { <follow_view::FollowView room=room map_view=map_view/> })}
            {let j = join.clone(); move || (page.get() == 5).then(|| j.clone()).flatten().map(|b| view! { <pit_view::JoinPage board=b map_view=map_view set_map_view=set_map_view/> })}
            {move || (page.get() == 2).then(|| view! {
                <ImportPage on_imported=move |_| { seasons.refetch(); events.refetch(); data.refetch(); }/>
            })}
            {move || (page.get() == 7).then(|| view! { <profile_view::ProfilePage/> })}
            {move || event().filter(|e| !importing.get() && e.year == TRIBUTE.0 && e.short_name.as_deref() == Some(TRIBUTE.1)).map(|_| view! {
                <p class="tribute"><span class="label">{move || i.t("tribute.label")}</span>{move || i.t("tribute.text")}</p>
            })}
            {move || error().filter(|_| !importing.get()).map(|e| view! { <p class="error">{move || i.t("error.api")} {e}</p> })}
            <div class="analysis" class:live=move || live.get() class:hidden=move || importing.get()>
            {move || (!live.get()).then(stats).flatten().map(|s| view! { <StatStrip s=s/> })}
            {move || live.get().then(|| view! { <LiveMap selected=selected map_view=map_view set_map_view=set_map_view on_toggle=move |n| toggle(n) live_laps=live_laps/> })}
            {move || (!live.get()).then(|| {
                let laps = data.get().and_then(|d| d.as_ref().ok().map(|d| d.1.clone())).unwrap_or_default();
                match track.get().flatten() {
                    Some(t) if !laps.is_empty() => view! {
                        <TrackReplay data=t laps=laps selected=selected map_view=map_view set_map_view=set_map_view on_toggle=move |n| toggle(n) set_shown=set_replay_laps/>
                    }.into_any(),
                    _ => view! { <section class="card map-card"><p class="hint">{move || i.t("map.no_layout")}</p></section> }.into_any(),
                }
            })}

            <section class="card chart-card">
                <div class="card-head">
                    <h2>{move || i.t("chart.title")}</h2>
                    <div class="legend">
                        {move || {
                            let st = stints();
                            selected.get().into_iter().enumerate().map(|(slot, n)| {
                                let name = st.iter().find(|s| s.rider_number == n).map(|s| s.rider_name.clone()).unwrap_or_default();
                                view! { <span style=format!("color:{}", rider_colour(n))>{chart_key(slot, rider_colour(n))}{format!("#{n} {name}")}</span> }
                            }).collect_view()
                        }}
                        <span class="muted">{move || i.t("chart.pick_up_to")}</span>
                    </div>
                </div>
                {move || {
                    let laps = shown_laps.get().unwrap_or_else(all_laps);
                    view! { <LapChart laps=laps selected=selected.get()/> }
                }}
                <p class="hint">{move || i.t("chart.hint")}</p>
            </section>

            <section class="card stints-card">
                <div class="card-head">
                    <h2>{move || i.t("stints.title")}</h2>
                    <span class="label">{move || i.t("stints.drop_hint")}</span>
                </div>
                <div class="table-scroll">
                <table>
                    <thead><tr>
                        <th>{move || i.t("stints.rider")}</th><th class="num">{move || i.t("stints.front")}</th><th class="num">{move || i.t("stints.rear")}</th><th class="num">{move || i.t("stints.laps")}</th>
                        <th class="num">{move || i.t("stints.best")}</th><th class="num">{move || i.t("stints.median")}</th><th class="num">{move || i.t("stints.drop")}</th>
                    </tr></thead>
                    <tbody>
                        {move || stints().into_iter().map(|s| {
                            let n = s.rider_number;
                            let slot = move || selected.get().iter().position(|x| *x == n);
                            let drop = s.drop_off_ms_per_lap.map(|d| format!("{:+.3}", d / 1000.0));
                            let lost = s.drop_off_ms_per_lap.is_some_and(|d| d > 0.0);
                            view! {
                                <tr on:click=move |_| toggle(n) class:sel=move || slot().is_some()>
                                    <td>{format!("#{n} {}", s.rider_name)}</td>
                                    <td class="num">{tyre_name(s.front_tyre.as_deref())}</td>
                                    <td class="num">{tyre_name(s.rear_tyre.as_deref())}</td>
                                    <td class="num" title=format!("{}–{}", s.start_lap, s.end_lap)>{s.end_lap + 1 - s.start_lap.min(s.end_lap)}</td>
                                    <td class="num">{fmt_lap(s.best_ms)}</td>
                                    <td class="num">{fmt_lap(s.median_ms)}</td>
                                    <td class="num">{match drop {
                                        Some(d) => view! { <span class="pill" class:bad=lost class:good={!lost}>{d}</span> }.into_any(),
                                        None => view! { "–" }.into_any(),
                                    }}</td>
                                </tr>
                            }
                        }).collect_view()}
                    </tbody>
                </table>
                </div>
            </section>
            {move || {
                let laps = shown_laps.get().unwrap_or_else(all_laps);
                view! { <LapsCard laps=laps selected=selected/> }
            }}
            </div>
            <nav class="tabbar" aria-label=move || i.t("nav.label")>
                {tab(0, "nav.motogp", "nav.motogp", false)}
                {tab(1, "nav.trackday", "nav.trackday_short", false)}
                {tab(4, "nav.pits", "nav.pits", demo())}
                {tab(2, "nav.import", "nav.import", demo())}
            </nav>
            <footer>{move || format!("{} · v{APP_VERSION}", i.t("footer"))}</footer>
        </main>
    }
}

/// The best lap: (time, rider, name, lap, front tyre, rear tyre).
type BestLap = (u32, u32, String, u32, Option<String>, Option<String>);

/// Headline numbers for the selected session.
#[derive(Clone)]
struct SessionStats {
    best: Option<BestLap>,
    top_speed: Option<(f32, u32, String)>,
    riders: usize,
    laps: u32,
    length_m: Option<f64>,
}

impl SessionStats {
    fn from(laps: &[Lap], length_m: Option<f64>) -> Option<Self> {
        if laps.is_empty() {
            return None;
        }
        let best = laps
            .iter()
            .filter(|l| !l.is_cancelled)
            .filter_map(|l| {
                Some((
                    l.lap_time_ms?,
                    l.rider_number,
                    l.rider_name.clone(),
                    l.lap_number,
                    l.front_tyre.clone(),
                    l.rear_tyre.clone(),
                ))
            })
            .min_by_key(|b| b.0);
        let top_speed = laps
            .iter()
            .filter_map(|l| Some((l.top_speed_kmh?, l.rider_number, l.rider_name.clone())))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let mut riders: Vec<u32> = laps.iter().map(|l| l.rider_number).collect();
        riders.sort_unstable();
        riders.dedup();
        Some(Self {
            best,
            top_speed,
            riders: riders.len(),
            laps: laps.iter().map(|l| l.lap_number).max().unwrap_or(0),
            length_m,
        })
    }
}

#[component]
fn StatStrip(s: SessionStats) -> impl IntoView {
    let i = use_i18n();
    let short = |c: &Option<String>| {
        tyre_name(c.as_deref())
            .chars()
            .next()
            .unwrap_or('?')
            .to_string()
    };
    view! {
        <div class="stats" aria-label=move || i.t("stats.aria")>
            <div class="card stat hero">
                <div class="label">{move || i.t("stats.fastest")}</div>
                {match s.best.clone() {
                    Some((ms, n, name, lap, f, r)) => view! {
                        <div class="value">{fmt_lap(Some(ms))}</div>
                        <div class="who">
                            <span class="pill rider" style=format!("color:{}", rider_colour(n))>{format!("#{n} {name}")}</span>
                            <span>{i.tf("stats.best_detail", &[("lap", lap.to_string()), ("f", short(&f)), ("r", short(&r))])}</span>
                        </div>
                    }.into_any(),
                    None => view! { <div class="value">"–"</div> }.into_any(),
                }}
            </div>
            <div class="card stat">
                <div class="label">{move || i.t("stats.top_speed")}</div>
                {match s.top_speed.clone() {
                    Some((v, n, name)) => view! {
                        <div class="value">{format!("{v:.0}")}</div>
                        <div class="who">{format!("km/h · #{n} {name}")}</div>
                    }.into_any(),
                    None => view! { <div class="value">"–"</div> }.into_any(),
                }}
            </div>
            <div class="card stat">
                <div class="label">{move || i.t("stats.circuit")}</div>
                <div class="value">{s.length_m.map(|m| format!("{:.2}", m / 1000.0)).unwrap_or("–".into())}</div>
                <div class="who">{i.tf("stats.circuit_detail", &[("laps", s.laps.to_string()), ("riders", s.riders.to_string())])}</div>
            </div>
        </div>
    }
}

/// Every lap of one rider, with the four sectors: the best of each column
/// stands out and the best lap's row is lit. One of the riders on the chart.
#[component]
fn LapsCard(laps: Vec<Lap>, selected: ReadSignal<Vec<u32>>) -> impl IntoView {
    let i = use_i18n();
    let (pick, set_pick) = signal(None::<u32>);
    let rider = move || {
        let sel = selected.get();
        pick.get()
            .filter(|p| sel.contains(p))
            .or(sel.first().copied())
    };
    view! {
        {move || rider().map(|n| {
            let mine: Vec<Lap> = laps.iter().filter(|l| l.rider_number == n).cloned().collect();
            let name = mine.first().map(|l| l.rider_name.clone()).unwrap_or_default();
            let timed = |l: &&Lap| !l.is_cancelled && !l.is_pit && l.lap_number > 1;
            let best_s: Vec<Option<u32>> = (0..4).map(|k| mine.iter().filter(timed).filter_map(|l| l.sectors_ms[k]).min()).collect();
            let best_lap = mine.iter().filter(timed).filter_map(|l| l.lap_time_ms).min();
            let cell = |v: Option<u32>, best: Option<u32>, f: fn(u32) -> String| {
                let txt = v.map(f).unwrap_or("–".into());
                if v.is_some() && v == best {
                    view! { <td class="num"><span class="best">{txt}</span></td> }.into_any()
                } else {
                    view! { <td class="num">{txt}</td> }.into_any()
                }
            };
            view! {
                <section class="card laps-card">
                    <div class="card-head">
                        <h2>{move || i.t("laps.title")}" · "{format!("#{n} {name}")}</h2>
                        <div class="seg" role="group">
                            {selected.get().into_iter().map(|m| view! {
                                <button class:on=move || rider() == Some(m) on:click=move |_| set_pick.set(Some(m))>{format!("#{m}")}</button>
                            }).collect_view()}
                        </div>
                    </div>
                    <div class="table-scroll">
                    <table class="laps-table">
                        <thead><tr>
                            <th>{move || i.t("td.lap")}</th>
                            <th class="num">"S1"</th><th class="num">"S2"</th><th class="num">"S3"</th><th class="num">"S4"</th>
                            <th class="num">{move || i.t("td.time")}</th><th class="num">{move || i.t("laps.top_speed")}</th>
                        </tr></thead>
                        <tbody>
                            {mine.iter().map(|l| {
                                let lit = l.lap_time_ms.is_some() && l.lap_time_ms == best_lap;
                                view! {
                                    <tr class:best=lit class:pit=l.is_pit || l.is_cancelled>
                                        <td>{l.lap_number}</td>
                                        {(0..4).map(|k| cell(l.sectors_ms[k], best_s[k], fmt_sector)).collect_view()}
                                        {cell(l.lap_time_ms, best_lap, |ms| fmt_lap(Some(ms)))}
                                        <td class="num">{l.top_speed_kmh.map(|v| format!("{v:.0}")).unwrap_or("–".into())}</td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                    </div>
                </section>
            }
        })}
    }
}

/// 2D / isometric switch and quarter-turn rotation for the circuit maps.
#[component]
pub(crate) fn MapTools(
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
) -> impl IntoView {
    let i = use_i18n();
    view! {
        <div class="seg" role="group" aria-label=move || i.t("map.view")>
            <button class:on=move || !map_view.get().iso aria-pressed=move || (!map_view.get().iso).to_string()
                on:click=move |_| move_map(map_view, set_map_view, false, 0)>"2D"</button>
            <button class:on=move || map_view.get().iso aria-pressed=move || map_view.get().iso.to_string()
                on:click=move |_| move_map(map_view, set_map_view, true, 0)>"ISO"</button>
        </div>
        <button class="icon-btn" title=move || i.t("map.rotate") aria-label=move || i.t("map.rotate")
            on:click=move |_| { let iso = map_view.get_untracked().iso; move_map(map_view, set_map_view, iso, 1) }>"⟳"</button>
    }
}

/// Moves every map to `iso`, `turns` quarter turns further, over 0.5 s:
/// each frame redraws the maps with a view in between (`MapView::tween`).
/// At once when the system asks for reduced motion.
fn move_map(map_view: ReadSignal<MapView>, set: WriteSignal<MapView>, iso: bool, turns: u8) {
    const MS: f64 = 500.0;
    let now = map_view.get_untracked();
    let target = MapView {
        iso,
        turn: (now.turn + turns) % 4,
        tween: None,
    };
    let Some(w) = web_sys::window() else { return };
    let reduced = w
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|m| m.matches());
    if reduced || target == now {
        return set.set(target);
    }
    // shortcut: maps drawn after a move skip their draw-in animation (it would restart on every frame)
    if let Some(root) = w.document().and_then(|d| d.document_element()) {
        let _ = root.class_list().add_1("maps-moved");
    }
    let from = now.shown();
    // from the frame shown now, so a click during a move carries on smoothly
    let to = (
        from.0.round() + f64::from(turns),
        if iso { 1.0 } else { 0.0 },
    );
    let t0 = js_sys::Date::now();
    let id = std::rc::Rc::new(std::cell::Cell::new(0));
    let id2 = id.clone();
    use wasm_bindgen::{JsCast, closure::Closure};
    let tick = Closure::<dyn FnMut()>::new(move || {
        let t = ((js_sys::Date::now() - t0) / MS).min(1.0);
        let e = 1.0 - (1.0 - t).powi(3); // ease out
        if t >= 1.0 {
            if let Some(w) = web_sys::window() {
                w.clear_interval_with_handle(id2.get());
            }
            set.set(target);
        } else {
            set.set(MapView {
                tween: Some((from.0 + (to.0 - from.0) * e, from.1 + (to.1 - from.1) * e)),
                ..target
            });
        }
    });
    if let Ok(h) =
        w.set_interval_with_callback_and_timeout_and_arguments_0(tick.as_ref().unchecked_ref(), 16)
    {
        id.set(h);
    }
    tick.forget();
}

/// The "Slider" mark: a knee-slider puck with two wear lines cut out.
#[component]
fn Logo() -> impl IntoView {
    view! {
        <svg viewBox="0 0 64 64" aria-hidden="true">
            <defs>
                <linearGradient id="kd-g" x1="0" y1="1" x2="1" y2="0">
                    <stop offset="0" stop-color="#8b5cf6"/>
                    <stop offset=".55" stop-color="#ff2a3c"/>
                    <stop offset="1" stop-color="#ff7a1a"/>
                </linearGradient>
                <mask id="kd-m">
                    <rect width="64" height="64" fill="#fff"/>
                    <g transform="rotate(-18 32 32)">
                        <path d="M19 30H45M21 38H43" stroke="#000" stroke-width="3.6" stroke-linecap="round"/>
                    </g>
                </mask>
            </defs>
            <g mask="url(#kd-m)">
                <rect x="9" y="17" width="46" height="30" rx="15" transform="rotate(-18 32 32)" fill="url(#kd-g)"/>
            </g>
        </svg>
    }
}

/// Installs the service worker for the browser and the installed PWA (a
/// native shell serves the app itself). The version in its address names
/// its cache: a new release replaces the worker and drops the old cache.
fn register_service_worker() {
    use wasm_bindgen::JsCast;
    let Some(w) = web_sys::window() else { return };
    if js_sys::Reflect::has(&w, &"__TAURI_INTERNALS__".into()).unwrap_or(false)
        || w.location().protocol().ok().as_deref() == Some("file:")
    {
        return;
    }
    let Ok(sw) = js_sys::Reflect::get(&w.navigator(), &"serviceWorker".into()) else {
        return;
    };
    let Some(register) = js_sys::Reflect::get(&sw, &"register".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    let url = format!("/sw.js?v={APP_VERSION}");
    if let Ok(p) = register.call1(&sw, &url.into())
        && let Ok(p) = p.dyn_into::<js_sys::Promise>()
    {
        wasm_bindgen_futures::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(p).await;
        });
    }
}

/// Fills the demo's "My track day" with the synthetic sessions saved next
/// to its page, the first time in this tab.
async fn seed_demo() {
    let Some(s) = store() else { return };
    if s.get_item(trackday_view::STORE_KEY)
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let Ok(res) = gloo_net::http::Request::get("./sessions.json").send().await else {
        return;
    };
    if let Ok(json) = res.text().await
        && res.ok()
    {
        let _ = s.set_item(trackday_view::STORE_KEY, &json);
    }
}

fn main() {
    console_error_panic_hook::set_once();

    if demo() {
        wasm_bindgen_futures::spawn_local(async {
            seed_demo().await;
            leptos::mount::mount_to_body(App);
        });
        return;
    }
    leptos::mount::mount_to_body(App);
    register_service_worker();
}
