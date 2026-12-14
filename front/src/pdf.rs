//! Files made in the browser: the session report as a PDF (built by
//! `motogp_core::report`) and JSON exports. Nothing leaves the device.

use motogp_core::{
    logbook::sessions_on_set,
    report::{ReportInput, ReportLabels, session_pdf},
    trackday::StoredSession,
};
use wasm_bindgen::{JsCast, closure::Closure};

use crate::i18n::I18n;

/// Hands bytes to the browser as a downloaded file. On a phone this is the
/// usual "save / open with" sheet; the file ends up in Downloads or Files.
pub(crate) fn download_bytes(name: &str, mime: &str, bytes: &[u8]) {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    let Some(w) = web_sys::window() else { return };
    if let Some(doc) = w.document()
        && let Ok(a) = doc.create_element("a")
    {
        let a: web_sys::HtmlAnchorElement = a.unchecked_into();
        a.set_href(&url);
        a.set_download(name);
        a.click();
    }
    // Safari reads the blob after the click returns: free it a bit later.
    let revoke = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 30_000);
}

fn labels(i: I18n) -> ReportLabels {
    ReportLabels {
        title: i.t("pdf.title"),
        rider: i.t("pdf.rider"),
        circuit: i.t("pdf.circuit"),
        date: i.t("pdf.date"),
        laps: i.t("pdf.laps"),
        best: i.t("pdf.best"),
        ideal: i.t("pdf.ideal"),
        lap: i.t("pdf.lap"),
        time: i.t("pdf.time"),
        top: i.t("pdf.top"),
        pit: i.t("pdf.slow"),
        logbook: i.t("lb.title"),
        footer: i.tf("pdf.footer", &[("app", crate::APP_NAME.to_string())]),
    }
}

/// `kneedown-<rider>-<date>.pdf`, ASCII only.
fn file_name(rider: &str, date: Option<&str>) -> String {
    let slug = |s: &str| {
        let s: String = s
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        s.split('-')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    };
    let mut name = String::from("kneedown");
    for part in [slug(rider), date.map(slug).unwrap_or_default()] {
        if !part.is_empty() {
            name.push('-');
            name.push_str(&part);
        }
    }
    name + ".pdf"
}

/// Saves the report of `s`, with the session attached so that dropping the
/// PDF on My track day brings it back.
pub(crate) fn save_report(i: I18n, s: &StoredSession, logbook: &[(String, String)]) {
    let pdf = session_pdf(
        &ReportInput {
            rider: &s.rider,
            circuit: &s.circuit,
            date: s.date.as_deref(),
            laps: &s.laps,
            layout: &s.layout,
            logbook,
            session: Some(s),
        },
        &labels(i),
    );
    download_bytes(
        &file_name(&s.rider, s.date.as_deref()),
        "application/pdf",
        &pdf,
    );
}

pub(crate) fn save_session_report(i: I18n, s: &StoredSession) {
    let lines = s
        .logbook
        .as_ref()
        .map(|lb| {
            let on_set = sessions_on_set(&crate::trackday_view::load_all(), s);
            crate::logbook_view::logbook_lines(i, lb, on_set)
        })
        .unwrap_or_default();
    save_report(i, s, &lines);
}
