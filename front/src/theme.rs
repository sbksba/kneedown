//! Colour themes: the Aurora family. Aurora is the default, plus seven
//! variants. An unknown saved id (such as the old neon, carbon or swiss)
//! falls back to Aurora.
//!
//! A theme is only a set of CSS variables in `style.css`, switched by
//! `data-theme` on `<html>`. The choice is read from `?theme=`, then
//! localStorage (`kneedown.theme`, shared with the showcase site), else Aurora.
//! `index.html` applies the stored theme before the app loads, so the page
//! does not flash the default colours.

use leptos::prelude::*;

use crate::i18n::use_i18n;

/// `(id, translation key)`. The ids are the `data-theme` values.
pub const THEMES: &[(&str, &str)] = &[
    ("aurora", "theme.aurora"),
    ("boreale", "theme.boreale"),
    ("crepuscule", "theme.crepuscule"),
    ("abysses", "theme.abysses"),
    ("aube", "theme.aube"),
    ("graphite", "theme.graphite"),
    ("volcan", "theme.volcan"),
    ("paddock", "theme.paddock"),
];
const STORE_KEY: &str = "kneedown.theme";

fn supported(id: &str) -> Option<&'static str> {
    THEMES.iter().map(|(t, _)| *t).find(|t| *t == id)
}

fn initial() -> &'static str {
    let w = web_sys::window();
    let from_url = w
        .as_ref()
        .and_then(|w| w.location().search().ok())
        .and_then(|q| {
            q.trim_start_matches('?')
                .split('&')
                .find_map(|kv| kv.strip_prefix("theme=").map(str::to_string))
        })
        .and_then(|t| supported(&t));
    let from_store = || {
        w.as_ref()
            .and_then(|w| w.local_storage().ok().flatten())
            .and_then(|s| s.get_item(STORE_KEY).ok().flatten())
            .and_then(|t| supported(&t))
    };
    from_url.or_else(from_store).unwrap_or(THEMES[0].0)
}

fn apply(id: &str) {
    if let Some(html) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let _ = html.set_attribute("data-theme", id);
    }
}

#[component]
pub fn ThemePicker() -> impl IntoView {
    let i = use_i18n();
    let (theme, set_theme) = signal(initial());
    apply(theme.get_untracked());
    let choose = move |id: &str| {
        if let Some(id) = supported(id) {
            set_theme.set(id);
            apply(id);
            if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
                let _ = s.set_item(STORE_KEY, id);
            }
        }
    };
    view! {
        <select class="theme-pick" aria-label=move || i.t("theme.label") title=move || i.t("theme.label")
            on:change=move |ev| choose(&event_target_value(&ev))>
            {THEMES.iter().map(|(id, key)| {
                let id: &'static str = id;
                view! { <option value=id selected=move || theme.get() == id>{move || i.t(key)}</option> }
            }).collect_view()}
        </select>
    }
}
