//! "Import" page: send your own laps (CSV or JSON) or a circuit layout
//! (GeoJSON) to the server. Formats: docs/IMPORT.md.

use crate::i18n::{I18n, use_i18n};
use leptos::{prelude::*, task::spawn_local};
use serde::Deserialize;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

pub const CSV_TEMPLATE: &str = "rider_number,rider_name,team,lap_number,lap_time,s1,s2,s3,s4,top_speed_kmh,front_tyre,rear_tyre,front_tyre_age,rear_tyre_age,run_number,cancelled,pit
7,Test Rider,My Team,1,1'57.120,30.100,29.000,31.000,27.020,341.5,Medium,Soft,0,0,1,,
7,Test Rider,My Team,2,1'53.800,29.100,28.200,29.600,26.900,343.0,Medium,Soft,0,0,1,,
";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Csv,
    Json,
    Circuit,
}

#[derive(Deserialize, Clone)]
pub struct Config {
    pub imports_enabled: bool,
}

async fn read_file(input: &web_sys::HtmlInputElement, i: I18n) -> Result<String, String> {
    let file = input
        .files()
        .and_then(|f| f.get(0))
        .ok_or_else(|| i.t("imp.choose"))?;
    let text = JsFuture::from(file.text())
        .await
        .map_err(|_| i.t("td.err.read"))?;
    text.as_string().ok_or_else(|| i.t("td.err.text"))
}

fn enc(s: &str) -> String {
    js_sys::encode_uri_component(s)
        .as_string()
        .unwrap_or_default()
}

