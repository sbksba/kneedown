//! The session logbook on screen: tyres, pressures, setup and feeling,
//! saved with the session on this device.

use leptos::{prelude::*, task::spawn_local};
use motogp_core::{
    logbook::{Logbook, last_logbook, sessions_on_set},
    trackday::StoredSession,
    weather::{DAYTIME_UTC, Weather, compass, from_open_meteo, request_url, sky},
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

/// One line for the weather: "14 °C (12–16) · wind 18 km/h W, gusts 32 ·
/// rain 0.0 mm · cloudy".
pub(crate) fn weather_line(i: I18n, w: &Weather) -> String {
    let mut parts = Vec::new();
    if let Some(t) = w.air_c {
        let range = match (w.air_min_c, w.air_max_c) {
            (Some(a), Some(b)) if (b - a) >= 1.0 => format!(" ({a:.0}–{b:.0})"),
            _ => String::new(),
        };
        parts.push(format!("{t:.0} °C{range}"));
    }
    if let Some(v) = w.wind_kmh {
        let from = w
            .wind_from_deg
            .map(|d| format!(" {}", i.t(&format!("wx.dir.{}", compass(d)))))
            .unwrap_or_default();
        let gust = w
            .gust_kmh
            .map(|g| i.tf("wx.gusts", &[("v", format!("{g:.0}"))]))
            .unwrap_or_default();
        parts.push(i.tf(
            "wx.wind",
            &[("v", format!("{v:.0}")), ("from", from), ("gust", gust)],
        ));
    }
    if let Some(r) = w.rain_mm {
        parts.push(i.tf("wx.rain", &[("v", format!("{r:.1}"))]));
    }
    // the sky, unless it only repeats the rain already given
    if let Some(c) = w.code {
        let s = sky(c);
        if !(matches!(s, "rain" | "drizzle") && w.rain_mm.is_some_and(|r| r > 0.0)) {
            parts.push(i.t(&format!("wx.sky.{s}")));
        }
    }
    parts.join(" · ")
}

/// Where the session was ridden: the finish line, else the trace.
fn position(s: &StoredSession) -> Option<(f64, f64)> {
    s.finish.or_else(|| s.layout.first().copied())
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
    if let Some(w) = &lb.weather {
        out.push((
            i.t("wx.title"),
            format!("{} ({})", weather_line(i, w), i.t("wx.credit")),
        ));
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

    // weather: fetched once by itself when allowed, or on demand
    let (wx_state, set_wx_state) = signal(None::<Result<(), String>>);
    let place = position(&session);
    let date = session.date.clone();
    let hours = session.utc_hours.unwrap_or(DAYTIME_UTC);
    let url = place
        .zip(date.clone())
        .and_then(|((lon, lat), d)| request_url(lon, lat, &d, &crate::trackday_live_view::today()));
    let fetch_url = url.clone();
    let fetch = move || {
        let Some(url) = fetch_url.clone() else { return };
        set_wx_state.set(Some(Ok(())));
        spawn_local(async move {
            let res = match gloo_net::http::Request::get(&url).send().await {
                Ok(r) if r.ok() => r.text().await.map_err(|e| e.to_string()),
                Ok(r) => Err(format!("HTTP {}", r.status())),
                Err(e) => Err(e.to_string()),
            }
            .and_then(|text| from_open_meteo(&text, hours));
            match res {
                Ok(w) => {
                    save(&|l| l.weather = Some(w.clone()));
                    set_wx_state.set(None);
                }
                Err(e) => set_wx_state.set(Some(Err(i.tf("wx.error", &[("e", e)])))),
            }
        });
    };
    if url.is_some()
        && lb.with_untracked(|l| l.weather.is_none())
        && crate::profile_view::weather_auto()
    {
        fetch();
    }
    let why_not = if place.is_none() {
        Some("wx.no_gps")
    } else if date.is_none() {
        Some("wx.no_date")
    } else if url.is_none() {
        Some("wx.future")
    } else {
        None
    };
    let has_url = url.is_some();
    let hours_known = session.utc_hours.is_some();

    // one text field bound to a part of the logbook
    macro_rules! field {
        ($label:expr, $ph:expr, $mode:expr, $get:expr, $set:expr) => {
            view! {
                <label class="field">{move || i.t($label)}
                    <input type="text" inputmode=$mode placeholder=move || i.t($ph) prop:value=move || lb.with($get)
                        on:change=move |e| { let v = event_target_value(&e); save(&|l| ($set)(l, &v)); }/>
                </label>
            }
        };
    }

    let (editing, set_editing) = signal(false);
    let n = |v: Option<String>| v.unwrap_or_else(|| "–".into());
    let feel_bars = move || {
        let f = lb.with(|l| l.feeling).unwrap_or(0);
        (1..=5u8)
            .map(|k| view! { <i class:on={k <= f}></i> })
            .collect_view()
    };
    view! {
        <section class="card logbook">
            <div class="card-head">
                <h2>{move || i.t("lb.title")}</h2>
                <div class="map-tools">
                    {has_last.then(|| view! {
                        <button class="ghost" class:hidden=move || !editing.get() title=move || i.t("lb.copy_hint")
                            on:click={let last = last.clone(); move |_| { if let Some(l) = last.clone() { lb.set(l); on_change.run(lb.get_untracked()); set_copied.set(true); } }}>
                            {move || if copied.get() { i.t("lb.copied") } else { i.t("lb.copy") }}
                        </button>
                    })}
                    <button class=move || if editing.get() { "primary" } else { "ghost" } on:click=move |_| set_editing.update(|e| *e = !*e)>
                        {move || if editing.get() { i.t("lb.save") } else { i.t("lb.edit") }}
                    </button>
                </div>
            </div>
            <div class="lb-summary" class:hidden=move || editing.get()>
                <div>
                    <span class="label">{move || i.t("lb.tyres")}</span>
                    <p>{move || lb.with(|l| i.tf("lb.sum_tyres", &[
                        ("fc", n(l.tyres.front_cold_bar.map(|v| v.to_string()))), ("fh", n(l.tyres.front_hot_bar.map(|v| v.to_string()))),
                        ("rc", n(l.tyres.rear_cold_bar.map(|v| v.to_string()))), ("rh", n(l.tyres.rear_hot_bar.map(|v| v.to_string()))),
                    ]))}<br/><span class="muted">{move || lb.with(|l| l.tyres.set.clone())}" "{set_info.clone()}</span></p>
                    <span class="label">{move || i.t("wx.title")}</span>
                    <p>{move || lb.with(|l| l.weather.as_ref().map(|w| weather_line(i, w))).unwrap_or_else(|| why_not.map(|k| i.t(k)).unwrap_or_else(|| i.t("wx.none")))}
                        <br/><a class="muted" href="https://open-meteo.com/" target="_blank" rel="noopener">{move || i.t("wx.credit")}</a></p>
                </div>
                <div>
                    <span class="label">{move || i.t("lb.setup")}</span>
                    <p>{move || lb.with(|l| i.tf("lb.sum_fork", &[("r", n(l.setup.fork_rebound.map(|v| v.to_string()))), ("c", n(l.setup.fork_compression.map(|v| v.to_string())))]))}
                        <br/>{move || lb.with(|l| i.tf("lb.sum_shock", &[("r", n(l.setup.shock_rebound.map(|v| v.to_string()))), ("c", n(l.setup.shock_compression.map(|v| v.to_string())))]))}</p>
                    <span class="label">{move || i.t("lb.feeling")}</span>
                    <p><span class="feel-bars">{feel_bars}</span>" "{move || lb.with(|l| l.feeling).map(|n| i.t(&format!("lb.feel{n}"))).unwrap_or_default()}
                        <br/><span class="muted">{move || lb.with(|l| (!l.notes.is_empty()).then(|| format!("« {} »", l.notes))).unwrap_or_default()}</span></p>
                </div>
            </div>
            <div class="lb-edit" class:hidden=move || !editing.get()>
            <h3>{move || i.t("wx.title")}</h3>
            <div class="weather-line">
                <span>{move || lb.with(|l| l.weather.as_ref().map(|w| weather_line(i, w))).unwrap_or_else(|| why_not.map(|k| i.t(k)).unwrap_or_else(|| i.t("wx.none")))}</span>
                {has_url.then(|| view! {
                    <button class="ghost" disabled=move || matches!(wx_state.get(), Some(Ok(())))
                        on:click=move |_| fetch()>
                        {move || if matches!(wx_state.get(), Some(Ok(()))) { i.t("wx.loading") } else if lb.with(|l| l.weather.is_some()) { i.t("wx.refresh") } else { i.t("wx.fetch") }}
                    </button>
                })}
            </div>
            {move || match wx_state.get() { Some(Err(e)) => Some(view! { <p class="error">{e}</p> }), _ => None }}
            <p class="hint small">
                {move || if hours_known { i.t("wx.hours_session") } else { i.t("wx.hours_day") }}" "
                <a href="https://open-meteo.com/" target="_blank" rel="noopener">{move || i.t("wx.credit")}</a>
            </p>

            <h3>{move || i.t("lb.tyres")}</h3>
            <div class="grid-4">
                {field!("lb.set", "lb.set_ph", "text", |l: &Logbook| l.tyres.set.clone(), |l: &mut Logbook, v: &str| l.tyres.set = v.trim().to_string())}
                {field!("lb.life", "lb.life_ph", "numeric", |l: &Logbook| show(l.tyres.life_sessions), |l: &mut Logbook, v: &str| l.tyres.life_sessions = num(v))}
            </div>
            <p class="hint small">{set_info}</p>
            <div class="grid-4">
                {field!("lb.front_cold", "lb.front_cold_ph", "decimal", |l: &Logbook| show(l.tyres.front_cold_bar), |l: &mut Logbook, v: &str| l.tyres.front_cold_bar = num(v))}
                {field!("lb.front_hot", "lb.front_hot_ph", "decimal", |l: &Logbook| show(l.tyres.front_hot_bar), |l: &mut Logbook, v: &str| l.tyres.front_hot_bar = num(v))}
                {field!("lb.rear_cold", "lb.rear_cold_ph", "decimal", |l: &Logbook| show(l.tyres.rear_cold_bar), |l: &mut Logbook, v: &str| l.tyres.rear_cold_bar = num(v))}
                {field!("lb.rear_hot", "lb.rear_hot_ph", "decimal", |l: &Logbook| show(l.tyres.rear_hot_bar), |l: &mut Logbook, v: &str| l.tyres.rear_hot_bar = num(v))}
            </div>
            <div class="grid-2">
                <label class="label inline">
                    <input type="checkbox" prop:checked=move || lb.with(|l| l.tyres.warmers)
                        on:change=move |e| { let on = event_target_checked(&e); save(&|l| l.tyres.warmers = on); }/>
                    {move || i.t("lb.warmers")}
                </label>
                {move || lb.with(|l| l.tyres.warmers).then(|| field!("lb.warmer_c", "lb.warmer_c_ph", "decimal", |l: &Logbook| show(l.tyres.warmer_c), |l: &mut Logbook, v: &str| l.tyres.warmer_c = num(v)))}
            </div>

            <h3>{move || i.t("lb.setup")}</h3>
            <p class="hint small">{move || i.t("lb.clicks_hint")}</p>
            <div class="grid-4 setup-grid">
                {field!("lb.fork_preload", "lb.fork_preload_ph", "decimal", |l: &Logbook| show(l.setup.fork_preload), |l: &mut Logbook, v: &str| l.setup.fork_preload = num(v))}
                {field!("lb.fork_comp", "lb.fork_comp_ph", "numeric", |l: &Logbook| show(l.setup.fork_compression), |l: &mut Logbook, v: &str| l.setup.fork_compression = num(v))}
                {field!("lb.fork_reb", "lb.fork_reb_ph", "numeric", |l: &Logbook| show(l.setup.fork_rebound), |l: &mut Logbook, v: &str| l.setup.fork_rebound = num(v))}
                {field!("lb.fork_height", "lb.fork_height_ph", "decimal", |l: &Logbook| show(l.setup.fork_height_mm), |l: &mut Logbook, v: &str| l.setup.fork_height_mm = num(v))}
                {field!("lb.shock_preload", "lb.shock_preload_ph", "decimal", |l: &Logbook| show(l.setup.shock_preload), |l: &mut Logbook, v: &str| l.setup.shock_preload = num(v))}
                {field!("lb.shock_comp", "lb.shock_comp_ph", "numeric", |l: &Logbook| show(l.setup.shock_compression), |l: &mut Logbook, v: &str| l.setup.shock_compression = num(v))}
                {field!("lb.shock_reb", "lb.shock_reb_ph", "numeric", |l: &Logbook| show(l.setup.shock_rebound), |l: &mut Logbook, v: &str| l.setup.shock_rebound = num(v))}
                {field!("lb.final_drive", "lb.final_drive_ph", "text", |l: &Logbook| l.setup.final_drive.clone(), |l: &mut Logbook, v: &str| l.setup.final_drive = v.trim().to_string())}
            </div>

            <h3>{move || i.t("lb.feeling")}</h3>
            <div class="seg feeling" role="radiogroup" aria-label=move || i.t("lb.feeling")>
                {(1..=5u8).map(|n| view! {
                    <button type="button" class:on=move || lb.with(|l| l.feeling == Some(n)) role="radio"
                        aria-checked=move || lb.with(|l| l.feeling == Some(n)).to_string()
                        on:click=move |_| save(&|l| l.feeling = if l.feeling == Some(n) { None } else { Some(n) })>{move || i.t(&format!("lb.feel{n}"))}</button>
                }).collect_view()}
            </div>
            <label class="field">{move || i.t("lb.notes")}
                <textarea rows="3" placeholder=move || i.t("lb.notes_ph") prop:value=move || lb.with(|l| l.notes.clone())
                    on:change=move |e| { let v = event_target_value(&e); save(&|l| l.notes = v.clone()); }></textarea>
            </label>
            <p class="hint small">{move || i.t("lb.saved_hint")}</p>
            </div>
        </section>
    }
}
