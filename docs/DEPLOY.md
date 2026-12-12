# Running the web-app

One container holds everything: the web page, the API, the live feed poller and the `motogp-ingest` command line. Data lives in `/data` (one SQLite file), so mount a volume there.

## Docker Compose (recommended)

```bash
echo "IMPORT_TOKEN=$(openssl rand -hex 24)" > .env    # leave out to disable web imports
docker compose up -d --build
open http://localhost:8000
```

The first start loads the synthetic demo session (`SEED_DEMO=true`). Set `SEED_DEMO=false` in `.env` for an empty database.

## Plain Docker

```bash
docker build -t motogp-stints .
docker run -d --name motogp -p 8000:8000 -v motogp-data:/data \
  -e IMPORT_TOKEN=change-me-to-a-long-secret motogp-stints
```

## Loading data

- **Your own laps and circuits**: the Import tab of the web page, the HTTP API, or the command line inside the container. Formats in [IMPORT.md](IMPORT.md).

  ```bash
  docker cp laps.csv motogp:/tmp/laps.csv
  docker exec motogp motogp-ingest import /tmp/laps.csv --year 2026 --event-name "Jerez test" --event-short JER --session TEST
  ```

- **Official MotoGP timing** (needs internet access from the container):

  ```bash
  docker exec motogp motogp-ingest official --year 2025 --event QAT --session RAC --session SPR
  ```

The web page picks up new data on reload; no restart needed.

## Settings

| Variable | Default | Meaning |
|---|---|---|
| `IMPORT_TOKEN` | empty | Enables web/HTTP imports and live data injection ([LIVE.md](LIVE.md)); 16+ characters. Empty = both off. |
| `READ_ONLY` | `false` | `true` opens the database read-only (public mirror). |
| `SEED_DEMO` | `false` (`true` in compose) | Load the demo session when the database does not exist yet. |
| `LIVE_SOURCE` | `pulselive` | `pulselive` polls motogp.com during sessions, `off` disables it, `sim:<session id>` replays a stored session as a live feed. |
| `LIVE_SIM_SPEED` | `1` | Speed of the simulated feed. |
| `PIT_SHARE` | on | `off` turns off sharing a live track day with the pits (`/api/pit`). Rooms are in memory only, at most 500 at once. |
| `PORT` | `8000` | |
| `MOTOGP_DB` | `/data/motogp.db` | |
| `CIRCUITS_DIR` | `/app/circuits` | Bundled layouts; imported layouts override them. |

## Backups

The database is the single file `/data/motogp.db` (plus `-wal`/`-shm` while running):

```bash
docker exec motogp sh -c 'cp /data/motogp.db /data/backup-$(date +%F).db'
```

## Public deployment

Any host that runs a container and keeps a volume works (a small VM, Fly.io, Railway, Render with a disk...). Put it behind HTTPS (the host's proxy, or Caddy/Traefik) before enabling `IMPORT_TOKEN`: the token travels in a header. HTTPS is also what lets phones use their GPS for live track-day timing. Behind nginx, turn off buffering for `/api/live/stream` and `/api/pit/*/stream` (`proxy_buffering off;`) and allow WebSocket upgrades on `/api/live/ingest`; the page falls back on polling if the stream is buffered.
