//! Circuit layouts from OpenStreetMap, downloaded on the user's machine.
//!
//! Asks the Overpass API for the `highway=raceway` ways in a small box,
//! joins them into a graph, and keeps the closed loop whose length is closest
//! to the circuit's official length (so short configurations and the pit lane
//! are left out). The loop is turned in race direction and starts at the
//! middle of the longest straight, an estimate of the finish line.
//!
//! OpenStreetMap data is © OpenStreetMap contributors, under the ODbL.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, bail};
use serde_json::Value;

/// The main Overpass instance and two public mirrors, tried in turn: the
/// instances are often busy (429, 502, 504).
const OVERPASS: [&str; 3] = [
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];
pub const ATTRIBUTION: &str = "© OpenStreetMap contributors (ODbL)";

pub struct LayoutQuery {
    /// south, west, north, east
    pub bbox: [f64; 4],
    pub length_m: f64,
    pub counter_clockwise: bool,
}

/// Circuit Ricardo Tormo, Cheste: 4.005 km, run anticlockwise.
pub const VALENCIA: LayoutQuery = LayoutQuery {
    bbox: [39.476, -0.642, 39.496, -0.613],
    length_m: 4005.0,
    counter_clockwise: true,
};

/// Downloads the raceway ways and builds the layout as a GeoJSON LineString.
pub fn fetch_layout(q: &LayoutQuery) -> anyhow::Result<String> {
    let [s, w, n, e] = q.bbox;
    let query = format!(
        "[out:json][timeout:60];way[\"highway\"=\"raceway\"]({s},{w},{n},{e});out body;>;out skel qt;"
    );
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("kneedown-ingest/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(90))
        .build()?;
    let body = overpass(&client, &query)?;
    let pts = layout_from_overpass(&body, q)?;
    Ok(serde_json::json!({ "type": "LineString", "coordinates": pts.iter().map(|&(x, y)| [round6(x), round6(y)]).collect::<Vec<_>>() }).to_string())
}

/// Each instance twice, with a pause that grows; the first answer wins.
fn overpass(client: &reqwest::blocking::Client, query: &str) -> anyhow::Result<String> {
    let mut errors = Vec::new();
    for (attempt, wait_s) in [0u64, 5, 15].into_iter().enumerate().take(2) {
        for url in OVERPASS {
            if wait_s > 0 {
                std::thread::sleep(std::time::Duration::from_secs(wait_s));
            }
            let host = url.split('/').nth(2).unwrap_or(url);
            match client
                .post(url)
                .form(&[("data", query)])
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .and_then(reqwest::blocking::Response::text)
            {
                // an overloaded instance can answer 200 with a remark and no data
                Ok(body) if body.contains("\"elements\"") => return Ok(body),
                Ok(_) => errors.push(format!("{host}: no data (attempt {})", attempt + 1)),
                Err(e) => {
                    let why = e
                        .status()
                        .map_or_else(|| "unreachable".to_string(), |s| s.to_string());
                    eprintln!("tribute: OpenStreetMap {host}: {why}, trying again");
                    errors.push(format!("{host}: {why}"));
                }
            }
        }
    }
    bail!(
        "OpenStreetMap (Overpass API) unavailable: {}",
        errors.join("; ")
    )
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

fn dist_m(a: (f64, f64), b: (f64, f64)) -> f64 {
    let lat = ((a.1 + b.1) / 2.0).to_radians();
    let dx = (b.0 - a.0).to_radians() * lat.cos() * 6_371_000.0;
    let dy = (b.1 - a.1).to_radians() * 6_371_000.0;
    dx.hypot(dy)
}

fn path_len(pts: &[(f64, f64)]) -> f64 {
    pts.windows(2).map(|w| dist_m(w[0], w[1])).sum()
}

/// A pit lane or paddock road, by its tags.
fn is_pit(tags: Option<&Value>) -> bool {
    let Some(tags) = tags.and_then(Value::as_object) else {
        return false;
    };
    tags.iter().any(|(k, v)| {
        let v = v.as_str().unwrap_or("").to_lowercase();
        k.contains("pit") || v.contains("pit") || v.contains("paddock") || v == "pitlane"
    })
}

/// Pure part of [`fetch_layout`]: Overpass JSON to `[lon, lat]` points,
/// closed loop without the repeated last point.
pub fn layout_from_overpass(json: &str, q: &LayoutQuery) -> anyhow::Result<Vec<(f64, f64)>> {
    let v: Value = serde_json::from_str(json).context("Overpass answer is not JSON")?;
    let elements = v["elements"].as_array().context("no elements")?;
    let mut coord: HashMap<u64, (f64, f64)> = HashMap::new();
    let mut ways: Vec<Vec<u64>> = Vec::new();
    for el in elements {
        match el["type"].as_str() {
            Some("node") => {
                if let (Some(id), Some(lat), Some(lon)) =
                    (el["id"].as_u64(), el["lat"].as_f64(), el["lon"].as_f64())
                {
                    coord.insert(id, (lon, lat));
                }
            }
            Some("way") if !is_pit(el.get("tags")) => {
                let nodes: Vec<u64> = el["nodes"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                if nodes.len() >= 2 {
                    ways.push(nodes);
                }
            }
            _ => {}
        }
    }
    if ways.is_empty() {
        bail!("no raceway found in OpenStreetMap for this area");
    }
    // Junctions: way ends and nodes shared by several ways (or twice by one).
    let mut uses: HashMap<u64, usize> = HashMap::new();
    for w in &ways {
        for n in w {
            *uses.entry(*n).or_default() += 1;
        }
    }
    let junction = |n: u64, w: &[u64], i: usize| i == 0 || i == w.len() - 1 || uses[&n] > 1;
    // Edges between junctions, each with its node list.
    let mut edges: Vec<Vec<u64>> = Vec::new();
    for w in &ways {
        let mut cur = vec![w[0]];
        for (i, &n) in w.iter().enumerate().skip(1) {
            cur.push(n);
            if junction(n, w, i) {
                edges.push(std::mem::replace(&mut cur, vec![n]));
            }
        }
    }
    let pt = |n: &u64| coord.get(n).copied();
    let edge_len: Vec<f64> = edges
        .iter()
        .map(|e| {
            e.iter()
                .map(pt)
                .collect::<Option<Vec<_>>>()
                .map_or(f64::INFINITY, |p| path_len(&p))
        })
        .collect();
    let mut adj: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        adj.entry(e[0]).or_default().push(i);
        adj.entry(*e.last().unwrap()).or_default().push(i);
    }
    if edges.len() > 400 {
        bail!("too many raceway pieces ({}) to search", edges.len());
    }
    // Every simple cycle, by depth-first search; keep the closest in length.
    let mut best: Option<(f64, Vec<usize>, u64)> = None;
    let mut budget = 2_000_000usize;
    let mut starts: Vec<u64> = adj.keys().copied().collect();
    starts.sort_unstable();
    for &start in &starts {
        let mut stack = vec![(start, Vec::<usize>::new(), HashSet::from([start]), 0.0f64)];
        while let Some((node, path, seen, len)) = stack.pop() {
            budget = budget.saturating_sub(1);
            if budget == 0 {
                break;
            }
            if len > q.length_m * 1.2 {
                continue;
            }
            for &ei in adj.get(&node).into_iter().flatten() {
                if path.contains(&ei) {
                    continue;
                }
                let e = &edges[ei];
                let next = if e[0] == node {
                    *e.last().unwrap()
                } else {
                    e[0]
                };
                let l = len + edge_len[ei];
                if next == start && !path.is_empty()
                    || (next == start && e[0] == *e.last().unwrap())
                {
                    let mut p = path.clone();
                    p.push(ei);
                    let off = (l - q.length_m).abs();
                    if best.as_ref().is_none_or(|b| off < b.0) {
                        best = Some((off, p, start));
                    }
                } else if next > start && !seen.contains(&next) {
                    // only cycles whose smallest junction is `start`: each once
                    let mut p = path.clone();
                    p.push(ei);
                    let mut s = seen.clone();
                    s.insert(next);
                    stack.push((next, p, s, l));
                }
            }
        }
    }
    let (off, cycle, start) = best.context("the raceways do not form a closed loop")?;
    if off > q.length_m * 0.06 {
        bail!(
            "closest loop is {:.0} m long, expected about {:.0} m",
            q.length_m + off,
            q.length_m
        );
    }
    // Walk the cycle into points.
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut node = start;
    for ei in cycle {
        let e = &edges[ei];
        let seq: Vec<u64> = if e[0] == node {
            e.clone()
        } else {
            e.iter().rev().copied().collect()
        };
        node = *seq.last().unwrap();
        for n in &seq[usize::from(!pts.is_empty())..] {
            pts.push(pt(n).context("missing node")?);
        }
    }
    if pts.first() == pts.last() {
        pts.pop();
    }
    orient(&mut pts, q.counter_clockwise);
    Ok(start_on_main_straight(pts))
}

/// Positive when the loop runs anticlockwise on the map.
fn signed_area(pts: &[(f64, f64)]) -> f64 {
    let lat = pts[0].1.to_radians().cos();
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.0 * lat * b.1 - b.0 * lat * a.1
        })
        .sum::<f64>()
        / 2.0
}

