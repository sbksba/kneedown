//! The rider's profile (nickname, bike, number) and device key, kept in this
//! browser, and the backup of the whole logbook in one file.

use leptos::{prelude::*, task::spawn_local};
use motogp_core::profile::{
    Backup, BackupError, DeviceKey, RiderProfile, fingerprint, merge_sessions,
};

use crate::{
    i18n::{I18n, use_i18n},
    trackday_view::{load_all, read, save_all},
};

const PROFILE_KEY: &str = "kneedown.profile.v1";
const SEED_KEY: &str = "kneedown.key.v1";
const WEATHER_KEY: &str = "kneedown.weather.auto";

/// Fetch the weather of a session by itself (on unless turned off).
pub(crate) fn weather_auto() -> bool {
    storage()
        .and_then(|s| s.get_item(WEATHER_KEY).ok().flatten())
        .is_none_or(|v| v != "off")
}

fn set_weather_auto(on: bool) {
    if let Some(s) = storage() {
        let _ = s.set_item(WEATHER_KEY, if on { "on" } else { "off" });
    }
}

fn storage() -> Option<web_sys::Storage> {
    crate::store()
}

pub(crate) fn load_profile() -> RiderProfile {
    storage()
        .and_then(|s| s.get_item(PROFILE_KEY).ok().flatten())
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub(crate) fn save_profile(p: &RiderProfile) {
    if let (Some(s), Ok(j)) = (storage(), serde_json::to_string(p)) {
        let _ = s.set_item(PROFILE_KEY, &j);
    }
}

fn stored_key() -> Option<DeviceKey> {
    storage()
        .and_then(|s| s.get_item(SEED_KEY).ok().flatten())
        .and_then(|h| DeviceKey::from_seed_hex(&h))
}

fn store_key(k: &DeviceKey) {
    if let Some(s) = storage() {
        let _ = s.set_item(SEED_KEY, &k.seed_hex());
    }
}

/// This device's key, made on first use from the browser's secure random
/// source. `None` only where Web Crypto or storage is missing.
pub(crate) fn device_key() -> Option<DeviceKey> {
    if let Some(k) = stored_key() {
        return Some(k);
    }
    let mut seed = [0u8; 32];
    web_sys::window()?
        .crypto()
        .ok()?
        .get_random_values_with_u8_array(&mut seed)
        .ok()?;
    let k = DeviceKey::from_seed(seed);
    store_key(&k);
    Some(k)
}

/// The profile with this device's public key filled in.
pub(crate) fn profile_with_key() -> RiderProfile {
    let mut p = load_profile();
    if let Some(k) = device_key()
        && p.public_key != k.public_hex()
    {
        p.public_key = k.public_hex();
        if p.created.is_none() {
            p.created = Some(crate::trackday_live_view::today());
        }
        save_profile(&p);
    }
    p
}

/// Downloads the whole logbook: profile, key and every session.
pub(crate) fn export_backup() {
    let today = crate::trackday_live_view::today();
    let b = Backup::new(
        Some(today.clone()),
        Some(profile_with_key()),
        device_key().as_ref(),
        load_all(),
    );
    if let Ok(j) = serde_json::to_string_pretty(&b) {
        crate::pdf::download_bytes(
            &format!("kneedown-backup-{today}.json"),
            "application/json",
            j.as_bytes(),
        );
    }
}

fn backup_error(i: I18n, e: &BackupError) -> String {
    match e {
        BackupError::NotABackup => i.t("prof.err_not"),
        BackupError::TooNew(_) => i.t("prof.err_new"),
        BackupError::KeyMismatch => i.t("prof.err_key"),
    }
}

/// The profile page, opened by the avatar of the header: the profile card,
/// the device key and the backup. On a phone it also holds the language
/// and the theme, which the header hides there.
#[component]
pub fn ProfilePage() -> impl IntoView {
    let i = use_i18n();
    let (sessions, set_sessions) = signal(load_all());
    // The track day page reads the profile again when it opens: nothing to
    // tell it about a new nickname.
    let on_name = Callback::new(|_: (String, String)| ());
    let (profile, set_profile) = signal(profile_with_key());
    let (message, set_message) = signal(None::<Result<String, String>>);
    let file_ref = NodeRef::<leptos::html::Input>::new();

    let edit = move |f: &dyn Fn(&mut RiderProfile)| {
        let old = profile.get_untracked();
        let mut p = old.clone();
        f(&mut p);
        save_profile(&p);
        if p.name != old.name {
            on_name.run((old.name, p.name.clone()));
        }
        set_profile.set(p);
    };

    let restore = move |file: web_sys::File| {
        spawn_local(async move {
            let text = match read(file, i).await {
                Ok((_, t)) => t,
                Err(e) => return set_message.set(Some(Err(e))),
            };
            let b = match Backup::parse(&text) {
                Ok(b) => b,
                Err(e) => return set_message.set(Some(Err(backup_error(i, &e)))),
            };
            let mut lines = Vec::new();
            if let (Some(p), Some(k)) = (b.profile.clone(), b.key()) {
                store_key(&k);
                let old = profile.get_untracked().name;
                save_profile(&p);
                if p.name != old {
                    on_name.run((old, p.name.clone()));
                }
                set_profile.set(p);
                lines.push(i.t("prof.restored_id"));
            }
            let mut all = load_all();
            let added = merge_sessions(&mut all, b.sessions);
            if let Err(e) = save_all(&all, i) {
                return set_message.set(Some(Err(e)));
            }
            set_sessions.set(all);
            lines.push(i.tf("prof.restored", &[("n", added.to_string())]));
            set_message.set(Some(Ok(lines.join(" "))));
        });
    };

    let summary = move || {
        let all = sessions.get();
        let mut circuits: Vec<String> = all
            .iter()
            .map(|s| s.circuit.trim().to_lowercase())
            .collect();
        circuits.sort();
        circuits.dedup();
        i.tf(
            "prof.summary",
            &[
                ("n", all.len().to_string()),
                ("c", circuits.len().to_string()),
            ],
        )
    };
    let badge = move || {
        let p = profile.get();
        p.number
            .map(|n| n.to_string())
            .or_else(|| p.name.chars().next().map(|c| c.to_uppercase().to_string()))
            .unwrap_or_else(|| "?".into())
    };
    view! {
        <div class="page-head">
            <h1>{move || i.t("prof.title")}</h1>
            <span class="chip">{move || i.t("prof.private")}</span>
        </div>
        <div class="profile-grid">
            <section class="card profile-card">
                <div class="who-head">
                    <span class="avatar big">{badge}</span>
                    <div>
                        <div class="who-name">{move || { let n = profile.get().name; if n.is_empty() { i.t("prof.name") } else { n } }}</div>
                        <div class="hint">{summary}</div>
                    </div>
                </div>
                <div class="grid-2">
                    <label class="field">{move || i.t("prof.name")}
                        <input type="text" maxlength="40" placeholder=move || i.t("prof.name_ph") prop:value=move || profile.get().name
                            on:change=move |e| { let v = event_target_value(&e).trim().to_string(); edit(&|p| p.name = v.clone()); }/></label>
                    <label class="field">{move || i.t("prof.number")}
                        <input type="text" maxlength="3" inputmode="numeric" placeholder=move || i.t("prof.number_ph") prop:value=move || profile.get().number.map(|n| n.to_string()).unwrap_or_default()
                            on:change=move |e| { let v = event_target_value(&e).trim().parse::<u32>().ok().filter(|n| *n < 1000); edit(&|p| p.number = v); }/></label>
                    <label class="field">{move || i.t("prof.bike")}
                        <input type="text" maxlength="60" placeholder=move || i.t("prof.bike_ph") prop:value=move || profile.get().bike
                            on:change=move |e| { let v = event_target_value(&e).trim().to_string(); edit(&|p| p.bike = v.clone()); }/></label>
                </div>
                <label class="toggle">
                    <input type="checkbox" role="switch" prop:checked=weather_auto() on:change=move |e| set_weather_auto(event_target_checked(&e))/>
                    <span class="knob"></span>
                    {move || i.t("wx.auto")}
                </label>
                <p class="hint small">{move || i.t("wx.auto_hint")}</p>
            </section>
            <div class="side">
                <section class="card">
                    <h2>{move || i.t("prof.key")}</h2>
                    <div class="key-line">{move || { let k = profile.get().public_key; if k.is_empty() { "–".to_string() } else { fingerprint(&k) } }}</div>
                    <p class="hint">{move || i.t("prof.key_hint")}</p>
                </section>
                <section class="card">
                    <h2>{move || i.t("prof.backup")}</h2>
                    <p class="hint">{move || i.t("prof.backup_hint")}</p>
                    <div class="live-actions">
                        <button class="primary" on:click=move |_| export_backup()>{move || i.t("prof.export")}</button>
                        <button class="ghost" on:click=move |_| { if let Some(input) = file_ref.get() { input.click(); } }>{move || i.t("prof.restore")}</button>
                        <input type="file" accept=".json,application/json" class="hidden" node_ref=file_ref
                            on:change=move |_| {
                                if let Some(f) = file_ref.get().and_then(|input| input.files()).and_then(|l| l.get(0)) { restore(f); }
                                if let Some(input) = file_ref.get() { input.set_value(""); }
                            }/>
                    </div>
                    {move || message.get().map(|m| match m {
                        Ok(t) => view! { <p class="ok-line">{t}</p> }.into_any(),
                        Err(e) => view! { <pre class="error">{e}</pre> }.into_any(),
                    })}
                </section>
                <section class="card phone-only">
                    <h2>{move || i.t("prof.look")}</h2>
                    <div class="live-actions"><crate::i18n::LangPicker/><crate::theme::ThemePicker/></div>
                </section>
            </div>
        </div>
    }
}
