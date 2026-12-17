//! Sending a session to a friend (file, or short link with a QR code) and
//! keeping the sessions friends sent. Friends' sessions are kept apart from
//! the rider's own (`kneedown.friends.v1`): they never count in records.

use leptos::{prelude::*, task::spawn_local};
use motogp_core::{
    fmt_lap,
    share::{ShareError, SharedSession},
    trackday::StoredSession,
};

use crate::{
    i18n::{I18n, use_i18n},
    trackday_live_view::qr_svg,
};

const FRIENDS_KEY: &str = "kneedown.friends.v1";

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Friends' sessions as received (signature kept), newest last.
pub(crate) fn load_friends() -> Vec<SharedSession> {
    storage()
        .and_then(|s| s.get_item(FRIENDS_KEY).ok().flatten())
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

fn save_friends(v: &[SharedSession], i: I18n) -> Result<(), String> {
    let s = storage().ok_or_else(|| i.t("td.err.storage"))?;
    let json = serde_json::to_string(v).map_err(|e| e.to_string())?;
    s.set_item(FRIENDS_KEY, &json)
        .map_err(|_| i.t("td.err.full"))
}

pub(crate) fn share_error(i: I18n, e: ShareError) -> String {
    match e {
        ShareError::NotAShare => i.t("share.err_not"),
        ShareError::TooNew(_) => i.t("prof.err_new"),
        ShareError::BadSignature => i.t("share.err_sig"),
    }
}

/// The session inside, already checked when it was kept.
pub(crate) fn friend_session(sh: &SharedSession) -> Option<StoredSession> {
    serde_json::from_str(&sh.session_json).ok()
}

/// Keeps a friend's session. `Ok(false)` when it is already here.
pub(crate) fn keep_friend(text: &str, i: I18n) -> Result<bool, String> {
    let (sh, s) = SharedSession::parse(text).map_err(|e| share_error(i, e))?;
    let mut all = load_friends();
    if all
        .iter()
        .any(|x| friend_session(x).is_some_and(|o| o.id == s.id))
    {
        return Ok(false);
    }
    all.push(sh);
    save_friends(&all, i).map(|_| true)
}

fn best(s: &StoredSession) -> Option<u32> {
    s.laps
        .iter()
        .filter(|l| !l.is_pit && !l.is_cancelled)
        .filter_map(|l| l.lap_time_ms)
        .min()
}

fn signed(i: I18n, sh: &SharedSession) -> String {
    sh.fingerprint()
        .map(|f| i.tf("share.signed", &[("f", f)]))
        .unwrap_or_else(|| i.t("share.unsigned"))
}

/// This session, signed with the device key, ready to send.
fn shared(s: &StoredSession) -> String {
    let p = crate::profile_view::profile_with_key();
    let name = if p.name.trim().is_empty() {
        s.rider.clone()
    } else {
        p.name.clone()
    };
    let key = crate::profile_view::device_key();
    serde_json::to_string(&SharedSession::new(s, &name, &p.bike, key.as_ref())).unwrap_or_default()
}

/// "Send to a friend" on one of the rider's sessions.
#[component]
pub fn ShareCard(session: StoredSession) -> impl IntoView {
    let i = use_i18n();
    let (link, set_link) = signal(None::<Result<String, String>>);
    let file_name = format!(
        "kneedown-share-{}{}.json",
        session.circuit.replace(' ', "-").to_lowercase(),
        session
            .date
            .as_deref()
            .map(|d| format!("-{d}"))
            .unwrap_or_default()
    );
    let s1 = session.clone();
    let s2 = session;
    let make_link = move |_| {
        let body = shared(&s2);
        set_link.set(None);
        spawn_local(async move {
            let res = match gloo_net::http::Request::post(&crate::api("/api/share"))
                .header("content-type", "application/json")
                .body(body)
            {
                Ok(r) => r.send().await.ok(),
                Err(_) => None,
            };
            let out = match res {
                Some(r) if r.ok() => r
                    .json::<serde_json::Value>()
                    .await
                    .ok()
                    .and_then(|v| {
                        v["id"]
                            .as_str()
                            .map(|id| format!("{}/?share={id}", crate::server_origin()))
                    })
                    .ok_or_else(|| i.t("pit.no_server")),
                Some(r) if r.status() == 403 => Err(i.t("pit.disabled")),
                _ => Err(i.t("pit.no_server")),
            };
            set_link.set(Some(out));
        });
    };
    view! {
        <section class="card share">
            <div class="card-head">
                <h2>{move || i.t("share.title")}</h2>
            </div>
            <p class="hint">{move || i.t("share.intro")}</p>
            <div class="live-actions">
                <button class="ghost" on:click=move |_| crate::pdf::download_bytes(&file_name, "application/json", shared(&s1).as_bytes())>{move || i.t("share.file")}</button>
                <button class="ghost" on:click=make_link>{move || i.t("share.link")}</button>
            </div>
            {move || link.get().map(|l| match l {
                Ok(url) => {
                    let qr = qr_svg(&url);
                    let copy = url.clone();
                    view! {
                        <div class="pit-on">
                            <div class="pit-qr" inner_html=qr></div>
                            <div class="pit-text">
                                <a class="pit-link" href=url.clone() target="_blank" rel="noopener">{url.clone()}</a>
                                <div class="live-actions">
                                    <button class="ghost" on:click=move |_| {
                                        if let Some(w) = web_sys::window() { let _ = w.navigator().clipboard().write_text(&copy); }
                                    }>{move || i.t("pit.copy")}</button>
                                </div>
                                <p class="hint small">{move || i.t("share.link_hint")}</p>
                            </div>
                        </div>
                    }.into_any()
                }
                Err(e) => view! { <pre class="error">{e}</pre> }.into_any(),
            })}
        </section>
    }
}

fn card(i: I18n, sh: &SharedSession, s: &StoredSession) -> String {
    format!(
        "{} · {}{} · {} · {}",
        sh.rider,
        s.circuit,
        s.date
            .as_deref()
            .map(|d| format!(" · {d}"))
            .unwrap_or_default(),
        fmt_lap(best(s)),
        signed(i, sh)
    )
}

/// A session received by link (`?share=<id>`), shown on top of the page.
#[component]
pub fn IncomingShare(
    share_id: Option<String>,
    friends: RwSignal<Vec<SharedSession>>,
) -> impl IntoView {
    let i = use_i18n();
    let (incoming, set_incoming) = signal(None::<Result<String, String>>);
    let (kept, set_kept) = signal(None::<Result<bool, String>>);
    if let Some(id) = share_id {
        spawn_local(async move {
            let res = gloo_net::http::Request::get(&crate::api(&format!("/api/share/{id}")))
                .send()
                .await;
            let out = match res {
                Ok(r) if r.ok() => r.text().await.map_err(|_| i.t("pit.no_server")),
                Ok(r) if r.status() == 404 => Err(i.t("share.gone")),
                _ => Err(i.t("pit.no_server")),
            };
            set_incoming.set(Some(out));
        });
    }
    view! {
        {move || incoming.get().map(|r| match r.and_then(|t| SharedSession::parse(&t).map(|p| (t, p)).map_err(|e| share_error(i, e))) {
            Ok((text, (sh, s))) => {
                let line = card(i, &sh, &s);
                view! {
                    <section class="card share-in">
                        <div class="card-head"><h2>{move || i.t("share.received")}</h2></div>
                        <p>{line}</p>
                        {move || match kept.get() {
                            None => { let text = text.clone(); view! {
                                <button class="primary" on:click=move |_| {
                                    let r = keep_friend(&text, i);
                                    if r.is_ok() { friends.set(load_friends()); }
                                    set_kept.set(Some(r));
                                }>{move || i.t("share.keep")}</button>
                            }.into_any() }
                            Some(Ok(true)) => view! { <p class="ok-line">{move || i.t("share.kept")}</p> }.into_any(),
                            Some(Ok(false)) => view! { <p class="hint">{move || i.t("pit.already")}</p> }.into_any(),
                            Some(Err(e)) => view! { <pre class="error">{e}</pre> }.into_any(),
                        }}
                    </section>
                }.into_any()
            }
            Err(e) => view! { <section class="card"><pre class="error">{e}</pre></section> }.into_any(),
        })}
    }
}

/// Friends' sessions kept on this device.
#[component]
pub fn FriendList(friends: RwSignal<Vec<SharedSession>>) -> impl IntoView {
    let i = use_i18n();
    view! {
        {move || (!friends.with(Vec::is_empty)).then(|| view! {
            <section class="card friends">
                <div class="card-head">
                    <h3>{move || i.t("share.friends")}</h3>
                    <span class="label">{move || i.t("share.apart")}</span>
                </div>
                <ul class="friend-list">
                    {move || friends.get().into_iter().enumerate().filter_map(|(k, sh)| {
                        let s = friend_session(&sh)?;
                        let line = card(i, &sh, &s);
                        Some(view! {
                            <li>
                                <span>{line}</span>
                                <button class="ghost danger" on:click=move |_| {
                                    let mut v = friends.get_untracked();
                                    v.remove(k);
                                    let _ = save_friends(&v, i);
                                    friends.set(v);
                                }>{move || i.t("td.delete")}</button>
                            </li>
                        })
                    }).collect_view()}
                </ul>
            </section>
        })}
    }
}