fn orient(pts: &mut [(f64, f64)], ccw: bool) {
    if (signed_area(pts) > 0.0) != ccw {
        pts.reverse();
    }
}

/// Rotates the loop to start at the middle of its longest straight (path no
/// more than 1 % longer than the chord), the usual place of the finish line.
fn start_on_main_straight(pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let n = pts.len();
    let mut best = (0.0, 0usize, 1usize);
    for i in 0..n {
        let mut along = 0.0;
        for k in 1..n {
            let j = (i + k) % n;
            along += dist_m(pts[(i + k - 1) % n], pts[j]);
            if along > dist_m(pts[i], pts[j]) * 1.01 {
                break;
            }
            if along > best.0 {
                best = (along, i, k);
            }
        }
    }
    let (len, i, k) = best;
    // walk half the straight from its start and split the segment there
    let mut left = len / 2.0;
    for s in 0..k {
        let (a, b) = (pts[(i + s) % n], pts[(i + s + 1) % n]);
        let d = dist_m(a, b);
        if left <= d && d > 0.0 {
            let t = left / d;
            let mid = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let mut out = vec![mid];
            out.extend((1..=n).map(|m| pts[(i + s + m) % n]));
            out.dedup();
            return out;
        }
        left -= d;
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// metres east/north of a point near Cheste to lon/lat
    fn ll(x: f64, y: f64) -> (f64, f64) {
        let lat0: f64 = 39.486;
        (
            -0.63 + (x / (6_371_000.0 * lat0.to_radians().cos())).to_degrees(),
            lat0 + (y / 6_371_000.0).to_degrees(),
        )
    }

    fn overpass(nodes: &[(u64, f64, f64)], ways: &[(&[u64], Value)]) -> String {
        let mut el: Vec<Value> = ways
            .iter()
            .enumerate()
            .map(|(i, (n, tags))| serde_json::json!({"type":"way","id":i+1,"nodes":n,"tags":tags}))
            .collect();
        for &(id, x, y) in nodes {
            let (lon, lat) = ll(x, y);
            el.push(serde_json::json!({"type":"node","id":id,"lat":lat,"lon":lon}));
        }
        serde_json::json!({ "elements": el }).to_string()
    }

    #[test]
    fn keeps_the_full_loop_without_pit_lane_or_short_cut() {
        // 1000 x 500 m rectangle (3000 m), drawn clockwise in two ways, with a
        // short cut at x = 500 (2000 m loop) and a pit lane along the bottom.
        let nodes = [
            (1, 0.0, 0.0),
            (2, 500.0, 0.0),
            (3, 1000.0, 0.0),
            (4, 1000.0, 500.0),
            (5, 500.0, 500.0),
            (6, 0.0, 500.0),
            (7, 100.0, -20.0),
            (8, 900.0, -20.0),
        ];
        let raceway = serde_json::json!({"highway":"raceway"});
        let json = overpass(
            &nodes,
            &[
                (&[1, 6, 5, 4], raceway.clone()),
                (&[4, 3, 2, 1], raceway.clone()),
                (
                    &[2, 5],
                    serde_json::json!({"highway":"raceway","name":"short cut"}),
                ),
                (
                    &[1, 7, 8, 3],
                    serde_json::json!({"highway":"raceway","name":"Pit Lane"}),
                ),
            ],
        );
        let q = LayoutQuery {
            bbox: [0.0; 4],
            length_m: 3000.0,
            counter_clockwise: true,
        };
        let pts = layout_from_overpass(&json, &q).unwrap();
        let mut closed = pts.clone();
        closed.push(pts[0]);
        assert!(
            (path_len(&closed) - 3000.0).abs() < 1.0,
            "{}",
            path_len(&closed)
        );
        assert!(signed_area(&pts) > 0.0, "anticlockwise");
        // starts mid-way along a 1000 m side, running east on the bottom one
        let (x0, y0) = pts[0];
        let (cx, cy) = ll(500.0, 0.0);
        let (tx, ty) = ll(500.0, 500.0);
        assert!(dist_m((x0, y0), (cx, cy)) < 1.0 || dist_m((x0, y0), (tx, ty)) < 1.0);
    }

    #[test]
    fn refuses_a_loop_of_the_wrong_length() {
        let nodes = [
            (1, 0.0, 0.0),
            (2, 100.0, 0.0),
            (3, 100.0, 100.0),
            (4, 0.0, 100.0),
        ];
        let json = overpass(
            &nodes,
            &[(&[1, 2, 3, 4, 1], serde_json::json!({"highway":"raceway"}))],
        );
        let q = LayoutQuery {
            bbox: [0.0; 4],
            length_m: 4005.0,
            counter_clockwise: true,
        };
        assert!(layout_from_overpass(&json, &q).is_err());
    }
}
