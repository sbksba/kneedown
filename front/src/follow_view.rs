//! A read-only page for someone close to the rider (`/?follow=<room>`):
//! is the rider on track, stopped, or silent, and where. It reads the same
//! pit room as the pits, every 3 seconds, with plain words instead of
//! timing screens. It is a help, not a safety system.

use crate::fmt_lap;
use leptos::{prelude::*, task::spawn_local};
use motogp_core::{pit::PitUpdate, trackday_live::LiveStatus};

use crate::{
    i18n::use_i18n,
    pit_view::every,
    track_view::MapView,
    trackday_live_view::{LiveMap, MapShape},
};

/// No update for this long: say so.
const SILENT_MS: f64 = 30_000.0;
/// Under this speed the rider counts as stopped.
const STOPPED_KMH: f64 = 5.0;

#[component]
pub fn FollowView(room: String, map_view: ReadSignal<MapView>) -> impl IntoView {
    let i = use_i18n();
    let (update, set_update) = signal(None::<PitUpdate>);
    let (status, set_status) = signal(None::<LiveStatus>);
    let (map, set_map) = signal(None::<MapShape>);
    let (gone, set_gone) = signal(false);
    let (now, set_now) = signal(js_sys::Date::now());
    // local clock of the last new update, and since when the rider is stopped
    let (fresh_at, set_fresh_at) = signal(js_sys::Date::now());
    let (stopped_at, set_stopped_at) = signal(None::<f64>);

    every(3_000, move || {
        set_now.set(js_sys::Date::now());
        if gone.get_untracked() {
            return;
        }
        let room = room.clone();
        spawn_local(async move {
            let res = gloo_net::http::Request::get(&crate::api(&format!("/api/pit/{room}")))
                .send()
                .await;
            let Ok(r) = res else { return };
            if r.status() == 404 {
                return set_gone.set(true);
            }
            let Ok(Some(mut u)) = r.json::<Option<PitUpdate>>().await else {
                return;
            };
            if let Some(l) = u.layout.take() {
                set_map.set(Some((l, true)));
            }
            let t = js_sys::Date::now();
            if update.with_untracked(|o| o.as_ref().map(|o| o.received_ms)) != Some(u.received_ms) {
                set_fresh_at.set(t);
            }
            let slow = u.status.speed_kmh.is_some_and(|v| v < STOPPED_KMH);
            match (slow, stopped_at.get_untracked()) {
                (true, None) => set_stopped_at.set(Some(t)),
                (false, Some(_)) => set_stopped_at.set(None),
                _ => {}
            }
            if u.ended {
                set_gone.set(true);
            }
            set_status.set(Some(u.status.clone()));
            set_update.set(Some(u));
        });
    });

    // (text, css class) of the one line that matters
    let state = move || -> (String, &'static str) {
        let ended = update.with(|u| u.as_ref().is_some_and(|u| u.ended));
        if ended {
            return (i.t("follow.ended"), "");
        }
        if gone.get() {
            return (i.t("follow.gone"), "");
        }
        if update.with(Option::is_none) {
            return (i.t("follow.waiting"), "");
        }
        let silent = now.get() - fresh_at.get();
        if silent > SILENT_MS {
            let s = format!("{:.0}", silent / 1000.0);
            return (i.tf("follow.silent", &[("s", s)]), "warn");
        }
        match stopped_at.get() {
            Some(t) if now.get() - t > 10_000.0 => {
                let m = format!("{:.0}", ((now.get() - t) / 60_000.0).max(1.0));
                (i.tf("follow.stopped", &[("m", m)]), "warn")
            }
            _ => (i.t("follow.riding"), "riding"),
        }
    };

    let riding = move || state().1 == "riding";
    let st = move || update.with(|u| u.as_ref().map(|u| u.status.clone()));
    view! {
        <section class="card live-td follow">
            <div class="run-top">
                <h1>{move || update.get().map(|u| u.rider).unwrap_or_else(|| i.t("follow.title"))}</h1>
                <span class="chip">{move || i.t("follow.chip")}</span>
            </div>
            {move || if riding() {
                view! {
                    <p class="follow-state riding"><span class="live-dot"></span>{move || {
                        let lap = st().map(|s| s.lap).unwrap_or(0);
                        format!("{} · {}", state().0, i.tf("tdl.lap_n", &[("n", lap.to_string())]).to_lowercase())
                    }}</p>
                    <div class="live-time">{move || { let t = fmt_lap(st().and_then(|s| s.lap_ms)); if t.contains('.') { t[..t.len() - 2].to_string() } else { t } }}</div>
                    {move || st().and_then(|s| s.delta_ms).map(|d| view! {
                        <span class="pill" class:good={d < 0} class:bad={d >= 0}>{crate::trackday_live_view::fmt_delta(d)}</span>
                    })}
                }.into_any()
            } else {
                view! {
                    <div class=move || format!("follow-state state-box {}", state().1)>
                        <b>{move || state().0}</b>
                        {move || update.get().map(|u| {
                            let laps = u.laps.iter().filter(|l| !l.is_pit && !l.is_cancelled).count();
                            let best = fmt_lap(u.status.best_ms);
                            view! { <small>{i.tf("follow.laps", &[("n", laps.to_string()), ("best", best)])}</small> }
                        })}
                    </div>
                }.into_any()
            }}
            <LiveMap map=map status=status map_view=map_view/>
            <dl class="rows">
                <div><dt>{move || i.t("tdl.last")}</dt><dd>{move || fmt_lap(st().and_then(|s| s.last_ms))}</dd></div>
                <div><dt>{move || i.t("td.best")}</dt><dd>{move || fmt_lap(st().and_then(|s| s.best_ms))}</dd></div>
                <div><dt>{move || i.t("follow.updated")}</dt><dd>{move || i.tf("follow.ago", &[("s", format!("{:.0}", ((now.get() - fresh_at.get()) / 1000.0).max(0.0)))])}</dd></div>
            </dl>
            <p class="hint small">{move || i.t("follow.note")}</p>
        </section>
    }
}
