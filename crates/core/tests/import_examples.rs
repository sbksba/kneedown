//! Every file of `examples/import/` opens in the app: each track-day file is
//! read in its own format and gives timed laps, and the engineer and live
//! samples still parse. Regenerate the track-day files with
//! `cargo run -p motogp-core --example make_import_examples`.

use motogp_core::profile::Backup;
use motogp_core::trackday::{analyse, parse};

macro_rules! example {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../examples/import/", $path)),
        )
    };
}

#[test]
fn every_track_day_example_gives_laps_in_its_format() {
    for ((name, text), format, laps) in [
        (example!("trackday/phone-1hz.gpx"), "GPX", 5),
        (example!("trackday/logger.nmea"), "NMEA", 3),
        (example!("trackday/vbox-10hz.vbo"), "VBO", 2),
        (example!("trackday/gps-5hz.csv"), "GPS CSV", 2),
        (example!("trackday/aim-5hz.csv"), "AiM CSV", 2),
        (example!("trackday/transponder-laps.csv"), "Lap list", 6),
    ] {
        let p = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(p.format, format, "{name}");
        let td = analyse(&p, 1, "Example Rider").unwrap_or_else(|e| panic!("{name}: {e}"));
        let timed = td.laps.len();
        assert!(
            timed >= laps,
            "{name}: {timed} laps, expected at least {laps}"
        );
        let best = td.laps.iter().filter_map(|l| l.lap_time_ms).min().unwrap();
        assert!(
            (120_000..170_000).contains(&best),
            "{name}: best lap {best} ms"
        );
        if format != "Lap list" {
            assert_eq!(td.date.as_deref(), Some("2026-06-14"), "{name}");
        }
    }
}

#[test]
fn our_own_json_examples_restore() {
    let (_, one) = example!("trackday/kneedown-session.json");
    let b = Backup::parse(one).expect("single session export");
    assert_eq!(b.sessions.len(), 1);
    assert!(b.sessions[0].logbook.is_some());

    let (_, all) = example!("trackday/kneedown-backup.json");
    let b = Backup::parse(all).expect("backup");
    assert_eq!(b.sessions.len(), 2);
    // no device key in the example: restoring it keeps the user's identity
    assert!(b.key_seed.is_none());
    assert_eq!(b.profile.unwrap().name, "Example Rider");
}

#[test]
fn live_example_is_valid_ndjson_events() {
    let (_, text) = example!("live/events.ndjson");
    let mut sectors = 0;
    for (n, line) in text.lines().enumerate() {
        let e: motogp_core::push::LiveEvent =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("line {}: {e}", n + 1));
        if matches!(e, motogp_core::push::LiveEvent::Sector { .. }) {
            sectors += 1;
        }
    }
    assert_eq!(sectors, 24, "2 riders x 3 laps x 4 sectors");
}

#[test]
fn our_pdf_reports_read_back() {
    use motogp_core::report::{ReadReport, read_report};
    // the browser reads files as text, binary bytes replaced
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let attached = include_bytes!("../../../examples/import/trackday/kneedown-report.pdf");
    let older = include_bytes!("../../../examples/import/trackday/kneedown-report-older.pdf");
    let (_, json) = example!("trackday/kneedown-session.json");
    let session = Backup::parse(json).unwrap().sessions.remove(0);
    assert_eq!(
        read_report(&text(attached)),
        Some(ReadReport::Attached(session.clone()))
    );
    let Some(ReadReport::Table(t)) = read_report(&text(older)) else {
        panic!("older report not read");
    };
    assert_eq!(t.laps.len(), session.laps.len());
    assert_eq!(t.date, session.date);
    assert_eq!(t.circuit, session.circuit);
}
