# Live data injection

The public MotoGP live feed only gives laps, last lap and gaps. A team, a
test or a sim setup usually has better: a timing system with sector times, a
GPS logger on the bike. Push that to the server and the **Live** map shows it
as it happens: sectors coloured by the rider holding the fastest time, riders
placed from their GPS fixes, gaps, tyres.

![Live view fed by the injector (synthetic data)](screens/live-en.png)
*Synthetic demo race replayed through `motogp-ingest inject` at ×6 with simulated GPS.*

Pushed data takes over the Live page as long as it keeps coming (30 minutes
after the last event the page falls back on the public feed).

## Quick test

```bash
# server with a token (or docker compose with IMPORT_TOKEN set)
IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-api

# replay the demo race as if it were live, ×10, with a GPS fix every 500 ms of session time
IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-ingest -- \
  inject --session demo-rac --speed 10 --gps-every-ms 500
```

Open http://localhost:8000, Analysis, Live.

In the container:

```bash
docker compose exec motogp motogp-ingest inject --session demo-rac --speed 10 --gps-every-ms 500
```

(`IMPORT_TOKEN` and `MOTOGP_DB` are already set there; `--url` defaults to `http://localhost:8000`.)

## Plugging in your own system

Three ways in, all protected by the server's `IMPORT_TOKEN`:

| Way | When |
|---|---|
| `POST /api/live/events` with `Authorization: Bearer <token>` | Simplest. Body: one JSON event, a JSON array, or NDJSON (one event per line). |
| WebSocket `GET /api/live/ingest` (token in `Authorization`, or `?token=` for clients that cannot set headers) | High rate (GPS at 10 Hz for a full grid). Each text message is an event, an array or NDJSON; the server answers each one with a report. |
| `your-logger \| motogp-ingest inject --stdin --url http://server:8000` | Your tool already prints NDJSON: pipe it, the injector relays each line. |

Every write returns `{"accepted": n, "errors": ["..."]}`. An event that does
not fit (sector out of order, unknown session) is reported and skipped; the
others are applied.

Browsers follow `GET /api/live/stream` (Server-Sent Events, `snapshot`
events, up to 4 per second), with `GET /api/live` as a polling fallback.
Both return the same snapshot: you can read it from your own tools too.

## Events

JSON objects with a `type`. Times: `t_ms` is the **session clock** in
milliseconds (any origin, for example ms since the green light, but the same
for every rider and always going forward). The server measures how fast that
clock runs against its own, so a replay at ×10 animates at ×10.

### `session` (first)

```json
{"type":"session","event_short":"MUG","event_name":"Mugello test","year":2026,"session":"FP1","category":"motogp"}
```

`event_short` picks the circuit layout (see `/api/circuits`). Sending the
same session again keeps the state (safe after a reconnect); a different
session, or `"restart": true`, starts from scratch.

### `rider` (optional)

```json
{"type":"rider","rider_number":93,"rider_name":"M. Marquez","team":"Ducati Lenovo"}
```

Unknown riders show as `#93`.

### `sector` (the core of it)

```json
{"type":"sector","t_ms":1234567,"rider_number":93,"lap":5,"sector":2,"time_ms":31234}
```

Sent when rider 93 crosses the end of sector 2 of lap 5, at session time
`t_ms`, having done the sector in `time_ms`. Sector 4 ends at the finish
line and completes the lap. Optional fields: `lap_time_ms` (official lap
time, on sector 4; otherwise the four sectors are added up), `cancelled`
(track limits: the lap does not count for bests), `top_speed_kmh`.

Lines must come in order for each rider. After a gap (missed events,
garage), the next sector starts a fresh lap record.

### `position` (optional, for exact places)

```json
{"type":"position","t_ms":1234890,"rider_number":93,"lat":43.9975,"lon":11.3719,"speed_kmh":287}
```

or, if your system already knows the distance, `"fraction": 0.42` (share of
the lap from the finish line). GPS fixes are matched to the layout; fixes more
than 60 m from it (pit lane, paddock) are ignored. A fix is used for 3 s;
after that the rider falls back on sector timing.

### `pit`, `tyres`, `end`

```json
{"type":"pit","t_ms":1300000,"rider_number":93,"in_pit":true}
{"type":"tyres","rider_number":93,"front":"Medium","rear":"Soft"}
{"type":"end"}
```

## Without GPS

Riders move between sector lines at the pace of their last time in that
sector, and stop just short of the next line until it is crossed, so a
crash or a pit entry does not push them past where they really are.

## Keeping the session

`POST /api/live/save` (token) stores the laps completed so far as a normal
session (event from the `session` event), so it shows in Analysis, the
replay and the stint table.

## Security

Anyone with the token can write live data and imports: use a long random
value, serve the app over HTTPS if it is reachable from outside, and leave
`IMPORT_TOKEN` unset on a public read-only deployment.
