# Import examples

One sample file for every format Kneedown reads, to try the app without a
logger or a timing system, or to check that your own export looks the same.

Everything here is **synthetic**: a made-up ride on the Barcelona layout of
`circuits/es-1991.geojson`, on 14 June 2026, with GPS noise from a fixed seed.
No real rider, no official timing data. The track-day files are made by
`crates/core/examples/make_import_examples.rs`:

```bash
cargo run -p motogp-core --example make_import_examples
```

and `crates/core/tests/import_examples.rs` checks that each one still opens
in its format and gives laps.

## My track day (rider)

Open the app, **My track day**, and drop one or more files on the drop zone
(or click it to pick them). Everything is read in the browser: nothing is
sent to a server.

| File | Format | What it stands for |
|---|---|---|
| [`trackday/phone-1hz.gpx`](trackday/phone-1hz.gpx) | GPX | A phone app recording at 1 Hz: pit exit, out lap and 5 laps, speed in `<extensions><speed>` (m/s). |
| [`trackday/logger.nmea`](trackday/logger.nmea) | NMEA 0183 | Raw `$GPRMC` sentences from a GPS logger, 1 Hz (speed in knots, date in the sentence). |
| [`trackday/vbox-10hz.vbo`](trackday/vbox-10hz.vbo) | VBOX `.vbo` | A 10 Hz logger: `[header]`, `[column names]`, `[data]`, time `hhmmss.sss`, positions in minutes, longitude positive to the west. |
| [`trackday/gps-5hz.csv`](trackday/gps-5hz.csv) | GPS CSV | Any GPS table: a time column (here Unix seconds, so the date is known), `latitude`, `longitude`, speed with its unit in the header. |
| [`trackday/aim-5hz.csv`](trackday/aim-5hz.csv) | AiM CSV | A Race Studio export: `"Format","AiM CSV File"` rows on top, `"Beacon Markers"` (lap ends, seconds from the start), then the samples with a units row. |
| [`trackday/transponder-laps.csv`](trackday/transponder-laps.csv) | Lap list | Lap times without GPS, as a transponder system prints them, with 4 sectors and top speed. Pasting the table in **Paste lap times instead** works too. |
| [`trackday/kneedown-session.json`](trackday/kneedown-session.json) | Kneedown session | One session exported by the app (**Export**), with a filled logbook: tyre pressures, setup clicks, feeling, notes. |
| [`trackday/kneedown-report.pdf`](trackday/kneedown-report.pdf) | Kneedown PDF report | The session report as the app saves it: the session rides along as an attachment (`kneedown-session.json`), so dropping the PDF brings it back whole, map and logbook included. |
| [`trackday/kneedown-report-older.pdf`](trackday/kneedown-report-older.pdf) | Kneedown PDF report, older | A report without attachment, as saved before: rider, circuit, date and laps are read from the page; no map. |
| [`trackday/kneedown-backup.json`](trackday/kneedown-backup.json) | Kneedown backup | A full backup (**My profile, Export my whole logbook**) with a profile and two sessions. |

Notes:

- The file name becomes the circuit name when the **Circuit** field is
  empty: fill it in before dropping to keep all sessions under one circuit.
- The files without a circuit name in them (GPX, NMEA, VBO, CSV) are all on
  the same layout, so **Records on this circuit** compares them and gives medals.
- `kneedown-session.json` and `kneedown-report.pdf` hold the same session
  (same id): dropping one after the other replaces it rather than adding a
  copy.
- `kneedown-backup.json` has **no device key** (`key_seed`): restoring it
  (**My profile, Restore a backup**) only adds its sessions and keeps your own identity.
  A real backup carries the key: keep it private.
- With automatic weather on, the app asks Open-Meteo for the weather of
  14 June 2026 at the circuit: that part is real data.

Older samples, kept where the docs point to them:
[`../trackday-synthetic.gpx`](../trackday-synthetic.gpx) (10 Hz GPX) and
[`../laps-transponder.tsv`](../laps-transponder.tsv) (tab-separated lap list).

## Import page (engineer)

The **Import** page and the import API take a session of laps with tyres,
and circuit layouts. They need the server's `IMPORT_TOKEN`. See
[docs/IMPORT.md](../../docs/IMPORT.md) for every column and field.

| File | Format |
|---|---|
| [`../laps.csv`](../laps.csv) | Laps CSV: one row per lap, sectors, top speed, front and rear compound, tyre age, run. |
| [`../session.json`](../session.json) | The same session as JSON (event, session, laps). |
| [`../../circuits/es-1991.geojson`](../../circuits/es-1991.geojson) | A circuit layout (GeoJSON `LineString`, from the finish line, in race direction). |

```bash
# in the app: Import, paste the token, pick the file
# or from a shell:
curl -X POST "http://localhost:8000/api/import/csv?year=2026&event_name=Example%20test%20day&event_short=CAT&session=TEST" \
  -H "Authorization: Bearer $IMPORT_TOKEN" --data-binary @examples/laps.csv
curl -X POST http://localhost:8000/api/import \
  -H "Authorization: Bearer $IMPORT_TOKEN" -H 'Content-Type: application/json' --data-binary @examples/session.json
# or with the CLI, straight into the database:
cargo run -p motogp-ingest -- import examples/laps.csv --year 2026 --event-name "Example test day" --event-short CAT --session TEST
```

## Live injector (engineer)

[`live/events.ndjson`](live/events.ndjson): what a timing system and two GPS
loggers would push during a session, one JSON event per line (see
[docs/LIVE.md](../../docs/LIVE.md)): `session` (Barcelona, `CAT`), two
`rider` and `tyres`, then 3 laps each of `sector` times and a `position`
every 2 s, `pit` at the end, and `end`.

```bash
# all at once
curl -X POST http://localhost:8000/api/live/events \
  -H "Authorization: Bearer $IMPORT_TOKEN" --data-binary @examples/import/live/events.ndjson
# or through the injector, as your own tool would pipe it
IMPORT_TOKEN=... cargo run -p motogp-ingest -- inject --stdin < examples/import/live/events.ndjson
```

Then open **Analysis, Live**. Sent all at once, the session shows finished
with both riders in the pit; to watch it move, replay a CSV instead:
`motogp-ingest inject --csv examples/laps.csv --event-short CAT --speed 10 --gps-every-ms 500`.
