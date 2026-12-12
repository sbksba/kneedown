//! Synthetic demo data for development without network access.
//! Riders, times and tyre choices are made up: these are NOT real results.

use motogp_core::Lap;
use motogp_store::rusqlite::Connection;
use rand::{rngs::StdRng, RngExt, SeedableRng};
use rand_distr::{Distribution, Normal};

use motogp_store::{self as db, EventRow, SessionRow};

// (number, name, team, front, rear, gap to fastest in s, drop-off in ms/lap)
const RIDERS: &[(u32, &str, &str, &str, &str, f64, f64)] = &[
    (
        1,
        "Rider A",
        "Team Red",
        "Slick-Medium",
        "Slick-Soft",
        0.00,
        55.0,
    ),
    (
        2,
        "Rider B",
        "Team Red",
        "Slick-Hard",
        "Slick-Medium",
        0.15,
        30.0,
    ),
    (
        3,
        "Rider C",
        "Team Blue",
        "Slick-Medium",
        "Slick-Medium",
        0.10,
        38.0,
    ),
    (
        4,
        "Rider D",
        "Team Blue",
        "Slick-Hard",
        "Slick-Soft",
        0.25,
        62.0,
    ),
    (
        5,
        "Rider E",
        "Team Green",
        "Slick-Medium",
        "Slick-Medium",
        0.35,
        40.0,
    ),
    (
        6,
        "Rider F",
        "Team Green",
        "Slick-Soft",
        "Slick-Soft",
        0.40,
        85.0,
    ),
];
const BASE_LAP_MS: f64 = 113_500.0;

pub fn load(conn: &mut Connection) -> anyhow::Result<()> {
    let mut rng = StdRng::seed_from_u64(42);
    let noise = Normal::new(0.0, 180.0)?;
    db::upsert_event(
        conn,
        &EventRow {
            id: "demo-event",
            year: 2099,
            name: "Demo Grand Prix (synthetic data)",
            short_name: Some("DEMO"),
            circuit: Some("Demo Circuit"),
            date_start: Some("2099-03-01"),
        },
    )?;
    for (session_id, kind, n_laps) in [("demo-rac", "RAC", 22u32), ("demo-spr", "SPR", 11)] {
        let mut laps = Vec::new();
        for &(number, name, team, front, rear, gap_s, drop) in RIDERS {
            for lap in 1..=n_laps {
                let mut t =
                    BASE_LAP_MS + gap_s * 1000.0 + drop * lap as f64 + noise.sample(&mut rng);
                if lap == 1 {
                    t += 2_800.0; // standing start
                }
                if rng.random_bool(0.015) {
                    t += 4_000.0; // a moment, a run wide
                }
                // Each rider is strong in different sectors (offsets sum to zero).
                let bias = [
                    [-120.0, 60.0, 90.0, -30.0],
                    [80.0, -110.0, 0.0, 30.0],
                    [40.0, 30.0, -150.0, 80.0],
                ][(number as usize) % 3];
                let mut s = [0.24, 0.27, 0.26, 0.23].map(|f| t * f);
                for (k, v) in s.iter_mut().enumerate() {
                    *v += bias[k] + noise.sample(&mut rng) * 0.3;
                }
                let s = s.map(|v| v as u32);
                let ms: u32 = s.iter().sum();
                laps.push(Lap {
                    rider_number: number,
                    rider_name: name.into(),
                    team: Some(team.into()),
                    lap_number: lap,
                    lap_time_ms: Some(ms),
                    sectors_ms: s.map(Some),
                    top_speed_kmh: Some(rng.random_range(338.0..352.0)),
                    front_tyre: Some(front.into()),
                    rear_tyre: Some(rear.into()),
                    front_tyre_age: Some(0),
                    rear_tyre_age: Some(0),
                    run_number: Some(1),
                    is_cancelled: rng.random_bool(0.02), // track limits
                    is_pit: false,
                });
            }
        }
        db::replace_session(
            conn,
            &SessionRow {
                id: session_id,
                event_id: "demo-event",
                category: "motogp",
                kind,
                date: None,
                analysis_url: None,
            },
            &laps,
        )?;
    }
    Ok(())
}
