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

/// The theme menu of the header: a pill with the current theme ("Aurora ▾")
/// opens the 8 themes, each with its colour dot.
#[component]
pub fn ThemePicker() -> impl IntoView {
    let i = use_i18n();
    let (theme, set_theme) = signal(initial());
    let (open, set_open) = signal(false);
    apply(theme.get_untracked());
    let choose = move |id: &str| {
        if let Some(id) = supported(id) {
            set_theme.set(id);
            apply(id);
            if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
                let _ = s.set_item(STORE_KEY, id);
            }
        }
        set_open.set(false);
    };
    let name = move |id: &str| {
        THEMES
            .iter()
            .find(|(t, _)| *t == id)
            .map(|(_, k)| i.t(k))
            .unwrap_or_default()
    };
    view! {
        <div class="theme-menu">
            <button class="theme-pick" aria-haspopup="true" aria-expanded=move || open.get().to_string()
                aria-label=move || i.t("theme.label") title=move || i.t("theme.label")
                on:click=move |_| set_open.update(|o| *o = !*o)>
                <i class="theme-dot" data-t=move || theme.get()></i>
                {move || name(theme.get())}<span class="caret">"▾"</span>
            </button>
            {move || open.get().then(|| view! {
                <div class="menu-veil" on:click=move |_| set_open.set(false)></div>
                <div class="theme-list" role="menu">
                    {THEMES.iter().map(|(id, key)| {
                        let id: &'static str = id;
                        view! {
                            <button role="menuitemradio" aria-checked=move || (theme.get() == id).to_string()
                                class:on=move || theme.get() == id on:click=move |_| choose(id)>
                                <i class="theme-dot" data-t=id></i>{move || i.t(key)}
                            </button>
                        }
                    }).collect_view()}
                </div>
            })}
        </div>
    }
}
