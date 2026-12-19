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
/// What the live card shows. The page is built again only when this
/// changes, not on every snapshot: the numbers inside update in place.
#[derive(Clone, PartialEq)]
enum Phase {
    Connecting,
    Error(String),
    Idle(Option<String>),
    Live,
}

/// Reads one value of the last good snapshot.
fn snap_of<T>(
    state: ReadSignal<Option<Result<LiveSnapshot, String>>>,
    f: impl FnOnce(&LiveSnapshot) -> T,
) -> Option<T> {
    state.with(|s| s.as_ref().and_then(|s| s.as_ref().ok()).map(f))
}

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
    // The followed rider: the one chosen in the card, else the leader (P1).
    let (follow, set_follow) = signal(None::<u32>);
    let followed = move || {
        snap_of(state, |s| {
            follow
                .get()
                .and_then(|n| s.riders.iter().find(|r| r.number == n).cloned())
                .or_else(|| s.riders.first().cloned())
        })
        .flatten()
    };
    let phase = Memo::new(move |_| match state.get() {
        None => Phase::Connecting,
        Some(Err(e)) => Phase::Error(e),
        Some(Ok(s)) if s.riders.is_empty() => Phase::Idle(s.error),
        Some(Ok(_)) => Phase::Live,
    });
    let snap_ms = move || snap_of(state, |s| s.server_now_ms).unwrap_or(0);
    let pushed = Memo::new(move |_| snap_of(state, |s| s.source == "push").unwrap_or(false));
    let source = Memo::new(move |_| {
        snap_of(state, |s| {
            (s.source.clone(), s.riders.iter().any(|r| r.gps))
        })
        .unwrap_or_default()
    });
    let splits = Memo::new(move |_| snap_of(state, |s| s.splits).flatten());
    let names = Memo::new(move |_| {
        snap_of(state, |s| {
            s.riders
                .iter()
                .map(|r| (r.number, r.name.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
    });
    let title = Memo::new(move |_| {
        snap_of(state, |s| {
            format!(
                "{} · {}",
                s.event_short_name.clone().unwrap_or_default(),
                s.session_name.clone().unwrap_or_default()
            )
        })
        .unwrap_or_default()
    });
    let rider_laps = move |n: u32| -> Vec<Lap> {
        live_laps
            .get()
            .unwrap_or_default()
            .into_iter()
            .filter(|l| l.rider_number == n)
            .collect()
    };
    view! {
        {move || match phase.get() {
            Phase::Connecting => view! { <section class="card live-card"><p class="hint">{i.t("live.connecting")}</p></section> }.into_any(),
            Phase::Error(e) => view! { <section class="card live-card"><p class="error">{i.t("live.unreachable")} {e}</p></section> }.into_any(),
            Phase::Idle(error) => view! {
                <section class="card live-card"><p class="hint">
                    {match error { Some(e) => format!("{}{e}", i.t("live.feed_error")), None => i.t("live.idle") }}
                </p></section>
            }.into_any(),
            Phase::Live => {
                view! {
                    <section class="card live-card">
                        <div class="card-head">
                            <span class="live-head"><span class="live-dot"></span>{i.t("live.on")}" · "{i.t("live.following")}" "
                                <span class="pick inline">
                                    <select aria-label=i.t("live.following") on:change=move |ev| set_follow.set(event_target_value(&ev).parse().ok())>
                                        <option value="" selected=move || follow.get().is_none()>{move || i.t("live.first")}</option>
                                        {move || names.get().into_iter().map(|(n, name)| {
                                            view! { <option value=n selected=move || follow.get() == Some(n)>{format!("#{n} {name}")}</option> }
                                        }).collect_view()}
                                    </select>
                                </span>
                            </span>
                            <span class="label">{move || followed().map(|r| format!("{} · P{}", i.tf("tdl.lap_n", &[("n", (r.laps + 1).to_string())]), r.pos.map(|p| p.to_string()).unwrap_or("–".into()))).unwrap_or_default()}</span>
                        </div>
                        <div class="live-time">{move || {
                            // the running lap: the share of the lap done times the last lap
                            let r = followed()?;
                            let (Some(last), Some(d)) = (r.last_lap_ms, distance_now(&r, now.get() + offset.get(), snap_ms())) else { return Some("—".to_string()) };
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
                        {(0..4).map(|k| {
                            // last lap sector, its gap to the rider's best, and whether the rider is in it now
                            let sector = Memo::new(move |_| {
                                let laps = followed().map(|r| rider_laps(r.number)).unwrap_or_default();
                                let last = laps.iter().max_by_key(|l| l.lap_number).and_then(|l| l.sectors_ms[k]);
                                let best = laps.iter().filter(|l| !l.is_pit && !l.is_cancelled).filter_map(|l| l.sectors_ms[k]).min();
                                let delta = last.zip(best).filter(|(l, b)| l != b || laps.len() > 1).map(|(l, b)| i64::from(l) - i64::from(b));
                                (last, delta)
                            });
                            let is_now = Memo::new(move |_| {
                                let sp = splits.get().unwrap_or([0.25, 0.5, 0.75]);
                                let bounds = [0.0, sp[0], sp[1], sp[2], 1.0];
                                followed().and_then(|r| distance_now(&r, now.get() + offset.get(), snap_ms()))
                                    .map(|d| d.fract())
                                    .and_then(|f| (0..4).find(|&j| f >= bounds[j] && f < bounds[j + 1]))
                                    == Some(k)
                            });
                            let delta = move || sector.get().1.filter(|_| !is_now.get());
                            view! {
                                <div class="card sector-card" class:now=is_now>
                                    <span class="label"><i class=format!("sdot s{}", k + 1)></i>{format!("S{}", k + 1)}</span>
                                    <b>{move || sector.get().0.map(crate::fmt_sector).unwrap_or("—".into())}</b>
                                    <small class:good-text=move || delta().is_some_and(|d| d <= 0) class:bad-text=move || delta().is_some_and(|d| d > 0)>{move || {
                                        if is_now.get() {
                                            i.t("live.in_progress")
                                        } else {
                                            delta().map(|d| format!("{}{:.3}", if d <= 0 { "−" } else { "+" }, d.unsigned_abs() as f64 / 1000.0)).unwrap_or_default()
                                        }
                                    }}</small>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                    <section class="card info-card">
                        <p class="hint">
                            {move || { let gps = source.get().1; if pushed.get() && gps { i.t("live.hint_gps") } else if pushed.get() { i.t("live.hint_push") } else { i.t("live.hint_public") } }}
                        </p>
                        <div class="chips">
                            <span class="chip good">{move || format!("● {}", match source.get().0.as_str() {
                                "push" => i.t("live.pushed_chip"),
                                "simulated" => i.t("live.simulated_chip"),
                                _ => i.t("live.public_chip"),
                            })}</span>
                            <span class="chip">{move || i.tf("live.updated", &[("s", (((now.get() + offset.get()) - snap_ms() as f64) / 1000.0).max(0.0).round().to_string())])}</span>
                        </div>
                    </section>
                    <section class="card map-card">
                        <div class="card-head">
                            <span class="label">{move || title.get()}</span>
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
                                                {pushed.get().then(|| view! {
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
                            {move || snap_of(state, |s| s.riders.clone()).unwrap_or_default().into_iter().enumerate().map(|(k, r)| {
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
