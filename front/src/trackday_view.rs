//! "My track day": for amateur riders. Files are read and analysed in the
//! browser (WASM); sessions stay on this device (localStorage) and can be
//! exported to a file. Nothing is uploaded.

use crate::fmt_lap;
use leptos::{prelude::*, task::spawn_local};
use motogp_core::{
    Lap,
    bests::{CircuitBests, ProgressPoint, circuit_bests, circuit_progress},
    logbook::Logbook,
    replay::EQUAL_SPLITS,
    report::ReadReport,
    track::Track,
    trackday::{StoredSession, TdError, analyse, parse},
};
use wasm_bindgen_futures::JsFuture;

use crate::{
    LapChart, MapTools,
    i18n::{I18n, use_i18n},
    logbook_view::LogbookCard,
    track_view::{MapView, SessionTrack, TrackReplay},
    trackday_live_view::LiveTrackDay,
};

pub(crate) const STORE_KEY: &str = "kneedown.sessions.v1";
pub(crate) const ME: u32 = 1;

fn storage() -> Option<web_sys::Storage> {
    crate::store()
}

pub(crate) fn load_all() -> Vec<StoredSession> {
    storage()
        .and_then(|s| s.get_item(STORE_KEY).ok().flatten())
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub(crate) fn save_all(v: &[StoredSession], i: I18n) -> Result<(), String> {
    let s = storage().ok_or_else(|| i.t("td.err.storage"))?;
    let json = serde_json::to_string(v).map_err(|e| e.to_string())?;
    s.set_item(STORE_KEY, &json).map_err(|_| i.t("td.err.full"))
}

/// Adds a session received from elsewhere (a rider sharing with the pits).
/// `Ok(false)` when this device already has it.
pub(crate) fn keep_session(s: StoredSession, i: I18n) -> Result<bool, String> {
    let mut all = load_all();
    if all.iter().any(|x| x.id == s.id) {
        return Ok(false);
    }
    all.push(s);
    save_all(&all, i).map(|_| true)
}

pub(crate) fn new_id() -> String {
    format!(
        "{:x}{:04x}",
        js_sys::Date::now() as u64,
        (js_sys::Math::random() * 65536.0) as u32
    )
}

fn download(name: &str, text: &str) {
    crate::pdf::download_bytes(name, "application/json", text.as_bytes());
}

pub(crate) async fn read(file: web_sys::File, i: I18n) -> Result<(String, String), String> {
    let text = JsFuture::from(file.text())
        .await
        .map_err(|_| i.t("td.err.read"))?;
    Ok((
        file.name(),
        text.as_string().ok_or_else(|| i.t("td.err.text"))?,
    ))
}

pub(crate) fn td_error(i: I18n, e: &TdError) -> String {
    match e {
        TdError::Unrecognised => i.t("tdx.Unrecognised"),
        TdError::TooFewPoints { format, n } => i.tf(
            "tdx.TooFewPoints",
            &[("format", format.to_string()), ("n", n.to_string())],
        ),
        TdError::NeverFast => i.t("tdx.NeverFast"),
        TdError::NoFinishLine => i.t("tdx.NoFinishLine"),
        TdError::NoFullLap => i.t("tdx.NoFullLap"),
        TdError::ShortLap => i.t("tdx.ShortLap"),
        TdError::Vbo(what) => i.tf("tdx.Vbo", &[("what", what.to_string())]),
    }
}

/// Turns one dropped file into a stored session (or several, for an export).
fn ingest(
    name: &str,
    text: &str,
    rider: &str,
    circuit: &str,
    i: I18n,
) -> Result<Vec<StoredSession>, String> {
    // Our own session report: the attached session, or the lap table of
    // reports made before the attachment.
    if text.starts_with("%PDF") {
        return match motogp_core::report::read_report(text) {
            Some(ReadReport::Attached(s)) => Ok(vec![s]),
            Some(ReadReport::Table(mut s)) => {
                s.id = new_id();
                if !rider.trim().is_empty() && s.rider.is_empty() {
                    s.rider = rider.trim().to_string();
                }
                Ok(vec![s])
            }
            None => Err(format!("{name}: {}", i.t("td.err.pdf"))),
        };
    }
    // Our own files: a backup, one session or a list.
    if name.ends_with(".json")
        && let Ok(b) = motogp_core::profile::Backup::parse(text)
    {
        return Ok(b.sessions);
    }
    let parsed = parse(text).map_err(|e| format!("{name}: {}", td_error(i, &e)))?;
    let me = i.t("td.default_name");
    let rider = if rider.trim().is_empty() {
        me.as_str()
    } else {
        rider.trim()
    };
    let td = analyse(&parsed, ME, rider).map_err(|e| format!("{name}: {}", td_error(i, &e)))?;
    if td.laps.is_empty() {
        return Err(format!("{name}: {}", i.t("td.err.no_lap")));
    }
    let circuit = if circuit.trim().is_empty() {
        name.rsplit_once('.')
            .map_or(name, |x| x.0)
            .replace(['_', '-'], " ")
    } else {
        circuit.trim().to_string()
    };
    Ok(vec![StoredSession::from_track_day(
        td,
        new_id(),
        circuit,
        rider.to_string(),
    )])
}

fn best_sectors(laps: &[Lap]) -> [Option<u32>; 4] {
    let mut b = [None; 4];
    for l in laps.iter().filter(|l| !l.is_pit && !l.is_cancelled) {
        for (best, sector) in b.iter_mut().zip(l.sectors_ms) {
            if let Some(s) = sector
                && best.is_none_or(|x| s < x)
            {
                *best = Some(s);
            }
        }
    }
    b
}

#[component]
pub fn TrackDayPage(
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
    /// Opened from a friend's link: `?share=<id>`.
    share: Option<String>,
) -> impl IntoView {
    let i = use_i18n();
    let (sessions, set_sessions) = signal(load_all());
    let friends = RwSignal::new(crate::share_view::load_friends());
    let (current, set_current) = signal(sessions.get_untracked().last().map(|s| s.id.clone()));
    let (rider, set_rider) = signal(crate::profile_view::load_profile().name);
    let (circuit, set_circuit) = signal(String::new());
    let (message, set_message) = signal(None::<Result<String, String>>);
    let (pasted, set_pasted) = signal(String::new());
    let (dragging, set_dragging) = signal(false);
    let file_ref = NodeRef::<leptos::html::Input>::new();
    // 0 the list, 1 one session, 2 the phone's chrono. The chrono stays
    // mounted while hidden: leaving its screen must not stop it.
    let (screen, set_screen) = signal(0u8);

    let add = move |new: Vec<StoredSession>| {
        let n = new.len();
        let last = new.last().map(|s| s.id.clone());
        let mut all = sessions.get_untracked();
        for s in new {
            all.retain(|x| x.id != s.id);
            all.push(s);
        }
        match save_all(&all, i) {
            Ok(()) => set_message.set(Some(Ok(i.tf("td.added", &[("n", n.to_string())])))),
            Err(e) => set_message.set(Some(Err(e))),
        }
        set_sessions.set(all);
        if last.is_some() {
            set_current.set(last);
            // a new session (file, paste, chrono) opens on its own screen
            set_screen.set(1);
        }
    };

    let handle_files = move |files: web_sys::FileList| {
        let files: Vec<web_sys::File> = (0..files.length()).filter_map(|k| files.get(k)).collect();
        let (r, c) = (rider.get_untracked(), circuit.get_untracked());
        spawn_local(async move {
            let mut ok = Vec::new();
            let mut errors = Vec::new();
            let mut kept = 0;
            for f in files {
                let read = read(f, i).await;
                // a session sent by a friend goes to their list, not ours
                if let Ok((_, text)) = &read
                    && text.contains(motogp_core::share::SharedSession::FORMAT)
                {
                    match crate::share_view::keep_friend(text, i) {
                        Ok(_) => kept += 1,
                        Err(e) => errors.push(e),
                    }
                    continue;
                }
                match read.and_then(|(name, text)| ingest(&name, &text, &r, &c, i)) {
                    Ok(v) => ok.extend(v),
                    Err(e) => errors.push(e),
                }
            }
            if kept > 0 {
                friends.set(crate::share_view::load_friends());
                set_message.set(Some(Ok(i.t("share.kept"))));
            }
            if !ok.is_empty() {
                add(ok);
            }
            if !errors.is_empty() {
                set_message.set(Some(Err(errors.join("\n"))));
            }
        });
    };

    // Follows the chosen session only: editing its logbook must not redraw it.
    let session = Memo::new(move |_| {
        let id = current.get()?;
        sessions.with_untracked(|v| v.iter().find(|s| s.id == id).cloned())
    });
    let set_logbook = move |id: String, lb: Logbook| {
        let mut all = sessions.get_untracked();
        if let Some(s) = all.iter_mut().find(|s| s.id == id) {
            s.logbook = (!lb.is_empty()).then_some(lb);
        }
        if let Err(e) = save_all(&all, i) {
            set_message.set(Some(Err(e)));
        }
        set_sessions.set(all);
    };

    let delete = move |id: String| {
        let mut all = sessions.get_untracked();
        all.retain(|s| s.id != id);
        let _ = save_all(&all, i);
        // another session stays open; the deleted one gives way to the latest
        if current.get_untracked().as_deref() == Some(id.as_str()) {
            set_current.set(all.last().map(|s| s.id.clone()));
        }
        set_sessions.set(all);
    };
    // Deleting from the list is two clicks too: the first arms the button.
    let (del_armed, set_del_armed) = signal(None::<String>);
    let (all_armed, set_all_armed) = signal(false);
    let delete_all = move || {
        let _ = save_all(&[], i);
        set_current.set(None);
        set_sessions.set(vec![]);
        set_all_armed.set(false);
        set_message.set(Some(Ok(i.t("td.deleted_all"))));
    };

    let nav = use_context::<crate::Nav>();
    let go = move |p: u8| {
        if let Some(n) = nav {
            n.0.set(p)
        }
    };
    let profile = crate::profile_view::load_profile();
    let key = crate::profile_view::profile_with_key().public_key;

    view! {
        <crate::share_view::IncomingShare share_id=share friends=friends/>
        <div class:hidden=move || screen.get() != 0>
        <div class="page-head">
            <h1>{move || i.t("td.title")}</h1>
            <span class="chip accent">{move || i.t("td.private")}</span>
        </div>
        <div class="td-grid">
        <div class="main-col">
        <section class="card trackday-intro">
            <div class="dropzone" class:over=dragging
                on:dragover=move |e: web_sys::DragEvent| { e.prevent_default(); set_dragging.set(true); }
                on:dragleave=move |_| set_dragging.set(false)
                on:drop=move |e: web_sys::DragEvent| {
                    e.prevent_default();
                    set_dragging.set(false);
                    if let Some(files) = e.data_transfer().and_then(|d| d.files()) { handle_files(files); }
                }>
                <span class="drop-icon" aria-hidden="true">"↓"</span>
                <div class="drop-text">
                    <div class="drop-title">{move || i.t("td.drop")}</div>
                    <div class="hint">{move || i.t("td.drop_sub")}</div>
                </div>
                <button class="primary" on:click=move |_| { if let Some(input) = file_ref.get() { input.click(); } }>{move || i.t("td.choose")}</button>
                <input type="file" multiple class="hidden" node_ref=file_ref
                    on:change=move |_| { if let Some(f) = file_ref.get().and_then(|input| input.files()) { handle_files(f); } }/>
            </div>
            <div class="intro-fields">
                <label class="field">{move || i.t("td.name")}<input type="text" placeholder=move || i.t("td.name_ph") prop:value=rider on:input=move |e| set_rider.set(event_target_value(&e))/></label>
                <label class="field">{move || i.t("td.circuit")}<input type="text" placeholder=move || i.t("td.circuit_ph") prop:value=circuit on:input=move |e| set_circuit.set(event_target_value(&e))/></label>
                <details class="paste">
                    <summary>{move || i.t("td.paste")}</summary>
                    <textarea rows="6" placeholder="Lap\tTime\n1\t1:58.123\n2\t1:55.001" prop:value=pasted on:input=move |e| set_pasted.set(event_target_value(&e))></textarea>
                    <button class="primary" on:click=move |_| {
                        match ingest(&i.t("td.pasted"), &pasted.get_untracked(), &rider.get_untracked(), &circuit.get_untracked(), i) {
                            Ok(v) => { add(v); set_pasted.set(String::new()); }
                            Err(e) => set_message.set(Some(Err(e))),
                        }
                    }>{move || i.t("td.add_laps")}</button>
                </details>
            </div>
            {move || message.get().map(|m| match m {
                Ok(t) => view! { <p class="ok-line">{t}</p> }.into_any(),
                Err(e) => view! { <pre class="error">{e}</pre> }.into_any(),
            })}
        </section>

        {move || (!sessions.get().is_empty()).then(|| view! {
            <section class="card sessions-card">
                <div class="card-head">
                    <h2>{move || i.t("td.sessions")}</h2>
                    <div class="map-tools">
                        <button class="ghost" on:click=move |_| crate::profile_view::export_backup()>{move || i.t("td.export_all")}</button>
                        <button class="ghost danger" class:armed=all_armed title=move || i.t("td.delete_all_hint")
                            on:click=move |_| if all_armed.get_untracked() { delete_all() } else { set_all_armed.set(true) }>
                            {move || if all_armed.get() { i.tf("td.delete_all_confirm", &[("n", sessions.with(Vec::len).to_string())]) } else { i.t("td.delete_all") }}
                        </button>
                    </div>
                </div>
                <ul class="session-list">
                    {move || {
                        let all = sessions.get();
                        let mut v = all.clone();
                        v.reverse();
                        v.into_iter().map(|s| {
                            let id = s.id.clone();
                            let holds_record = circuit_bests(&all, &s, ME).record().is_some_and(|r| r.session_id == s.id);
                            let best = s.laps.iter().filter(|l| !l.is_pit).filter_map(|l| l.lap_time_ms).min();
                            let on = { let id = id.clone(); move || current.get().as_deref() == Some(id.as_str()) };
                            let del_id = id.clone();
                            let armed_id = id.clone();
                            let armed = move || del_armed.get().as_deref() == Some(armed_id.as_str());
                            let armed2 = armed.clone();
                            let armed3 = armed.clone();
                            let (day, month) = s.date.as_deref().and_then(crate::day_month).unwrap_or_default();
                            view! {
                                <li class="chip-wrap">
                                <button class="session-chip" class:on=on on:click=move |_| { set_current.set(Some(id.clone())); set_screen.set(1); }>
                                    <span class="date"><b>{day}</b><small>{month}</small></span>
                                    <span class="chip-title">{s.circuit.clone()}<small>{i.tf("td.laps_n", &[("n", s.laps.len().to_string())])}</small></span>
                                    <span class="chip-time">{fmt_lap(best)}</span>
                                    {holds_record.then(|| view! { <span class="chip gold" title=move || i.t("pb.chip")>{move || i.t("td.record")}</span> })}
                                </button>
                                <button class="icon-btn chip-del" class:armed=armed
                                    title=move || if armed2() { i.t("td.delete_confirm") } else { i.t("td.delete") }
                                    aria-label=move || i.t("td.delete")
                                    on:click=move |_| if del_armed.get_untracked().as_deref() == Some(del_id.as_str()) { set_del_armed.set(None); delete(del_id.clone()) } else { set_del_armed.set(Some(del_id.clone())) }>
                                    {move || if armed3() { "✓" } else { "✕" }}
                                </button>
                                </li>
                            }
                        }).collect_view()
                    }}
                </ul>
            </section>
        })}
        </div>
        <div class="side">
            <section class="card chrono-card">
                <h2>{move || i.t("tdl.card_title")}</h2>
                <p>{move || i.t("tdl.card_text")}</p>
                <button class="primary" on:click=move |_| set_screen.set(2)>{move || i.t("tdl.start_chrono")}</button>
            </section>
            <crate::share_view::FriendList friends=friends/>
            <section class="card profile-mini">
                <div class="who-head">
                    <span class="avatar">{profile.number.map(|n| n.to_string()).or_else(|| profile.name.chars().next().map(|c| c.to_uppercase().to_string())).unwrap_or("?".into())}</span>
                    <div>
                        <div class="who-name">{if profile.name.is_empty() { "–".to_string() } else { profile.name.clone() }}{profile.number.map(|n| format!(" · #{n}"))}</div>
                        <div class="hint small">{[profile.bike.clone(), if key.is_empty() { String::new() } else { i.tf("prof.key_short", &[("k", motogp_core::profile::fingerprint(&key))]) }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")}</div>
                    </div>
                </div>
                <div class="two-btn">
                    <button class="ghost" on:click=move |_| go(7)>{move || i.t("profile.open")}</button>
                    <button class="ghost" on:click=move |_| crate::profile_view::export_backup()>{move || i.t("prof.backup")}</button>
                </div>
            </section>
        </div>
        </div>
        </div>

        <div class:hidden=move || screen.get() != 2>
            <div class="page-head">
                <button class="back" on:click=move |_| set_screen.set(0)>{move || i.t("td.back")}</button>
            </div>
            <LiveTrackDay saved=sessions rider=rider circuit=circuit map_view=map_view set_map_view=set_map_view on_save=move |s| add(vec![s])/>
        </div>

        {move || (screen.get() == 1).then(|| session.get()).flatten().map(|s| view! { <SessionView s=s all=sessions.get_untracked() friends=friends map_view=map_view set_map_view=set_map_view on_back=move |_| set_screen.set(0) on_logbook=move |(id, lb)| set_logbook(id, lb)/> })}
    }
}

#[component]
fn SessionView(
    s: StoredSession,
    /// Every session on the device, for the circuit's records.
    all: Vec<StoredSession>,
    friends: RwSignal<Vec<motogp_core::share::SharedSession>>,
    map_view: ReadSignal<MapView>,
    set_map_view: WriteSignal<MapView>,
    #[prop(into)] on_back: Callback<()>,
    #[prop(into)] on_logbook: Callback<(String, Logbook)>,
) -> impl IntoView {
    let i = use_i18n();
    let laps = s.laps.clone();
    let clean: Vec<&Lap> = laps
        .iter()
        .filter(|l| !l.is_pit && !l.is_cancelled)
        .collect();
    let best = clean.iter().filter_map(|l| l.lap_time_ms).min();
    let bests = best_sectors(&laps);
    let ideal = bests
        .iter()
        .all(Option::is_some)
        .then(|| bests.iter().map(|x| x.unwrap()).sum::<u32>());
    let top = laps
        .iter()
        .filter_map(|l| l.top_speed_kmh)
        .fold(0.0f32, f32::max);
    let has_sectors = laps
        .iter()
        .any(|l| l.sectors_ms.iter().any(Option::is_some));
    let track = (s.layout.len() > 10).then(|| SessionTrack {
        track: Track::from_lon_lat(&s.id, &s.circuit, &s.layout),
        splits: s.splits.unwrap_or(EQUAL_SPLITS),
        splits_estimated: false,
        note: Some(use_i18n().t("td.layout_note")),
    });
    let (sel, _) = signal(vec![ME]);
    let export = s.clone();
    let report_id = s.id.clone();
    let pb = circuit_bests(&all, &s, ME);
    let progress = circuit_progress(&all, &s, ME);
    let sid = s.id.clone();
    let chart_laps: Vec<Lap> = laps.iter().filter(|l| !l.is_pit).cloned().collect();
    let riders: std::collections::BTreeSet<u32> = laps.iter().map(|l| l.rider_number).collect();
    let chart_sel: Vec<u32> = riders.into_iter().take(3).collect();
    let laps_n = laps.len();

    // against the best on this circuit before this session
    let here = progress.iter().position(|p| p.session_id == sid);
    let before = here.and_then(|h| progress[..h].iter().map(|p| p.best_ms).min());
    let gain = match (best, before) {
        (Some(b), Some(p)) => Some(b as i64 - p as i64),
        _ => None,
    };
    let is_record = pb.record().is_some_and(|r| r.session_id == sid);
    let top_lap = laps
        .iter()
        .filter(|l| l.top_speed_kmh == Some(top))
        .map(|l| l.lap_number)
        .next();
    // "Session 3": its rank among this day's sessions on the device
    let nth = all
        .iter()
        .filter(|x| {
            x.date.as_deref().map(|d| d.get(..10)) == s.date.as_deref().map(|d| d.get(..10))
        })
        .position(|x| x.id == sid)
        .map(|k| k + 1);
    let day = s
        .date
        .as_deref()
        .and_then(crate::day_month)
        .map(|(d, m)| format!(" · {d} {m}"))
        .unwrap_or_default();
    // today's goal, when this session was ridden today
    let goal = (s.date.as_deref().and_then(|d| d.get(..10))
        == Some(crate::trackday_live_view::today().as_str()))
    .then(crate::trackday_live_view::load_goal)
    .flatten();
    let (as_chart, set_as_chart) = signal(false);
    let runs = laps.iter().filter_map(|l| l.run_number).max().unwrap_or(1);
    let report_id2 = report_id.clone();
    let goal_laps = laps.clone();

    view! {
        <div class="session-head">
            <button class="back" on:click=move |_| on_back.run(())>{move || i.t("td.back")}</button>
            <h1>{format!("{}{day}", s.circuit)}</h1>
            <span class="chip">{[
                nth.map(|n| i.tf("td.session_n", &[("n", n.to_string())])).unwrap_or_default(),
                i.tf("td.laps_n", &[("n", laps.len().to_string())]),
                s.length_m.map(|m| format!("{:.2} km", m / 1000.0)).unwrap_or_default(),
            ].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")}</span>
            <div class="head-actions">
                <button class="ghost danger" on:click=move |_| {
                    // the logbook may have changed since this view was drawn
                    if let Some(s) = load_all().into_iter().find(|x| x.id == report_id2) { crate::pdf::save_session_report(i, &s) }
                }>"PDF"</button>
                <button class="ghost danger" on:click=move |_| download(&format!("kneedown-{}.json", export.circuit.replace(' ', "-").to_lowercase()), &serde_json::to_string_pretty(&export).unwrap_or_default())>{move || i.t("td.export")}</button>
                <a class="button primary" href="#share">{move || i.t("share.send")}</a>
            </div>
        </div>
        <div class="session-top">
            <div class="card stat hero">
                <div class="label">{move || i.t("td.best")}</div>
                <div class="value">{fmt_lap(best)}</div>
                <div class="who">
                    {gain.map(|g| view! { <span class="pill" class:good={g < 0} class:bad={g > 0}>{format!("{}{:.3} s", if g < 0 { "−" } else { "+" }, g.unsigned_abs() as f64 / 1000.0)}</span> })}
                    {is_record.then(|| view! { <span class="chip gold">{move || i.t("pb.circuit_record")}</span> })}
                </div>
            </div>
            <div class="card stat">
                <div class="label">{move || i.t("td.ideal")}</div>
                <div class="value">{ideal.map(|i| fmt_lap(Some(i))).unwrap_or("–".into())}</div>
                <div class="who">{move || match (ideal, best) { (Some(x), Some(b)) if b > x => i.tf("td.ideal_find", &[("s", format!("{:.3}", (b - x) as f64 / 1000.0))]), _ => i.t("td.ideal_sub") }}</div>
            </div>
            <div class="card stat">
                <div class="label">{move || i.t("td.top_short")}</div>
                <div class="value">{if top > 0.0 { format!("{top:.0}") } else { "–".into() }}</div>
                <div class="who">{format!("km/h{}", top_lap.map(|n| i.tf("td.at_lap", &[("n", n.to_string())])).unwrap_or_default())}</div>
            </div>
            <div class="card goal-card">
                <crate::trackday_live_view::GoalRing laps=Signal::derive(move || goal_laps.clone()) goal=Signal::derive(move || goal)/>
            </div>
        </div>

        <div class="session-row">
            <section class="card laps-card">
                <div class="card-head">
                    <h2>{move || i.t("td.laps")}</h2>
                    <div class="map-tools">
                        <span class="label">{move || i.tf("td.runs_laps", &[("r", runs.to_string()), ("n", laps_n.to_string())])}</span>
                        <div class="seg" role="group">
                            <button class:on=move || !as_chart.get() on:click=move |_| set_as_chart.set(false)>{move || i.t("td.as_table")}</button>
                            <button class:on=move || as_chart.get() on:click=move |_| set_as_chart.set(true)>{move || i.t("td.as_chart")}</button>
                        </div>
                    </div>
                </div>
                <div class="table-scroll" class:hidden=move || as_chart.get()>
                <table class="laps-table">
                    <thead><tr>
                        <th>{move || i.t("td.lap")}</th>
                        {has_sectors.then(|| view! { <th class="num">"S1"</th><th class="num">"S2"</th><th class="num">"S3"</th><th class="num">"S4"</th> })}
                        <th class="num">{move || i.t("td.time")}</th><th class="num">{move || i.t("td.delta")}</th>
                    </tr></thead>
                    <tbody>
                        {laps.iter().map(|l| {
                            let t = l.lap_time_ms;
                            let is_best = t.is_some() && t == best;
                            let delta = match (t, best) { (Some(t), Some(b)) if !l.is_pit && t != b => Some(format!("+{:.3}", (t - b) as f64 / 1000.0)), _ => None };
                            let sectors = l.sectors_ms;
                            let time = fmt_lap(t);
                            view! {
                                <tr class:best=is_best class:pit=l.is_pit>
                                    <td>{l.lap_number}{(riders_label(&laps, l)).map(|n| view! { <span class="muted">{format!(" {n}")}</span> })}</td>
                                    {has_sectors.then(|| (0..4).map(|k| {
                                        let v = sectors[k];
                                        let txt = v.map(crate::fmt_sector).unwrap_or("–".into());
                                        if v.is_some() && v == bests[k] {
                                            view! { <td class="num"><span class="best">{txt}</span></td> }.into_any()
                                        } else {
                                            view! { <td class="num">{txt}</td> }.into_any()
                                        }
                                    }).collect_view())}
                                    <td class="num">{if is_best { view! { <span class="best">{time}</span> }.into_any() } else if l.is_pit { view! { {time}{move || i.t("td.slow")} }.into_any() } else { view! { {time} }.into_any() }}</td>
                                    <td class="num">{match delta { Some(d) => view! { <span class="bad-text">{d}</span> }.into_any(), None => view! { "—" }.into_any() }}</td>
                                </tr>
                            }
                        }).collect_view()}
                    </tbody>
                </table>
                </div>
                <div class:hidden=move || !as_chart.get()>
                    <LapChart laps=chart_laps.clone() selected=chart_sel.clone()/>
                </div>
                <p class="hint">{move || i.t("td.laps_hint")}</p>
            </section>

            {track.map(|t| view! {
                <section class="card replay-card">
                    <div class="card-head">
                        <h2>{move || i.t("td.replay")}</h2>
                        <div class="map-tools"><MapTools map_view=map_view set_map_view=set_map_view/></div>
                    </div>
                    <TrackReplay data=t laps=laps.clone() selected=sel map_view=map_view on_toggle=|_| ()/>
                </section>
            })}
        </div>

        <div class="session-row two">
            <Records pb=pb.clone() session_id=sid.clone() session_best=best/>
            {(progress.len() >= 2).then(|| view! { <Progress points=progress.clone() session_id=sid.clone()/> })}
        </div>
        <LogbookCard session=s.clone() all=all.clone() on_change={let sid = sid.clone(); move |lb| on_logbook.run((sid.clone(), lb))}/>
        <div class="session-row share-row">
            <crate::share_view::FriendCompare session=s.clone() friends=friends/>
            <div id="share"><crate::share_view::ShareCard session=s.clone()/></div>
        </div>
    }
}

/// The rider's records on this session's circuit.
#[component]
fn Records(pb: CircuitBests, session_id: String, session_best: Option<u32>) -> impl IntoView {
    let i = use_i18n();
    let record = pb.record().cloned();
    let ideal = pb.ideal_ms();
    let medals = pb.medals_in(&session_id);
    let (sessions, laps) = (pb.sessions, pb.laps);
    let where_ = move |e: Option<&motogp_core::bests::Effort>| -> String {
        match e {
            Some(e) if e.session_id == session_id => i.t("pb.this_session"),
            Some(e) => e.date.clone().unwrap_or_default(),
            None => String::new(),
        }
    };
    let rec_where = where_(record.as_ref());
    let _ = session_best;
    let mut rows: Vec<(String, String, String, String)> = vec![(
        "rec".into(),
        i.t("pb.record"),
        fmt_lap(record.as_ref().map(|r| r.ms)),
        rec_where,
    )];
    for (k, best) in pb.sectors.iter().enumerate() {
        let e = best.first();
        rows.push((
            format!("s{}", k + 1),
            format!("S{}", k + 1),
            e.map(|e| crate::fmt_sector(e.ms)).unwrap_or("–".into()),
            where_(e),
        ));
    }
    rows.push((
        "ideal".into(),
        i.t("pb.ideal"),
        fmt_lap(ideal),
        i.t("pb.all_sessions"),
    ));
    view! {
        <section class="card records">
            <div class="card-head">
                <h2>{move || i.t("pb.title")}</h2>
                <span class="label">{move || i.tf("pb.count", &[("s", sessions.to_string()), ("l", laps.to_string())])}</span>
            </div>
            <ul class="rec-list">
                {rows.into_iter().map(|(dot, name, time, at)| view! {
                    <li><i class=format!("sdot {dot}")></i><span>{name}</span><b>{time}</b><small>{at}</small></li>
                }).collect_view()}
            </ul>
            <div class="medal-row">
                <span>{move || i.t("pb.medals")}</span>
                {(0..3).flat_map(|k| std::iter::repeat_n(k + 1, medals[k])).map(|m| view! { <span class=format!("medal m{m}")>{m}</span> }).collect_view()}
                {(medals.iter().sum::<usize>() == 0).then(|| view! { <small class="muted">"–"</small> })}
            </div>
        </section>
    }
}

/// Best lap and regularity per session on this circuit: two small charts
/// (two scales, so never one chart with two axes) and the values as a table.
#[component]
fn Progress(points: Vec<ProgressPoint>, session_id: String) -> impl IntoView {
    let i = use_i18n();
    let best: Vec<Option<u32>> = points.iter().map(|p| Some(p.best_ms)).collect();
    let spread: Vec<Option<u32>> = points.iter().map(|p| p.spread_ms).collect();
    let dates: Vec<String> = points
        .iter()
        .map(|p| p.date.clone().unwrap_or_default())
        .collect();
    let here = points.iter().position(|p| p.session_id == session_id);
    let rows = points.clone();
    view! {
        <section class="card progress">
            <div class="card-head">
                <h2>{move || i.t("prog.title")}</h2>
                <span class="label">{move || i.tf("prog.count", &[("n", points.len().to_string())])}</span>
            </div>
            <div class="grid-2">
                <div>
                    <div class="label">{move || i.t("prog.best")}</div>
                    {mini_chart(&best, &dates, here, |ms| fmt_lap(Some(ms)))}
                </div>
                <div>
                    <div class="label">{move || i.t("prog.spread")}</div>
                    {mini_chart(&spread, &dates, here, |ms| format!("{:.2} s", f64::from(ms) / 1000.0))}
                </div>
            </div>
            <p class="hint small">{move || i.t("prog.hint")}</p>
            <details>
                <summary class="label">{move || i.t("prog.table")}</summary>
                <table class="laps-table">
                    <thead><tr>
                        <th>{move || i.t("prog.date")}</th>
                        <th class="num">{move || i.t("prog.best")}</th>
                        <th class="num">{move || i.t("prog.spread")}</th>
                    </tr></thead>
                    <tbody>
                        {rows.into_iter().map(|p| view! {
                            <tr class:best=p.session_id == session_id>
                                <td>{p.date.unwrap_or_else(|| "–".into())}</td>
                                <td class="num">{fmt_lap(Some(p.best_ms))}</td>
                                <td class="num">{p.spread_ms.map(|v| format!("{:.2} s", f64::from(v) / 1000.0)).unwrap_or("–".into())}</td>
                            </tr>
                        }).collect_view()}
                    </tbody>
                </table>
            </details>
        </section>
    }
}

/// A one-series line chart, one point per session; `here` is ringed.
/// Lower values sit lower. Points without a value are skipped.
fn mini_chart(
    vals: &[Option<u32>],
    dates: &[String],
    here: Option<usize>,
    fmt: impl Fn(u32) -> String,
) -> AnyView {
    const W: f64 = 320.0;
    const H: f64 = 150.0;
    const PAD_L: f64 = 64.0;
    const PAD_R: f64 = 12.0;
    const PAD_T: f64 = 12.0;
    const PAD_B: f64 = 26.0;
    let known: Vec<u32> = vals.iter().flatten().copied().collect();
    if known.is_empty() {
        return view! { <p class="hint">"–"</p> }.into_any();
    }
    let (min, max) = (
        known.iter().min().copied().unwrap_or(0),
        known.iter().max().copied().unwrap_or(1),
    );
    let span = f64::from(max - min).max(1.0);
    let (lo, hi) = (f64::from(min) - span * 0.15, f64::from(max) + span * 0.15);
    let n = vals.len().max(2) as f64 - 1.0;
    let x = move |k: usize| PAD_L + k as f64 / n * (W - PAD_L - PAD_R);
    let y = move |v: u32| H - PAD_B - (f64::from(v) - lo) / (hi - lo) * (H - PAD_T - PAD_B);
    let pts: Vec<(usize, u32)> = vals
        .iter()
        .enumerate()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect();
    let line = pts
        .iter()
        .map(|(k, v)| format!("{:.1},{:.1}", x(*k), y(*v)))
        .collect::<Vec<_>>()
        .join(" ");
    let last = dates.len().saturating_sub(1);
    let short = |d: &str| d.get(5..).unwrap_or(d).to_string();
    // ticks at the lowest and highest values
    let ticks = if min == max {
        vec![min]
    } else {
        vec![min, max]
    };
    view! {
        <svg viewBox=format!("0 0 {W} {H}") class="chart" role="img">
            {ticks.into_iter().map(|v| view! {
                <line x1=PAD_L x2=W - PAD_R y1=y(v) y2=y(v) class="grid"/>
                <text x=PAD_L - 6.0 y=y(v) + 4.0 class="tick" text-anchor="end">{fmt(v)}</text>
            }).collect_view()}
            <line x1=PAD_L x2=W - PAD_R y1=H - PAD_B y2=H - PAD_B class="axis"/>
            <text x=x(0) y=H - 8.0 class="tick" text-anchor="start">{short(&dates[0])}</text>
            <text x=x(last) y=H - 8.0 class="tick" text-anchor="end">{short(&dates[last])}</text>
            <polyline points=line class="prog-line" fill="none"/>
            {pts.into_iter().map(|(k, v)| view! {
                <circle cx=x(k) cy=y(v) r=if Some(k) == here { "6" } else { "4" } class="dot prog-dot" class:here=Some(k) == here>
                    <title>{format!("{} · {}", dates[k], fmt(v))}</title>
                </circle>
            }).collect_view()}
        </svg>
    }
    .into_any()
}

/// Rider name next to the lap number when a list holds several riders.
fn riders_label(laps: &[Lap], l: &Lap) -> Option<String> {
    let several = laps.iter().any(|x| x.rider_number != laps[0].rider_number);
    several.then(|| l.rider_name.clone())
}
