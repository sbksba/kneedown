//! Live view: follows /api/live/stream (Server-Sent Events, falls back on
//! polling /api/live) and moves riders along the map between snapshots.
//!
//! Three sources share this page: the public timing feed (laps and gaps
//! only), its simulation, and data pushed by an injector (sector times and,
//! when sent, GPS positions).

use std::time::Duration;

use crate::fmt_lap;
use leptos::{prelude::*, task::spawn_local};
use motogp_core::{
    Lap,
    live::{LiveRiderView, LiveSnapshot},
    replay::SectorBest,
};
use wasm_bindgen::{JsCast, closure::Closure};

use crate::{
    get,
    i18n::use_i18n,
    rider_colour,
    track_view::{MapView, Proj, SessionTrack},
};

const POLL: Duration = Duration::from_secs(2);
const FRAME: Duration = Duration::from_millis(100);

fn now_js() -> f64 {
    js_sys::Date::now()
}

/// Where the rider is now, extrapolated from the snapshot.
fn distance_now(r: &LiveRiderView, server_now: f64, snap_now: u64) -> Option<f64> {
    let d = r.distance?;
    let ahead = r.rate.unwrap_or(0.0) * (server_now - snap_now as f64).max(0.0);
    Some(match r.max_distance {
        Some(m) => (d + ahead).min(m.max(d)),
        None => d + ahead,
    })
}

fn sector_label(k: usize, b: Option<SectorBest>) -> String {
    match b {
        Some(b) => format!(
            "S{} #{} {}",
            k + 1,
            b.rider_number,
            fmt_lap(Some(b.time_ms)).trim_start_matches("0:")
        ),
        None => format!("S{}", k + 1),
    }
}