#[component]
pub fn ImportPage(#[prop(into)] on_imported: Callback<()>) -> impl IntoView {
    let i = use_i18n();
    let config = LocalResource::new(|| crate::get::<Config>("/api/config".into()));
    let (kind, set_kind) = signal(Kind::Csv);
    let token = RwSignal::new(String::new());
    let year = RwSignal::new("2026".to_string());
    let event_name = RwSignal::new(String::new());
    let event_short = RwSignal::new(String::new());
    let event_date = RwSignal::new(String::new());
    let session = RwSignal::new("RAC".to_string());
    let circuit_name = RwSignal::new(String::new());
    let reverse = RwSignal::new(false);
    let splits = RwSignal::new(String::new());
    let (result, set_result) = signal(None::<Result<String, String>>);
    let (busy, set_busy) = signal(false);
    let file_ref = NodeRef::<leptos::html::Input>::new();

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(input) = file_ref.get() else { return };
        let input: web_sys::HtmlInputElement = input.unchecked_into();
        set_busy.set(true);
        set_result.set(None);
        spawn_local(async move {
            let res = async {
                let body = read_file(&input, i).await?;
                let (method, url, ctype) = match kind.get_untracked() {
                    Kind::Csv => {
                        let short = event_short.get_untracked();
                        let date = event_date.get_untracked();
                        let mut url = format!(
                            "/api/import/csv?year={}&event_name={}&session={}",
                            enc(&year.get_untracked()),
                            enc(&event_name.get_untracked()),
                            enc(&session.get_untracked())
                        );
                        if !short.is_empty() {
                            url += &format!("&event_short={}", enc(&short));
                        }
                        if !date.is_empty() {
                            url += &format!("&event_date={}", enc(&date));
                        }
                        ("POST", url, "text/csv")
                    }
                    Kind::Json => ("POST", "/api/import".to_string(), "application/json"),
                    Kind::Circuit => {
                        let mut url = format!(
                            "/api/circuits/{}?reverse={}",
                            enc(&event_short.get_untracked()),
                            reverse.get_untracked()
                        );
                        let (n, s) = (circuit_name.get_untracked(), splits.get_untracked());
                        if !n.is_empty() {
                            url += &format!("&name={}", enc(&n));
                        }
                        if !s.is_empty() {
                            url += &format!("&splits={}", enc(&s));
                        }
                        ("PUT", url, "application/geo+json")
                    }
                };
                let auth = format!("Bearer {}", token.get_untracked());
                let builder = if method == "PUT" {
                    gloo_net::http::Request::put(&crate::api(&url))
                } else {
                    gloo_net::http::Request::post(&crate::api(&url))
                };
                let resp = builder
                    .header("Authorization", &auth)
                    .header("Content-Type", ctype)
                    .body(body)
                    .map_err(|e| e.to_string())?
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                let text = resp.text().await.unwrap_or_default();
                if resp.ok() {
                    Ok(text)
                } else {
                    Err(format!("{}: {}", resp.status(), text))
                }
            }
            .await;
            if res.is_ok() {
                on_imported.run(());
            }
            set_result.set(Some(res.map(|t| {
                serde_json::from_str::<serde_json::Value>(&t)
                    .map(|v| serde_json::to_string_pretty(&v).unwrap_or(t.clone()))
                    .unwrap_or(t)
            })));
            set_busy.set(false);
        });
    };

    let field = move |key: &'static str, sig: RwSignal<String>, placeholder: &'static str| {
        view! {
            <label>{move || i.t(key)}<input type="text" placeholder=placeholder bind:value=sig/></label>
        }
    };

    let (file_name, set_file_name) = signal(None::<String>);
    view! {
        <div class="page-head"><h1>{move || i.t("imp.title")}</h1></div>
        <div class="import-grid">
        <section class="card import">
            {move || match config.get() {
                Some(Ok(c)) if !c.imports_enabled => view! {
                    <p class="hint">{move || i.t("imp.disabled")}
                    <code>"motogp-ingest import"</code>{move || i.t("imp.disabled_end")}</p>
                }.into_any(),
                _ => view! {
                    <form on:submit=submit>
                        <div class="seg">
                            <button type="button" class:on=move || kind.get() == Kind::Csv on:click=move |_| set_kind.set(Kind::Csv)>{move || i.t("imp.csv")}</button>
                            <button type="button" class:on=move || kind.get() == Kind::Json on:click=move |_| set_kind.set(Kind::Json)>{move || i.t("imp.json")}</button>
                            <button type="button" class:on=move || kind.get() == Kind::Circuit on:click=move |_| set_kind.set(Kind::Circuit)>{move || i.t("imp.geojson")}</button>
                        </div>
                        <div class="grid">
                            <label>{move || i.t("imp.token")}<input type="password" autocomplete="off" placeholder=move || i.t("imp.token_ph") bind:value=token/></label>
                            {move || match kind.get() {
                                Kind::Csv => view! {
                                    {field("imp.year", year, "2026")}
                                    {field("imp.short_circuit", event_short, "JER")}
                                    {field("imp.event_name", event_name, "Jerez")}
                                    {field("imp.session", session, "RAC, SPR, Q2, FP1, TEST…")}
                                    {field("imp.date", event_date, "2026-02-10")}
                                }.into_any(),
                                Kind::Json => view! {
                                    <p class="hint">{move || i.t("imp.json_hint")}</p>
                                }.into_any(),
                                Kind::Circuit => view! {
                                    {field("imp.short", event_short, "JER")}
                                    {field("imp.circuit_name", circuit_name, "Circuito de Jerez")}
                                    {field("imp.splits", splits, "0.27,0.52,0.78")}
                                    <label class="check"><input type="checkbox" bind:checked=reverse/>{move || i.t("imp.reverse")}</label>
                                }.into_any(),
                            }}
                        </div>
                        <label class="file-box">
                            <span class="drop-icon small" aria-hidden="true">"↓"</span>
                            <span class="file-text"><b>{move || file_name.get().unwrap_or_else(|| i.t("imp.file"))}</b>
                                <small class="hint">{move || match kind.get() { Kind::Csv => ".csv", Kind::Json => ".json", Kind::Circuit => ".geojson" }}</small></span>
                            <span class="button ghost">{move || if file_name.get().is_some() { i.t("imp.change") } else { i.t("td.choose") }}</span>
                            <input type="file" class="hidden" node_ref=file_ref
                                on:change=move |_| set_file_name.set(file_ref.get().and_then(|f| f.files()).and_then(|l| l.get(0)).map(|f| f.name()))
                                accept=move || match kind.get() { Kind::Csv => ".csv,text/csv", Kind::Json => ".json", Kind::Circuit => ".geojson,.json" }/>
                        </label>
                        <div class="live-actions">
                            <button type="submit" class="primary" disabled=move || busy.get()>{move || if busy.get() { i.t("imp.busy") } else { i.t("imp.go") }}</button>
                            {move || matches!(result.get(), Some(Ok(_))).then(|| view! { <span class="pill good">{move || i.t("imp.ok")}</span> })}
                        </div>
                    </form>
                    {move || result.get().map(|r| match r {
                        Ok(t) => view! { <div class="ok"><pre>{t}</pre></div> }.into_any(),
                        Err(e) => view! { <div class="error"><strong>{move || i.t("imp.failed")}</strong><pre>{e}</pre></div> }.into_any(),
                    })}
                }.into_any(),
            }}
        </section>
        <div class="side">
            <section class="card">
                <div class="card-head">
                    <h2>{move || i.t("imp.template")}</h2>
                    <button class="ghost small" on:click=move |_| crate::pdf::download_bytes("kneedown-laps.csv", "text/csv", CSV_TEMPLATE.as_bytes())>{move || i.t("imp.download")}</button>
                </div>
                <pre class="code">{CSV_TEMPLATE}</pre>
                <p class="hint">{move || i.t("imp.template_hint")}</p>
            </section>
            <section class="card"><p class="hint">{move || i.t("imp.note")}</p></section>
        </div>
        </div>
    }
}
