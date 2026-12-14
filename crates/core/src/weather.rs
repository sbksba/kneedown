//! Weather of a session, read from Open-Meteo (open-meteo.com, data under
//! CC BY 4.0) for the circuit's position and the hours the rider was out:
//! air temperature, wind, gusts and rain. The browser fetches it; this
//! module builds the request and reads the answer.

use serde::{Deserialize, Serialize};

/// Weather over the hours of a session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weather {
    /// Mean, lowest and highest air temperature, °C.
    pub air_c: Option<f32>,
    pub air_min_c: Option<f32>,
    pub air_max_c: Option<f32>,
    /// Mean wind and strongest gust at 10 m, km/h.
    pub wind_kmh: Option<f32>,
    pub gust_kmh: Option<f32>,
    /// Where the wind comes from, degrees (0 = north).
    pub wind_from_deg: Option<f32>,
    /// Rain and showers over the hours, mm.
    pub rain_mm: Option<f32>,
    /// Worst WMO weather code over the hours.
    pub code: Option<u16>,
    /// Hours used, UTC, `[from, to)`.
    pub hours_utc: (u8, u8),
    /// "Open-Meteo", for the attribution.
    pub source: String,
}

/// Daytime hours (UTC) used when the session's own hours are unknown.
pub const DAYTIME_UTC: (f32, f32) = (8.0, 18.0);

const HOURLY: &str =
    "temperature_2m,precipitation,wind_speed_10m,wind_gusts_10m,wind_direction_10m,weather_code";