#[component]
pub fn LiveMap(
    selected: ReadSignal<Vec<u32>>,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
    #[prop(into)] on_toggle: Callback<u32>,
    /// Laps done in the live session, for the lap chart and the stints.
    live_laps: RwSignal<Option<Vec<Lap>>>,
) -> impl IntoView {
    let (state, set_state) = signal(None::<Result<LiveSnapshot, String>>);
    let lap_counts = StoredValue::new(Vec::<(u32, u32)>::new());
    live_laps.set(Some(Vec::new()));
    // server clock - browser clock
    let (offset, set_offset) = signal(0.0f64);
    let (now, set_now) = signal(now_js());
    let (streaming, set_streaming) = signal(false);

    let accept = move |res: Result<LiveSnapshot, String>| {
        if let Ok(s) = &res {
            set_offset.set(s.server_now_ms as f64 - now_js());
            // Fetch the laps only when one ends, not on every snapshot.
            let done: Vec<(u32, u32)> = s.riders.iter().map(|r| (r.number, r.laps)).collect();
            if lap_counts.with_value(|c| *c != done) {
                lap_counts.set_value(done);
                spawn_local(async move {
                    let laps = get::<Vec<Lap>>("/api/live/laps".into()).await;
                    live_laps.set(Some(laps.unwrap_or_default()));
                });
            }
        }
        set_state.set(Some(res));
    };

    // Stream first; polling covers proxies that buffer event streams.
    if let Ok(es) = web_sys::EventSource::new(&crate::api("/api/live/stream")) {
        let on_snap =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
                if let Some(text) = e.data().as_string()
                    && let Ok(s) = serde_json::from_str::<LiveSnapshot>(&text)
                {
                    set_streaming.set(true);
                    accept(Ok(s));
                }
            });
        let _ = es.add_event_listener_with_callback("snapshot", on_snap.as_ref().unchecked_ref());
        let on_err = Closure::<dyn FnMut()>::new(move || set_streaming.set(false));
        es.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        on_snap.forget();
        on_err.forget();
        let es = send_wrapper::SendWrapper::new(es);
        on_cleanup(move || es.close());
    }
    let poll = move || {
        if streaming.get_untracked() {
            return;
        }
        spawn_local(async move {
            let res = get::<LiveSnapshot>("/api/live".into()).await;
            if !streaming.get_untracked() {
                accept(res);
            }
        })
    };
    on_cleanup(move || live_laps.set(None));
    poll();
    for (every, f) in [
        (POLL, Box::new(poll) as Box<dyn Fn()>),
        (FRAME, Box::new(move || set_now.set(now_js()))),
    ] {
        if let Ok(h) = set_interval_with_handle(f, every) {
            on_cleanup(move || h.clear());
        }
    }

    let event = Memo::new(move |_| {
        state
            .get()
            .and_then(|s| s.ok())
            .and_then(|s| s.event_short_name)
    });
    let track = LocalResource::new(move || async move {
        let e = event.get()?;
        get::<SessionTrack>(format!("/api/circuits/{e}")).await.ok()
    });
    let best = Memo::new(move |_| {
        state
            .get()
            .and_then(|s| s.ok())
            .and_then(|s| s.best_sectors)
    });

    let i = use_i18n();
    // The followed rider: the first one picked, else the leader.
    let (follow, set_follow) = signal(None::<u32>);
    let followed = move || {
        let Some(Ok(s)) = state.get() else {
            return None;
        };
        let want = follow.get().or_else(|| selected.get().first().copied());
        want.and_then(|n| s.riders.iter().find(|r| r.number == n).cloned())
            .or_else(|| s.riders.first().cloned())
    };
    let rider_laps = move |n: u32| -> Vec<Lap> {
        live_laps
            .get()
            .unwrap_or_default()
            .into_iter()
            .filter(|l| l.rider_number == n)
            .collect()
    };
    view! {
        {move || match state.get() {
            None => view! { <section class="card live-card"><p class="hint">{i.t("live.connecting")}</p></section> }.into_any(),
            Some(Err(e)) => view! { <section class="card live-card"><p class="error">{i.t("live.unreachable")} {e}</p></section> }.into_any(),
            Some(Ok(s)) if s.riders.is_empty() => view! {
                <section class="card live-card"><p class="hint">
                    {match s.error { Some(e) => format!("{}{e}", i.t("live.feed_error")), None => i.t("live.idle") }}
                </p></section>
            }.into_any(),
            Some(Ok(s)) => {
                let pushed = s.source == "push";
                let source = match s.source.as_str() {
                    "push" => i.t("live.pushed_chip"),
                    "simulated" => i.t("live.simulated_chip"),
                    _ => i.t("live.public_chip"),
                };
                let any_gps = s.riders.iter().any(|r| r.gps);
                let splits = s.splits;
                let snap_ms = s.server_now_ms;
                let names: Vec<(u32, String)> = s.riders.iter().map(|r| (r.number, r.name.clone())).collect();
                view! {
                    <section class="card live-card">
                        <div class="card-head">
                            <span class="live-head"><span class="live-dot"></span>{i.t("live.on")}" · "{i.t("live.following")}" "
                                <span class="pick inline">
                                    <select aria-label=i.t("live.following") on:change=move |ev| set_follow.set(event_target_value(&ev).parse().ok())>
                                        {names.iter().map(|(n, name)| {
                                            let n = *n;
                                            view! { <option value=n selected=move || followed().is_some_and(|r| r.number == n)>{format!("#{n} {name}")}</option> }
                                        }).collect_view()}
                                    </select>
                                </span>
                            </span>
                            <span class="label">{move || followed().map(|r| format!("{} · P{}", i.tf("tdl.lap_n", &[("n", (r.laps + 1).to_string())]), r.pos.map(|p| p.to_string()).unwrap_or("–".into()))).unwrap_or_default()}</span>
                        </div>
                        <div class="live-time">{move || {
                            // the running lap: the share of the lap done times the last lap
                            let r = followed()?;
                            let (Some(last), Some(d)) = (r.last_lap_ms, distance_now(&r, now.get() + offset.get(), snap_ms)) else { return Some("—".to_string()) };
                            Some(fmt_lap(Some((d.fract() * f64::from(last)) as u32)))
                        }}</div>
                        <div class="live-pills">
                            {move || {
                                let r = followed()?;
                                let best = rider_laps(r.number).iter().filter(|l| !l.is_pit && !l.is_cancelled).filter_map(|l| l.lap_time_ms).min()?;
                                let d = i64::from(r.last_lap_ms?) - i64::from(best);
                                Some(view! { <span class="pill" class:good={d <= 0} class:bad={d > 0}>{format!("{}{:.3} {}", if d <= 0 { "−" } else { "+" }, d.unsigned_abs() as f64 / 1000.0, i.t("live.vs_best"))}</span> })
                            }}
                            {move || followed().and_then(|r| r.gap_ms).filter(|g| *g > 0).map(|g| view! {
                                <span class="pill bad">{format!("+{:.3} {}", f64::from(g) / 1000.0, i.t("live.on_p1"))}</span>
                            })}
                            {move || followed().map(|r| view! { <span class="tyres">{crate::tyre_dot(r.front_tyre.clone())}{crate::tyre_dot(r.rear_tyre.clone())}</span> })}
                        </div>
                    </section>
                    <div class="sector-cards">
                        {(0..4).map(|k| view! {
                            {move || {
                                let r = followed();
                                let laps = r.as_ref().map(|r| rider_laps(r.number)).unwrap_or_default();
                                let last = laps.iter().max_by_key(|l| l.lap_number).and_then(|l| l.sectors_ms[k]);
                                let best = laps.iter().filter(|l| !l.is_pit && !l.is_cancelled).filter_map(|l| l.sectors_ms[k]).min();
                                let sp = splits.unwrap_or([0.25, 0.5, 0.75]);
                                let bounds = [0.0, sp[0], sp[1], sp[2], 1.0];
                                let now_k = r.as_ref().and_then(|r| distance_now(r, now.get_untracked() + offset.get_untracked(), snap_ms))
                                    .map(|d| d.fract()).map(|f| (0..4).find(|&j| f >= bounds[j] && f < bounds[j + 1]).unwrap_or(0));
                                let delta = last.zip(best).filter(|(l, b)| l != b || laps.len() > 1).map(|(l, b)| i64::from(l) - i64::from(b));
                                view! {
                                    <div class="card sector-card" class:now={now_k == Some(k)}>
                                        <span class="label"><i class=format!("sdot s{}", k + 1)></i>{format!("S{}", k + 1)}</span>
                                        <b>{last.map(crate::fmt_sector).unwrap_or("—".into())}</b>
                                        {if now_k == Some(k) {
                                            view! { <small>{i.t("live.in_progress")}</small> }.into_any()
                                        } else {
                                            match delta {
                                                Some(d) => view! { <small class:good-text={d <= 0} class:bad-text={d > 0}>{format!("{}{:.3}", if d <= 0 { "−" } else { "+" }, d.unsigned_abs() as f64 / 1000.0)}</small> }.into_any(),
                                                None => view! { <small></small> }.into_any(),
                                            }
                                        }}
                                    </div>
                                }
                            }}
                        }).collect_view()}
                    </div>
                    <section class="card info-card">
                        <p class="hint">
                            {if pushed && any_gps { i.t("live.hint_gps") } else if pushed { i.t("live.hint_push") } else { i.t("live.hint_public") }}
                        </p>
                        <div class="chips">
                            <span class="chip good">{format!("● {source}")}</span>
                            <span class="chip">{move || i.tf("live.updated", &[("s", (((now.get() + offset.get()) - snap_ms as f64) / 1000.0).max(0.0).round().to_string())])}</span>
                        </div>
                    </section>
                    <section class="card map-card">
                        <div class="card-head">
                            <span class="label">{format!("{} · {}", s.event_short_name.clone().unwrap_or_default(), s.session_name.clone().unwrap_or_default())}</span>
                            <div class="map-tools"><crate::MapTools map_view=map_view set_map_view=set_map_view/></div>
                        </div>
                        <div class="map-wrap">
                            {move || match track.get().flatten() {
                                None => view! { <p class="hint">"No circuit layout for this event yet."</p> }.into_any(),
                                Some(t) => {
                                    let tr = t.track.clone();
                                    let proj = Proj::new(&tr, map_view.get());
                                    let (vb, scale) = proj.frame(&tr);
                                    let splits = state.get_untracked().and_then(|s| s.ok()).and_then(|s| s.splits).unwrap_or(t.splits);
                                    let bounds = [0.0, splits[0], splits[1], splits[2], 1.0];
                                    let sectors: Vec<(usize, String, (f64, f64))> = (0..4).map(|k| {
                                        (k, proj.d(&tr.slice(bounds[k], bounds[k + 1])), proj.pt(tr.point_at((bounds[k] + bounds[k + 1]) / 2.0)))
                                    }).collect();
                                    let lines: Vec<(usize, (f64, f64))> = (0..4).map(|k| (k, proj.pt(tr.point_at(bounds[k])))).collect();
                                    view! {
                                        <svg viewBox=vb class="map" class:iso=proj.is_iso() role="img" aria-label=i.t("map.aria_live")>
                                            <defs>
                        <filter id="glow-live" x="-20%" y="-20%" width="140%" height="140%">
                            <feGaussianBlur in="SourceGraphic" stdDeviation=format!("{:.1}", 4.0 * scale) result="b"/>
                            <feMerge><feMergeNode in="b"/><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
                        </filter>
                    </defs>
                                            {proj.plinth(&tr, scale)}
                                            <path d=proj.d(&tr.points) class="track-base" stroke-width=format!("{:.1}", 22.0 * scale)/>
                                            {sectors.into_iter().map(|(k, d, mid)| view! {
                                                <path d=d.clone() class="sector-glow" filter="url(#glow-live)" stroke-width=format!("{:.1}", 9.0 * scale)
                                                    stroke=move || best.get().and_then(|b| b[k]).map(|b| rider_colour(b.rider_number).to_string()).unwrap_or_else(|| "var(--track)".into())/>
                                                <path d=d class="sector" stroke-width=format!("{:.1}", 4.0 * scale)
                                                    stroke=move || best.get().and_then(|b| b[k]).map(|b| rider_colour(b.rider_number).to_string()).unwrap_or_else(|| "var(--track)".into())/>
                                                {pushed.then(|| view! {
                                                    <text x=mid.0 y=-mid.1 class="sector-label" font-size=format!("{:.0}", 22.0 * scale)
                                                        dy=format!("{:.0}", -16.0 * scale) text-anchor="middle">
                                                        {move || sector_label(k, best.get().and_then(|b| b[k]))}
                                                    </text>
                                                })}
                                            }).collect_view()}
                                            {lines.into_iter().map(|(k, p)| view! {
                                                <circle cx=p.0 cy=-p.1 r=format!("{:.1}", if k == 0 { 7.0 } else { 4.5 } * scale)
                                                    class=if k == 0 { "finish" } else { "sector-line" }/>
                                            }).collect_view()}
                                            {move || {
                                                let sel = selected.get();
                                                let Some(Ok(s)) = state.get() else { return Vec::new() };
                                                let server_now = now.get() + offset.get();
                                                let mut riders: Vec<(u32, String, bool, f64)> = s.riders.iter()
                                                    .filter_map(|r| Some((r.number, r.name.clone(), r.gps, distance_now(r, server_now, s.server_now_ms)?)))
                                                    .collect();
                                                riders.reverse(); // leader drawn last, on top
                                                riders.into_iter().map(|(n, name, gps, d)| {
                                                    let p = proj.pt(tr.point_at(d.fract()));
                                                    let slot = sel.iter().position(|x| *x == n);
                                                    view! {
                                                        <g class="rider" on:click=move |_| on_toggle.run(n)>
                                                            <circle cx=p.0 cy=-p.1 r=if slot.is_some() { 11.0 } else { 7.0 } * scale fill=rider_colour(n)/>
                                                            {slot.is_some().then(|| view! {
                                                                <text x=p.0 y=-p.1 dy=format!("{:.1}", 4.5 * scale) text-anchor="middle"
                                                                    font-size=format!("{:.0}", 12.0 * scale) class="rider-num">{n}</text>
                                                            })}
                                                            <title>{format!("#{n} {name} · {}", if gps { "GPS".to_string() } else { i.t("live.est") })}</title>
                                                        </g>
                                                    }
                                                }).collect_view().into_iter().collect::<Vec<_>>()
                                            }}
                                        </svg>
                                    }.into_any()
                                }
                            }}
                        </div>
                    </section>
                    <section class="card order-card">
                        <div class="card-head">
                            <h2>{i.t("live.order")}</h2>
                            <span class="label">{i.t("live.tyres")}</span>
                        </div>
                        <ol class="order">
                            {s.riders.iter().enumerate().map(|(k, r)| {
                                let n = r.number;
                                let gap = if k == 0 { i.t("replay.leader") } else { r.gap_ms.map(|g| format!("+{:.3}", g as f64 / 1000.0)).unwrap_or("–".into()) };
                                view! {
                                    <li on:click=move |_| on_toggle.run(n) class:sel=move || selected.get().contains(&n)>
                                        {crate::rider_dot(n)}
                                        <span class="name">{format!("#{n} {}", r.name)}{r.on_pit.then(|| i.t("live.pit"))}</span>
                                        <span class="tyres">{crate::tyre_dot(r.front_tyre.clone())}{crate::tyre_dot(r.rear_tyre.clone())}</span>
                                        <span class="gap">{gap}</span>
                                    </li>
                                }
                            }).collect_view()}
                        </ol>
                    </section>
                }.into_any()
            }
        }}
    }
}
