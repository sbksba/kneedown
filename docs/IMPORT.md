# Bringing your own data

The app reads one SQLite database. You can fill it with official MotoGP timing (`motogp-ingest official`) or with **your own data**: test days, another championship, a simulator, your team's logger. Three formats are accepted, each through the web page (**Import** tab), the HTTP API or the command line.

| What | Format | Web / HTTP | Command line |
|---|---|---|---|
| Laps of one session | CSV | `POST /api/import/csv?...` | `motogp-ingest import laps.csv --year … --event-name … --session …` |
| Laps of one session | JSON | `POST /api/import` | `motogp-ingest import session.json` |
| Circuit layout | GeoJSON | `PUT /api/circuits/{EVENT_SHORT}` | `motogp-ingest circuit layout.geojson --event-short …` |
| Remove a session | – | `DELETE /api/sessions/{id}` | `motogp-ingest delete <session id>` |

Working examples: [`examples/laps.csv`](../examples/laps.csv), [`examples/session.json`](../examples/session.json). Samples of every format the app reads, track-day files and live events included: [`examples/import/`](../examples/import/README.md).

## Identity and replacement

- An **event** is identified by `year` + `short_name` (or `name` when there is no short name): `2026` + `JER` gives the id `2026-jer`. Importing again with the same pair updates that event.
- A **session** is identified by its event + `kind`: `2026-jer-test`. Importing a session **replaces all its laps**, so re-running an import is safe.
- You can set your own `id` for either in the JSON format.
- `short_name` also selects the **circuit layout**: an imported layout for that code first, then the bundled ones (`circuits/index.json`, e.g. `QAT`/`LOS`, `ITA`/`MUG`, `MAL`/`SEP`). `GET /api/circuits` lists the codes that have a layout.

## Laps: CSV

One row per lap, header row required, comma or semicolon separated. Columns can come in any order. Only the first three are required.

| Column | Required | Example | Notes |
|---|---|---|---|
| `rider_number` | yes | `93` | whole number |
| `lap_number` | yes | `5` | starts at 1; a (rider, lap) pair appears once |
| `lap_time` | yes | `1'53.456` | see *Times* |
| `rider_name` | | `Test Rider` | defaults to `#93` |
| `team` | | `My Team` | |
| `s1` `s2` `s3` `s4` | | `29.100` | the 4 sector times; they should add up to the lap time (a warning otherwise) |
| `top_speed_kmh` | | `341.5` | |
| `front_tyre` `rear_tyre` | | `Medium` | free text; `Soft`, `Medium`, `Hard` (or `Slick-Soft`...) get the usual colours |
| `front_tyre_age` `rear_tyre_age` | | `0` | laps on the tyre at the start of the run; 0 = new |
| `run_number` | | `2` | groups laps into runs (stints); without it, runs split when the tyre pair changes or after a pit lap |
| `cancelled` | | `yes` | lap time cancelled (track limits...): left out of pace and bests |
| `pit` | | `1` | lap ending in the pit lane |

**Times** are read as `M'SS.mmm` (`1'53.456`), seconds with a decimal point (`113.456`), or whole milliseconds (`113456`). An empty cell means unknown.

**Booleans** (`cancelled`, `pit`): `1 true yes y *` (or `P` for pit) are true; empty, `0 false no n` are false.

The event and session come next to the file: query parameters on the HTTP call, flags on the command line, form fields on the web page.

| Parameter | Required | Example |
|---|---|---|
| `year` | yes | `2026` |
| `event_name` | yes | `Jerez private test` |
| `session` | yes | `RAC`, `SPR`, `Q2`, `FP1`, `TEST`… |
| `event_short` | | `JER` (strongly recommended: it picks the circuit layout) |
| `event_date` | | `2026-02-10` (sorts events) |
| `category` | | `motogp` (default), `moto2`, or your own |

```bash
curl -X POST "http://localhost:8000/api/import/csv?year=2026&event_name=Jerez%20test&event_short=JER&session=TEST" \
  -H "Authorization: Bearer $IMPORT_TOKEN" -H "Content-Type: text/csv" \
  --data-binary @examples/laps.csv
```

## Laps: JSON

The same data, with the event and session inside. Laps use the shape the API returns (`GET /api/sessions/{id}/laps`): times in **milliseconds**, sectors as an array of 4 (each may be `null`). Every lap field other than `rider_number` and `lap_number` is optional.

```json
{
  "event":   { "year": 2026, "name": "Jerez private test", "short_name": "JER", "date_start": "2026-02-10" },
  "session": { "kind": "TEST", "category": "motogp" },
  "laps": [
    { "rider_number": 7, "rider_name": "Test Rider", "team": "My Team", "lap_number": 1,
      "lap_time_ms": 113800, "sectors_ms": [29100, 28200, 29600, 26900], "top_speed_kmh": 341.5,
      "front_tyre": "Medium", "rear_tyre": "Soft", "front_tyre_age": 0, "rear_tyre_age": 0,
      "run_number": 1, "is_cancelled": false, "is_pit": false }
  ]
}
```

```bash
curl -X POST http://localhost:8000/api/import -H "Authorization: Bearer $IMPORT_TOKEN" \
  -H "Content-Type: application/json" --data-binary @examples/session.json
```

## Circuit layout: GeoJSON

A `LineString` (alone, in a `Feature`, or the first one of a `FeatureCollection`) of WGS84 `[longitude, latitude]` points:

- at least 10 points, total length between 0.5 and 30 km;
- **starting on the finish line and running in race direction** (use `reverse` if your line runs the other way);
- closed or not: the app closes the loop.

Options: `name`, `reverse=true`, `note`, and `splits`: where sectors 2, 3 and 4 start, as fractions of the lap (`0.27,0.52,0.78`). Without `splits`, the sector lines are estimated from the sector times of the fastest lap, which is approximate.

```bash
curl -X PUT "http://localhost:8000/api/circuits/JER?name=Circuito%20de%20Jerez&splits=0.27,0.52,0.78" \
  -H "Authorization: Bearer $IMPORT_TOKEN" --data-binary @jerez.geojson
```

Where to get a layout: OpenStreetMap ways tagged `highway=raceway` (export them with a tool such as overpass-turbo), your own GPS logger, or a hand trace in geojson.io.

## Errors

Invalid input is refused with HTTP 400 and a message naming the line and column (`line 12: lap_time: bad time "1:53,4"`). Nothing is written when the import fails. Suspicious but storable data (sectors not adding up to the lap time, a 3-second lap) is stored and listed under `warnings`.

## Access

Writes are off unless the server has `IMPORT_TOKEN` set (16 characters or more). Every write then needs `Authorization: Bearer <token>`. The web page asks for the token and does not store it. `READ_ONLY=true` opens the database read-only for a public deployment. The command line writes straight to the database file and needs no token.

## Where it lives in the code

`crates/store/src/import.rs` (CSV and JSON), `crates/store/src/geo.rs` (GeoJSON). Their tests use the examples above.
