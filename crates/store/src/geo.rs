//! Circuit layouts as GeoJSON: one LineString (or the first LineString
//! feature of a FeatureCollection) in WGS84 `[lon, lat]`, starting on the
//! finish line and running in race direction.

use anyhow::{Context, bail};
use motogp_core::track::Track;
use serde_json::Value;

fn line(v: &Value) -> Option<&Vec<Value>> {
    match v["type"].as_str()? {
        "LineString" => v["coordinates"].as_array(),
        "Feature" => line(&v["geometry"]),
        "FeatureCollection" => v["features"].as_array()?.iter().find_map(line),
        _ => None,
    }
}

/// Returns the layout as a bare LineString, reversed if asked, so stored
/// layouts are always in race direction.
pub fn normalized_line_string(geojson: &str, reverse: bool) -> anyhow::Result<String> {
    let v: Value = serde_json::from_str(geojson).context("not valid JSON")?;
    let mut coords = line(&v).context("no LineString found")?.clone();
    if reverse {
        coords.reverse();
    }
    Ok(serde_json::json!({ "type": "LineString", "coordinates": coords }).to_string())
}

/// Parses and checks a layout. `name` falls back on the feature's `Name`/`name` property.
pub fn track_from_geojson(
    id: &str,
    name: Option<&str>,
    geojson: &str,
    reverse: bool,
) -> anyhow::Result<Track> {
    let v: Value = serde_json::from_str(geojson).context("not valid JSON")?;
    let coords = line(&v)
        .context("no LineString found (expected a LineString, Feature or FeatureCollection)")?;
    let mut pts: Vec<(f64, f64)> = coords
        .iter()
        .map(|c| Some((c.get(0)?.as_f64()?, c.get(1)?.as_f64()?)))
        .collect::<Option<_>>()
        .context("coordinates must be [lon, lat] numbers")?;
    if pts.len() < 10 {
        bail!("a circuit needs at least 10 points, got {}", pts.len());
    }
    if pts
        .iter()
        .any(|(lon, lat)| lon.abs() > 180.0 || lat.abs() > 90.0)
    {
        bail!("coordinates out of range: expected WGS84 [lon, lat]");
    }
    if reverse {
        pts.reverse();
    }
    let fallback = v["features"][0]["properties"]["Name"]
        .as_str()
        .or(v["properties"]["name"].as_str())
        .or(v["features"][0]["properties"]["name"].as_str())
        .unwrap_or(id);
    let track = Track::from_lon_lat(id, name.unwrap_or(fallback), &pts);
    if !(500.0..=30_000.0).contains(&track.length_m) {
        bail!(
            "layout is {:.0} m long: expected a circuit between 0.5 and 30 km",
            track.length_m
        );
    }
    Ok(track)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(n: usize) -> String {
        // ~1.1 km radius circle near Mugello
        let pts: Vec<String> = (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                format!(
                    "[{:.6},{:.6}]",
                    11.37 + 0.014 * a.cos(),
                    43.99 + 0.01 * a.sin()
                )
            })
            .collect();
        format!(
            r#"{{"type":"Feature","properties":{{"name":"Ring"}},"geometry":{{"type":"LineString","coordinates":[{}]}}}}"#,
            pts.join(",")
        )
    }

    #[test]
    fn accepts_feature_and_rejects_bad_input() {
        let t = track_from_geojson("RNG", None, &ring(60), false).unwrap();
        assert_eq!(t.name, "Ring");
        assert!((6_000.0..8_000.0).contains(&t.length_m), "{}", t.length_m);
        assert!(
            track_from_geojson("X", None, &ring(5), false)
                .unwrap_err()
                .to_string()
                .contains("10 points")
        );
        assert!(
            track_from_geojson("X", None, r#"{"type":"Point","coordinates":[0,0]}"#, false)
                .is_err()
        );
    }
}
