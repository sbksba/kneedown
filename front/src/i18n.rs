//! Translations. One flat JSON file per language in `front/locales/`; to add
//! a language, add its file and one line to `LANGS`. Missing keys fall back
//! on English, then on the key itself.
//!
//! The choice is read from `?lang=xx`, then localStorage (`kneedown.lang`,
//! shared with the showcase site), then the browser language, else English.

use std::{collections::HashMap, sync::OnceLock};

use leptos::prelude::*;

/// `(code, label shown in the selector, dictionary)`.
const LANGS: &[(&str, &str, &str)] = &[
    ("en", "EN", include_str!("../locales/en.json")),
    ("fr", "FR", include_str!("../locales/fr.json")),
    ("it", "IT", include_str!("../locales/it.json")),
    ("es", "ES", include_str!("../locales/es.json")),
];
const STORE_KEY: &str = "kneedown.lang";

fn tables() -> &'static HashMap<&'static str, HashMap<String, String>> {
    static T: OnceLock<HashMap<&'static str, HashMap<String, String>>> = OnceLock::new();
    T.get_or_init(|| {
        LANGS
            .iter()
            .map(|(c, _, json)| (*c, serde_json::from_str(json).unwrap_or_default()))
            .collect()
    })
}

pub fn lookup(lang: &str, key: &str) -> String {
    let t = tables();
    t.get(lang)
        .and_then(|m| m.get(key))
        .or_else(|| t.get("en").and_then(|m| m.get(key)))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

fn supported(code: &str) -> Option<&'static str> {
    let base = code.split(['-', '_']).next()?.to_ascii_lowercase();
    LANGS.iter().find(|(c, ..)| *c == base).map(|(c, ..)| *c)
}

fn initial() -> &'static str {
    let w = web_sys::window();
    let from_url = w
        .as_ref()
        .and_then(|w| w.location().search().ok())
        .and_then(|q| {
            q.trim_start_matches('?')
                .split('&')
                .find_map(|kv| kv.strip_prefix("lang=").map(str::to_string))
        })
        .and_then(|c| supported(&c));
    let from_store = || {
        w.as_ref()
            .and_then(|w| w.local_storage().ok().flatten())
            .and_then(|s| s.get_item(STORE_KEY).ok().flatten())
            .and_then(|c| supported(&c))
    };
    let from_browser = || {
        w.as_ref()
            .and_then(|w| w.navigator().language())
            .and_then(|c| supported(&c))
    };
    from_url
        .or_else(from_store)
        .or_else(from_browser)
        .unwrap_or("en")
}

/// Current language, shared through the component tree.
#[derive(Clone, Copy)]
pub struct I18n {
    pub lang: ReadSignal<&'static str>,
    set: WriteSignal<&'static str>,
}

impl I18n {
    /// Reactive: re-runs the caller when the language changes.
    pub fn t(&self, key: &str) -> String {
        lookup(self.lang.get(), key)
    }

    /// With `{name}` placeholders.
    pub fn tf(&self, key: &str, args: &[(&str, String)]) -> String {
        let mut s = self.t(key);
        for (k, v) in args {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }

    pub fn set(&self, code: &'static str) {
        self.set.set(code);
        if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = s.set_item(STORE_KEY, code);
        }
        if let Some(doc) = web_sys::window().and_then(|w| w.document())
            && let Some(html) = doc.document_element()
        {
            let _ = html.set_attribute("lang", code);
        }
    }
}

pub fn provide_i18n() -> I18n {
    let (lang, set) = signal(initial());
    let i = I18n { lang, set };
    i.set(lang.get_untracked());
    provide_context(i);
    i
}

pub fn use_i18n() -> I18n {
    expect_context::<I18n>()
}

#[component]
pub fn LangPicker() -> impl IntoView {
    let i = use_i18n();
    view! {
        <div class="seg lang" role="group" aria-label=move || i.t("lang.label")>
            {LANGS.iter().map(|(code, label, _)| {
                let code: &'static str = code;
                view! {
                    <button class:on=move || i.lang.get() == code aria-pressed=move || (i.lang.get() == code).to_string()
                        lang=code on:click=move |_| i.set(code)>{*label}</button>
                }
            }).collect_view()}
        </div>
    }
}
