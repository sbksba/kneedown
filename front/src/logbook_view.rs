//! The session logbook on screen: tyres, pressures, setup and feeling,
//! saved with the session on this device.

use leptos::prelude::*;
use motogp_core::{
    logbook::{Logbook, last_logbook, sessions_on_set},
    trackday::StoredSession,
};

use crate::i18n::{I18n, use_i18n};

/// Reads "2,1" as well as "2.1".
fn num<T: std::str::FromStr>(s: &str) -> Option<T> {
    s.trim().replace(',', ".").parse().ok()
}

fn show<T: ToString>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

fn ordinal(i: I18n, n: u32) -> String {
    i.tf("lb.nth_session", &[("n", n.to_string())])
}

/// The logbook as `(label, value)` lines, for the PDF report.
pub(crate) fn logbook_lines(i: I18n, lb: &Logbook, on_set: Option<u32>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let t = &lb.tyres;
    let bar = |v: Option<f32>| v.map(|x| format!("{x:.2} bar"));
    let pair = |cold: Option<f32>, hot: Option<f32>| {
        let parts: Vec<String> = [
            bar(cold).map(|v| i.tf("lb.cold_v", &[("v", v)])),
            bar(hot).map(|v| i.tf("lb.hot_v", &[("v", v)])),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    };
    if !t.set.trim().is_empty() {
        let mut v = t.set.trim().to_string();
        if let Some(n) = on_set {
            v = format!("{v} · {}", ordinal(i, n));
        }
        out.push((i.t("lb.set"), v));
    }
    if let Some(v) = pair(t.front_cold_bar, t.front_hot_bar) {
        out.push((i.t("lb.front"), v));
    }
    if let Some(v) = pair(t.rear_cold_bar, t.rear_hot_bar) {
        out.push((i.t("lb.rear"), v));
    }
    if t.warmers {
        out.push((
            i.t("lb.warmers"),
            t.warmer_c
                .map(|c| format!("{c:.0} °C"))
                .unwrap_or_else(|| i.t("lb.yes")),
        ));
    }
    let s = &lb.setup;
    let clicks = |pre: Option<f32>, comp: Option<i32>, reb: Option<i32>, extra: Option<String>| {
        let parts: Vec<String> = [
            pre.map(|v| i.tf("lb.preload_v", &[("v", v.to_string())])),
            comp.map(|v| i.tf("lb.comp_v", &[("v", v.to_string())])),
            reb.map(|v| i.tf("lb.reb_v", &[("v", v.to_string())])),
            extra,
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    };
    let height = s
        .fork_height_mm
        .map(|v| i.tf("lb.height_v", &[("v", v.to_string())]));
    if let Some(v) = clicks(s.fork_preload, s.fork_compression, s.fork_rebound, height) {
        out.push((i.t("lb.fork"), v));
    }
    if let Some(v) = clicks(s.shock_preload, s.shock_compression, s.shock_rebound, None) {
        out.push((i.t("lb.shock"), v));
    }
    if !s.final_drive.trim().is_empty() {
        out.push((i.t("lb.final_drive"), s.final_drive.trim().to_string()));
    }
    if let Some(f) = lb.feeling {
        out.push((i.t("lb.feeling"), format!("{f}/5")));
    }
    if !lb.notes.trim().is_empty() {
        out.push((i.t("lb.notes"), lb.notes.trim().to_string()));
    }
    out
}

#[component]
pub fn LogbookCard(
    session: StoredSession,
    /// Every session on the device: tyre set count and "copy last time".
    all: Vec<StoredSession>,
    #[prop(into)] on_change: Callback<Logbook>,
) -> impl IntoView {
    let i = use_i18n();
    let lb = RwSignal::new(session.logbook.clone().unwrap_or_default());
    let last = last_logbook(&all, &session);
    let has_last = last.is_some();
    let (copied, set_copied) = signal(false);
    let save = move |f: &dyn Fn(&mut Logbook)| {
        lb.update(|l| f(l));
        on_change.run(lb.get_untracked());
    };
    // the set count follows the name typed here
    let on_set = {
        let all = all.clone();
        let session = session.clone();
        move || {
            let mut s = session.clone();
            s.logbook = Some(lb.get());
            sessions_on_set(&all, &s)
        }
    };
    let set_info = move || {
        let n = on_set()?;
        let life = lb.with(|l| l.tyres.life_sessions);
        let worn = life.is_some_and(|max| n > max);
        Some(view! {
            <span class:warn=worn>{move || if worn { i.tf("lb.worn", &[("n", n.to_string())]) } else { ordinal(i, n) }}</span>
        })
    };

    // one text field bound to a part of the logbook
    macro_rules! field {
        ($label:expr, $class:expr, $mode:expr, $get:expr, $set:expr) => {
            view! {
                <label class=concat!("field ", $class)>{move || i.t($label)}
                    <input type="text" inputmode=$mode prop:value=move || lb.with($get)
                        on:change=move |e| { let v = event_target_value(&e); save(&|l| ($set)(l, &v)); }/>
                </label>
            }
        };
    }

    view! {
        <section class="card logbook">
            <div class="card-head">
                <h2>{move || i.t("lb.title")}</h2>
                <div class="map-tools">
                    {has_last.then(|| view! {
                        <button class="ghost" title=move || i.t("lb.copy_hint")
                            on:click={let last = last.clone(); move |_| { if let Some(l) = last.clone() { lb.set(l); on_change.run(lb.get_untracked()); set_copied.set(true); } }}>
                            {move || if copied.get() { i.t("lb.copied") } else { i.t("lb.copy") }}
                        </button>
                    })}
                </div>
            </div>

            <h3 class="label">{move || i.t("lb.tyres")}</h3>
            <div class="grid-2">
                {field!("lb.set", "", "text", |l: &Logbook| l.tyres.set.clone(), |l: &mut Logbook, v: &str| l.tyres.set = v.trim().to_string())}
                {field!("lb.life", "", "numeric", |l: &Logbook| show(l.tyres.life_sessions), |l: &mut Logbook, v: &str| l.tyres.life_sessions = num(v))}
            </div>
            <p class="hint small">{set_info}</p>
            <div class="grid-2">
                {field!("lb.front_cold", "", "decimal", |l: &Logbook| show(l.tyres.front_cold_bar), |l: &mut Logbook, v: &str| l.tyres.front_cold_bar = num(v))}
                {field!("lb.front_hot", "", "decimal", |l: &Logbook| show(l.tyres.front_hot_bar), |l: &mut Logbook, v: &str| l.tyres.front_hot_bar = num(v))}
                {field!("lb.rear_cold", "", "decimal", |l: &Logbook| show(l.tyres.rear_cold_bar), |l: &mut Logbook, v: &str| l.tyres.rear_cold_bar = num(v))}
                {field!("lb.rear_hot", "", "decimal", |l: &Logbook| show(l.tyres.rear_hot_bar), |l: &mut Logbook, v: &str| l.tyres.rear_hot_bar = num(v))}
            </div>
            <div class="grid-2">
                <label class="label inline">
                    <input type="checkbox" prop:checked=move || lb.with(|l| l.tyres.warmers)
                        on:change=move |e| { let on = event_target_checked(&e); save(&|l| l.tyres.warmers = on); }/>
                    {move || i.t("lb.warmers")}
                </label>
                {move || lb.with(|l| l.tyres.warmers).then(|| field!("lb.warmer_c", "", "decimal", |l: &Logbook| show(l.tyres.warmer_c), |l: &mut Logbook, v: &str| l.tyres.warmer_c = num(v)))}
            </div>

            <h3 class="label">{move || i.t("lb.setup")}</h3>
            <p class="hint small">{move || i.t("lb.clicks_hint")}</p>
            <div class="grid-2 setup-grid">
                {field!("lb.fork_preload", "", "decimal", |l: &Logbook| show(l.setup.fork_preload), |l: &mut Logbook, v: &str| l.setup.fork_preload = num(v))}
                {field!("lb.fork_comp", "", "numeric", |l: &Logbook| show(l.setup.fork_compression), |l: &mut Logbook, v: &str| l.setup.fork_compression = num(v))}
                {field!("lb.fork_reb", "", "numeric", |l: &Logbook| show(l.setup.fork_rebound), |l: &mut Logbook, v: &str| l.setup.fork_rebound = num(v))}
                {field!("lb.fork_height", "", "decimal", |l: &Logbook| show(l.setup.fork_height_mm), |l: &mut Logbook, v: &str| l.setup.fork_height_mm = num(v))}
                {field!("lb.shock_preload", "", "decimal", |l: &Logbook| show(l.setup.shock_preload), |l: &mut Logbook, v: &str| l.setup.shock_preload = num(v))}
                {field!("lb.shock_comp", "", "numeric", |l: &Logbook| show(l.setup.shock_compression), |l: &mut Logbook, v: &str| l.setup.shock_compression = num(v))}
                {field!("lb.shock_reb", "", "numeric", |l: &Logbook| show(l.setup.shock_rebound), |l: &mut Logbook, v: &str| l.setup.shock_rebound = num(v))}
                {field!("lb.final_drive", "", "text", |l: &Logbook| l.setup.final_drive.clone(), |l: &mut Logbook, v: &str| l.setup.final_drive = v.trim().to_string())}
            </div>

            <h3 class="label">{move || i.t("lb.feeling")}</h3>
            <div class="feeling" role="radiogroup" aria-label=move || i.t("lb.feeling")>
                {(1..=5u8).map(|n| view! {
                    <button class="ghost" class:on=move || lb.with(|l| l.feeling == Some(n)) role="radio"
                        aria-checked=move || lb.with(|l| l.feeling == Some(n)).to_string()
                        title=move || i.t(&format!("lb.feel{n}"))
                        on:click=move |_| save(&|l| l.feeling = if l.feeling == Some(n) { None } else { Some(n) })>{n}</button>
                }).collect_view()}
                <span class="label">{move || lb.with(|l| l.feeling).map(|n| i.t(&format!("lb.feel{n}"))).unwrap_or_default()}</span>
            </div>
            <label class="field">{move || i.t("lb.notes")}
                <textarea rows="3" placeholder=move || i.t("lb.notes_ph") prop:value=move || lb.with(|l| l.notes.clone())
                    on:change=move |e| { let v = event_target_value(&e); save(&|l| l.notes = v.clone()); }></textarea>
            </label>
            <p class="hint small">{move || i.t("lb.saved_hint")}</p>
        </section>
    }
}
