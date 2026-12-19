//! Circuit map with an estimated replay of the session.

use std::time::Duration;

use crate::fmt_lap;
use leptos::prelude::*;
use motogp_core::{
    Lap,
    replay::{RiderTimeline, Splits, best_sectors_until, build_timelines, laps_until},
    track::Track,
};
use serde::Deserialize;

use crate::{i18n::use_i18n, rider_colour};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SessionTrack {
    pub track: Track,
    pub splits: Splits,
    pub splits_estimated: bool,
    pub note: Option<String>,
}

const TICK_MS: u64 = 50;
const SPEEDS: [u32; 4] = [1, 5, 20, 60];

fn fmt_clock(ms: u32) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// How the map is drawn: flat (north up) or isometric, turned by quarter turns.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct MapView {
    pub iso: bool,
    pub turn: u8,
    /// A frame between two views while the map moves: (quarter turns,
    /// isometric amount from 0 to 1). `None` once it has arrived.
    pub tween: Option<(f64, f64)>,
}

impl MapView {
    /// (quarter turns, isometric amount) drawn now.
    pub fn shown(&self) -> (f64, f64) {
        self.tween
            .unwrap_or((f64::from(self.turn), if self.iso { 1.0 } else { 0.0 }))
    }
}

/// Projects track coordinates (metres, y up) for drawing. Positions along
/// the lap are always computed on the real track, then projected, so the
/// isometric view does not distort distances.
#[derive(Clone, Copy)]
pub struct Proj {
    /// Isometric amount: 0 flat, 1 isometric, in between while switching.
    iso: f64,
    cos: f64,
    sin: f64,
    c: (f64, f64),
    /// Height of the isometric plinth, in projected units.
    pub depth: f64,
}

impl Proj {
    pub fn new(track: &Track, v: MapView) -> Self {
        let (x0, y0, x1, y1) = track.bounds();
        let (turn, iso) = v.shown();
        let a = turn * std::f64::consts::FRAC_PI_2;
        Proj {
            iso,
            cos: a.cos(),
            sin: a.sin(),
            c: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            depth: iso * (x1 - x0).max(y1 - y0) * 0.035,
        }
    }

    pub fn is_iso(&self) -> bool {
        self.iso > 0.5
    }

    pub fn pt(&self, p: (f64, f64)) -> (f64, f64) {
        let (x, y) = (p.0 - self.c.0, p.1 - self.c.1);
        let (u, v) = (x * self.cos - y * self.sin, x * self.sin + y * self.cos);
        // 2:1 isometric (30 degrees), blended with the flat view
        let k = self.iso;
        (
            u + k * ((u - v) * 0.866_025 - u),
            v + k * ((u + v) * 0.5 - v),
        )
    }

    pub fn d(&self, points: &[(f64, f64)]) -> String {
        path_d(&points.iter().map(|p| self.pt(*p)).collect::<Vec<_>>())
    }

    /// Same path, lowered by `drop` (for the plinth layers).
    pub fn d_lowered(&self, points: &[(f64, f64)], drop: f64) -> String {
        path_d(
            &points
                .iter()
                .map(|p| {
                    let q = self.pt(*p);
                    (q.0, q.1 - drop)
                })
                .collect::<Vec<_>>(),
        )
    }

    /// SVG viewBox and a unit scale (~1 per px on a 600 px map).
    pub fn frame(&self, track: &Track) -> (String, f64) {
        let pts: Vec<(f64, f64)> = track.points.iter().map(|p| self.pt(*p)).collect();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in &pts {
            x0 = x0.min(*x);
            x1 = x1.max(*x);
            y0 = y0.min(*y);
            y1 = y1.max(*y);
        }
        y0 -= self.depth;
        let size = (x1 - x0).max(y1 - y0);
        let pad = size * 0.06;
        (
            format!(
                "{:.0} {:.0} {:.0} {:.0}",
                x0 - pad,
                -y1 - pad,
                x1 - x0 + 2.0 * pad,
                y1 - y0 + 2.0 * pad
            ),
            size / 600.0,
        )
    }