fn days(date: &str) -> Option<i64> {
    let mut p = date.trim().splitn(3, '-').map(|x| x.parse::<i64>());
    let (y, m, d) = (p.next()?.ok()?, p.next()?.ok()?, p.next()?.ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // days from civil (Howard Hinnant)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}

/// The request for a session on `date` (`YYYY-MM-DD`) at `(lon, lat)`,
/// knowing `today`. `None` for a date in the future or unreadable. The
/// position is rounded to about a kilometre: enough for the weather, and
/// it says no more than which circuit.
pub fn request_url(lon: f64, lat: f64, date: &str, today: &str) -> Option<String> {
    let (d, t) = (days(date)?, days(today)?);
    if d > t || !lat.is_finite() || !lon.is_finite() {
        return None;
    }
    // the forecast API keeps about three months; older days come from the
    // archive of past forecasts (from 2022)
    let host = if t - d <= 85 {
        "https://api.open-meteo.com/v1/forecast"
    } else {
        "https://historical-forecast-api.open-meteo.com/v1/forecast"
    };
    Some(format!(
        "{host}?latitude={lat:.2}&longitude={lon:.2}&start_date={date}&end_date={date}&hourly={HOURLY}&timezone=GMT&wind_speed_unit=kmh"
    ))
}

#[derive(Deserialize)]
struct Answer {
    hourly: Hourly,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f32>>,
    precipitation: Vec<Option<f32>>,
    wind_speed_10m: Vec<Option<f32>>,
    wind_gusts_10m: Vec<Option<f32>>,
    wind_direction_10m: Vec<Option<f32>>,
    weather_code: Vec<Option<u16>>,
}

/// Reads Open-Meteo's answer over the hours `[from, to]` (UTC, hours of
/// the day); the session's last hour counts.
pub fn from_open_meteo(json: &str, hours_utc: (f32, f32)) -> Result<Weather, String> {
    let a: Answer = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let h = a.hourly;
    let from = hours_utc.0.floor().clamp(0.0, 23.0) as u8;
    let to = (hours_utc.1.ceil().clamp(1.0, 24.0) as u8).max(from + 1);
    let picked: Vec<usize> = h
        .time
        .iter()
        .enumerate()
        .filter_map(|(k, t)| {
            let hour: u8 = t.split_once('T')?.1.get(..2)?.parse().ok()?;
            (hour >= from && hour < to).then_some(k)
        })
        .collect();
    let vals = |v: &Vec<Option<f32>>| -> Vec<f32> {
        picked
            .iter()
            .filter_map(|&k| v.get(k).copied().flatten())
            .collect()
    };
    let mean = |v: &[f32]| (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32);
    let max = |v: &[f32]| v.iter().copied().reduce(f32::max);
    let min = |v: &[f32]| v.iter().copied().reduce(f32::min);
    let temp = vals(&h.temperature_2m);
    if temp.is_empty() {
        return Err("no hourly data for these hours".into());
    }
    let wind = vals(&h.wind_speed_10m);
    let rain = vals(&h.precipitation);
    // wind direction: mean of unit vectors, weighted by speed
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for &k in &picked {
        if let (Some(Some(d)), Some(Some(s))) =
            (h.wind_direction_10m.get(k), h.wind_speed_10m.get(k))
        {
            sx += d.to_radians().sin() * s;
            sy += d.to_radians().cos() * s;
        }
    }
    let wind_from_deg =
        (sx != 0.0 || sy != 0.0).then(|| (sx.atan2(sy).to_degrees() + 360.0) % 360.0);
    Ok(Weather {
        air_c: mean(&temp),
        air_min_c: min(&temp),
        air_max_c: max(&temp),
        wind_kmh: mean(&wind),
        gust_kmh: max(&vals(&h.wind_gusts_10m)),
        wind_from_deg,
        rain_mm: (!rain.is_empty()).then(|| rain.iter().sum()),
        code: picked
            .iter()
            .filter_map(|&k| h.weather_code.get(k).copied().flatten())
            .max_by_key(|c| severity(*c)),
        hours_utc: (from, to),
        source: "Open-Meteo".into(),
    })
}

/// Rank of a WMO code: rain beats cloud, storm beats rain.
fn severity(code: u16) -> u16 {
    match code {
        95..=99 => 60,
        71..=77 | 85 | 86 => 50,
        61..=67 | 80..=82 => 40,
        51..=57 => 30,
        45 | 48 => 20,
        _ => code.min(10),
    }
}

/// A word for the sky, as an i18n key suffix: clear, cloudy, fog, drizzle,
/// rain, snow, storm.
pub fn sky(code: u16) -> &'static str {
    match code {
        0 | 1 => "clear",
        2 | 3 => "cloudy",
        45 | 48 => "fog",
        51..=57 => "drizzle",
        61..=67 | 80..=82 => "rain",
        71..=77 | 85 | 86 => "snow",
        95..=99 => "storm",
        _ => "cloudy",
    }
}

/// Compass point for a wind direction: N, NE, E...
pub fn compass(deg: f32) -> &'static str {
    const P: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    P[(((deg.rem_euclid(360.0) + 22.5) / 45.0) as usize) % 8]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> String {
        let time: Vec<String> = (0..24)
            .map(|h| format!("\"2026-05-12T{h:02}:00\""))
            .collect();
        let temp: Vec<String> = (0..24).map(|h| format!("{}", 10 + h / 2)).collect();
        let rain: Vec<&str> = (0..24)
            .map(|h| if h == 15 { "1.5" } else { "0.0" })
            .collect();
        let code: Vec<&str> = (0..24).map(|h| if h == 15 { "61" } else { "2" }).collect();
        format!(
            r#"{{"latitude":44.0,"hourly":{{"time":[{}],"temperature_2m":[{}],"precipitation":[{}],"wind_speed_10m":[{}],"wind_gusts_10m":[{}],"wind_direction_10m":[{}],"weather_code":[{}]}}}}"#,
            time.join(","),
            temp.join(","),
            rain.join(","),
            vec!["10"; 24].join(","),
            (0..24).map(|h| h.to_string()).collect::<Vec<_>>().join(","),
            vec!["270"; 24].join(","),
            code.join(","),
        )
    }

    #[test]
    fn reads_the_hours_of_the_session() {
        let w = from_open_meteo(&answer(), (13.4, 15.2)).unwrap();
        assert_eq!(w.hours_utc, (13, 16));
        // hours 13, 14, 15: 16, 17, 17 °C
        assert_eq!(w.air_min_c, Some(16.0));
        assert_eq!(w.air_max_c, Some(17.0));
        assert_eq!(w.gust_kmh, Some(15.0));
        assert_eq!(w.rain_mm, Some(1.5));
        assert_eq!(w.code, Some(61));
        assert_eq!(sky(w.code.unwrap()), "rain");
        assert_eq!(compass(w.wind_from_deg.unwrap()), "W");
        // a session ending exactly on the hour does not take the next one
        assert_eq!(
            from_open_meteo(&answer(), (9.0, 11.0)).unwrap().hours_utc,
            (9, 11)
        );
        assert!(from_open_meteo("{}", (9.0, 10.0)).is_err());
    }

    #[test]
    fn picks_the_api_by_age_and_refuses_the_future() {
        let u = request_url(4.4567, 44.0912, "2026-12-01", "2026-12-14").unwrap();
        assert!(
            u.starts_with("https://api.open-meteo.com/v1/forecast?latitude=44.09&longitude=4.46")
        );
        assert!(u.contains("start_date=2026-12-01&end_date=2026-12-01"));
        let old = request_url(4.4, 44.0, "2025-06-01", "2026-12-14").unwrap();
        assert!(old.starts_with("https://historical-forecast-api.open-meteo.com/"));
        assert!(request_url(4.4, 44.0, "2026-12-15", "2026-12-14").is_none());
        assert!(request_url(4.4, 44.0, "soon", "2026-12-14").is_none());
        assert_eq!(compass(350.0), "N");
        assert_eq!(compass(135.0), "SE");
    }
}