    /// Plinth under the isometric track: stacked, fading copies of the line.
    pub fn plinth(&self, track: &Track, scale: f64) -> impl IntoView + use<> {
        let layers: Vec<(String, f64)> = if self.iso > 0.0 {
            (1..=8)
                .rev()
                .map(|k| {
                    (
                        self.d_lowered(&track.points, self.depth * k as f64 / 8.0),
                        0.10 + 0.05 * (8 - k) as f64,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let w = format!("{:.1}", 20.0 * scale);
        layers.into_iter().map(|(d, o)| view! { <path d=d class="plinth" stroke-width=w.clone() opacity=format!("{o:.2}")/> }).collect_view()
    }
}

pub fn path_d(points: &[(f64, f64)]) -> String {
    points
        .iter()
        .enumerate()
        .map(|(i, p)| format!("{}{:.1},{:.1}", if i == 0 { "M" } else { "L" }, p.0, -p.1))
        .collect::<Vec<_>>()
        .join(" ")
}

#[component]
pub fn TrackReplay(
    data: SessionTrack,
    laps: Vec<Lap>,
    selected: ReadSignal<Vec<u32>>,
    map_view: ReadSignal<MapView>,
    #[prop(into)] on_toggle: Callback<u32>,
    /// The laps finished at the replay clock, for the lap chart and the stints.
    #[prop(optional)]
    set_shown: Option<WriteSignal<Option<Vec<Lap>>>>,
    /// The analysis screen: the map, the running order and the four sector
    /// bests in their own cards, with the map tools. Without it, only the map
    /// and its controls (inside a card of the caller).
    #[prop(optional)]
    set_map_view: Option<WriteSignal<MapView>>,
) -> impl IntoView {
    let SessionTrack {
        track,
        splits,
        splits_estimated,
        note,
    } = data;
    let timelines = build_timelines(&laps, splits);
    let end_ms = timelines.iter().map(|t| t.end_ms()).max().unwrap_or(0);

    // With a chart to drive, open at the end: the chart and the stints show
    // the whole session until the replay is played or moved back.
    let (t_ms, set_t_ms) = signal(if set_shown.is_some() { end_ms } else { 0 });
    let (playing, set_playing) = signal(false);
    let (speed, set_speed) = signal(20u32);

    if let Ok(handle) = set_interval_with_handle(
        move || {
            if playing.get_untracked() {
                let next = t_ms.get_untracked() + (TICK_MS as u32) * speed.get_untracked();
                if next >= end_ms {
                    set_playing.set(false);
                }
                set_t_ms.set(next.min(end_ms));
            }
        },
        Duration::from_millis(TICK_MS),
    ) {
        on_cleanup(move || handle.clear());
    }

    // Redraw the chart and the stints only when a lap ends, not every tick.
    let (laps_s, timelines_s) = (laps.clone(), timelines.clone());
    if let Some(set_shown) = set_shown {
        let shown = Memo::new(move |_| laps_until(&laps_s, &timelines_s, t_ms.get()));
        Effect::new(move |_| set_shown.set(Some(shown.get())));
        on_cleanup(move || set_shown.set(None));
    }

    let bounds = [0.0, splits[0], splits[1], splits[2], 1.0];
    let i = use_i18n();
    let track_c = track.clone();
    let laps_c = laps.clone();
    let timelines_c = timelines.clone();
    let best = Memo::new(move |_| best_sectors_until(&laps_c, &timelines_c, t_ms.get()));
    let best_label = move |k: usize| {
        best.get()[k].map(|b| {
            format!(
                "S{} #{} {}",
                k + 1,
                b.rider_number,
                fmt_lap(Some(b.time_ms)).trim_start_matches("0:")
            )
        })
    };
    let sector_colour = move |k: usize| {
        // The sector takes the colour of the rider holding its best time.
        best.get()[k]
            .map(|b| rider_colour(b.rider_number).to_string())
            .unwrap_or_else(|| "var(--track)".into())
    };

    // a finisher shows the last lap, not one more
    let total = timelines
        .iter()
        .map(|tl| tl.laps_done())
        .max()
        .unwrap_or(0)
        .max(1);
    let timelines_o = timelines.clone();
    let order = Memo::new(move |_| {
        let t = t_ms.get();
        let mut keys: Vec<(u32, (f64, u32))> = timelines_o
            .iter()
            .map(|tl| (tl.rider_number, tl.order_key(t)))
            .collect();
        RiderTimeline::running_order(&mut keys);
        keys.into_iter()
            .map(|(n, (d, _))| {
                let name = timelines_o
                    .iter()
                    .find(|tl| tl.rider_number == n)
                    .map(|tl| tl.rider_name.clone())
                    .unwrap_or_default();
                (n, name, d)
            })
            .collect::<Vec<(u32, String, f64)>>()
    });

    let laps_t = laps.clone();
    // the tyres of a rider on a lap, or on their last lap before it
    let tyres = move |n: u32, lap: u32| {
        laps_t
            .iter()
            .filter(|l| l.rider_number == n && l.lap_number <= lap)
            .max_by_key(|l| l.lap_number)
            .map(|l| (l.front_tyre.clone(), l.rear_tyre.clone()))
            .unwrap_or_default()
    };
    let timelines_g = timelines.clone();
    // Gap to the leader at the rider's last line: the time between the two
    // crossings of that line. A lapped rider shows the laps behind.
    let gap = move |n: u32, lead: u32, t: u32| -> Option<GapTo> {
        let tl = timelines_g.iter().find(|x| x.rider_number == n)?;
        let leader = timelines_g.iter().find(|x| x.rider_number == lead)?;
        let behind = leader.distance_at(t) - tl.distance_at(t);
        if behind >= 1.0 {
            return Some(GapTo::Laps(behind.floor() as u32));
        }
        let k = tl.crossings.partition_point(|p| p.0 <= t).checked_sub(1)?;
        let (at, d) = tl.crossings[k];
        Some(GapTo::Ms(at.saturating_sub(time_at(leader, d)?)))
    };
    let running_lap = move || {
        order
            .get()
            .first()
            .map(|o| (o.2.floor() as u32 + 1).min(total))
            .unwrap_or(1)
    };

    let map = move || {
        let track_c = track_c.clone();
        let track = track.clone();
        view! {
            <div class="map-wrap">
                {move || {
                    let proj = Proj::new(&track, map_view.get());
                    let (view_box, scale) = proj.frame(&track);
                    let sector_paths: Vec<(usize, String, (f64, f64))> = (0..4)
                        .map(|k| {
                            let mid = proj.pt(track.point_at((bounds[k] + bounds[k + 1]) / 2.0));
                            (k, proj.d(&track.slice(bounds[k], bounds[k + 1])), mid)
                        })
                        .collect();
                    let line_marks: Vec<(usize, (f64, f64))> = (0..4).map(|k| (k, proj.pt(track.point_at(bounds[k])))).collect();
                    let track_c = track_c.clone();
                    view! {
                <svg viewBox=view_box class="map" class:iso=proj.is_iso() role="img" aria-label=move || i.t("map.aria_replay")>
                    <defs>
                        <filter id="glow-replay" x="-20%" y="-20%" width="140%" height="140%">
                            <feGaussianBlur in="SourceGraphic" stdDeviation=format!("{:.1}", 4.0 * scale) result="b"/>
                            <feMerge><feMergeNode in="b"/><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
                        </filter>
                    </defs>
                    {proj.plinth(&track, scale)}
                    <path d=proj.d(&track.points) class="track-base" stroke-width=format!("{:.1}", 22.0 * scale)/>
                    {sector_paths.into_iter().map(|(k, d, _mid)| view! {
                        <path d=d.clone() class="sector-glow draw-in" pathLength="1" filter="url(#glow-replay)" stroke=move || sector_colour(k) stroke-width=format!("{:.1}", 9.0 * scale)/>
                        <path d=d class="sector draw-in" pathLength="1" stroke=move || sector_colour(k) stroke-width=format!("{:.1}", 4.0 * scale)>
                            <title>{move || best_label(k).unwrap_or(format!("S{}", k + 1))}</title>
                        </path>
                    }).collect_view()}
                    {line_marks.into_iter().map(|(k, p)| view! {
                        <circle cx=p.0 cy=-p.1 r=format!("{:.1}", if k == 0 { 7.0 } else { 4.5 } * scale)
                            class=if k == 0 { "finish" } else { "split" }>
                            <title>{move || if k == 0 { i.t("map.finish") } else { i.tf("map.sector_start", &[("n", (k + 1).to_string())]) }}</title>
                        </circle>
                    }).collect_view()}
                    {move || {
                        let sel = selected.get();
                        let mut riders = order.get();
                        riders.reverse(); // leader drawn last, on top
                        riders.into_iter().map(|(n, name, d)| {
                            let p = proj.pt(track_c.point_at(d.fract()));
                            let slot = sel.iter().position(|x| *x == n);
                            let r = if slot.is_some() { 11.0 } else { 7.0 } * scale;
                            let fill = rider_colour(n);
                            view! {
                                <g class="rider" on:click=move |_| on_toggle.run(n)>
                                    <circle cx=p.0 cy=-p.1 r=r fill=fill/>
                                    {slot.is_some().then(|| view! {
                                        <text x=p.0 y=-p.1 dy=format!("{:.1}", 4.5 * scale) text-anchor="middle"
                                            font-size=format!("{:.0}", 12.0 * scale) class="rider-num">{n}</text>
                                    })}
                                    <title>{i.tf("map.rider_lap", &[("n", n.to_string()), ("name", name.clone()), ("lap", (d.floor() as u32 + 1).to_string())])}</title>
                                </g>
                            }
                        }).collect_view()
                    }}
                </svg>
                    }
                }}
            </div>
        }
    };
    let controls = move || {
        view! {
            <div class="controls">
                <button class="primary" on:click=move |_| {
                    if t_ms.get_untracked() >= end_ms { set_t_ms.set(0); }
                    set_playing.update(|p| *p = !*p)
                }>{move || if playing.get() { i.t("replay.pause") } else { i.t("replay.play") }}</button>
                <input type="range" min="0" max=end_ms step="100" prop:value=move || t_ms.get()
                    style=move || format!("--p:{:.1}%", f64::from(t_ms.get()) * 100.0 / f64::from(end_ms.max(1)))
                    aria-label=move || i.t("replay.clock")
                    on:input=move |ev| set_t_ms.set(event_target_value(&ev).parse().unwrap_or(0))/>
                <span class="clock" title=move || fmt_clock(end_ms)>{move || fmt_clock(t_ms.get())}</span>
                <select class="chip" aria-label=move || i.t("replay.speed") on:change=move |ev| set_speed.set(event_target_value(&ev).parse().unwrap_or(20))>
                    {SPEEDS.iter().map(|s| view! { <option value=*s selected=*s == 20>{format!("×{s}")}</option> }).collect_view()}
                </select>
            </div>
        }
    };
    let hint = move || {
        format!(
            "{}{}{}",
            i.t("replay.hint"),
            if splits_estimated {
                i.t("replay.hint_splits")
            } else {
                String::new()
            },
            note.clone().unwrap_or_default()
        )
    };

    let Some(set_map_view) = set_map_view else {
        return view! {
            <div class="replay compact">{map()}{controls()}</div>
            <p class="hint">{hint}</p>
        }
        .into_any();
    };
    let tyres_o = tyres.clone();
    view! {
        <section class="card map-card">
            <div class="card-head">
                <span class="label" title=hint.clone()>{move || i.tf("replay.head", &[("n", running_lap().to_string()), ("total", total.to_string())])}</span>
                <div class="map-tools"><crate::MapTools map_view=map_view set_map_view=set_map_view/></div>
            </div>
            {map()}
            {controls()}
        </section>
        <section class="card order-card">
            <div class="card-head">
                <h2>{move || i.t("replay.order")}</h2>
                <span class="label">{move || i.tf("replay.lap_n", &[("n", running_lap().to_string())])}</span>
            </div>
            <ol class="order">
                {move || {
                    let t = t_ms.get();
                    let rows = order.get();
                    let lead = rows.first().map(|r| r.0).unwrap_or(0);
                    rows.into_iter().enumerate().map(|(k, (n, name, d))| {
                        let (f, r) = tyres_o(n, (d.floor() as u32 + 1).min(total));
                        let gap = if k == 0 { i.t("replay.leader") } else { match gap(n, lead, t) {
                            Some(GapTo::Ms(ms)) => format!("+{:.3}", f64::from(ms) / 1000.0),
                            Some(GapTo::Laps(l)) => i.tf("replay.laps_behind", &[("n", l.to_string())]),
                            None => "–".into(),
                        } };
                        view! {
                            <li on:click=move |_| on_toggle.run(n) class:sel=move || selected.get().contains(&n)>
                                <span class="pos">{k + 1}</span>
                                {crate::rider_dot(n)}
                                <span class="name">{format!("#{n} {name}")}</span>
                                <span class="tyres">{crate::tyre_dot(f)}{crate::tyre_dot(r)}</span>
                                <span class="gap">{gap}</span>
                            </li>
                        }
                    }).collect_view()
                }}
            </ol>
        </section>
        <div class="sector-cards">
            {(0..4).map(|k| view! {
                <div class="card sector-card">
                    <span class="label"><i class=format!("sdot s{}", k + 1)></i>
                        {move || match best.get()[k] {
                            Some(b) => i.tf("replay.sector_best", &[("k", (k + 1).to_string()), ("n", b.rider_number.to_string())]),
                            None => format!("S{}", k + 1),
                        }}
                    </span>
                    <b>{move || best.get()[k].map(|b| crate::fmt_sector(b.time_ms)).unwrap_or("–".into())}</b>
                </div>
            }).collect_view()}
        </div>
    }
    .into_any()
}

enum GapTo {
    Ms(u32),
    Laps(u32),
}

/// When the rider reached `d` laps, interpolated between their crossings.
fn time_at(tl: &RiderTimeline, d: f64) -> Option<u32> {
    let c = &tl.crossings;
    let k = c.partition_point(|p| p.1 < d);
    if k >= c.len() {
        return None;
    }
    if k == 0 {
        return Some(c[0].0);
    }
    let (a, b) = (c[k - 1], c[k]);
    let f = (d - a.1) / (b.1 - a.1).max(1e-9);
    Some(a.0 + ((b.0 - a.0) as f64 * f) as u32)
}
