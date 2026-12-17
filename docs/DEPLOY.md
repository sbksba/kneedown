# Running the web-app

One container holds everything: the web page, the API, the live feed poller and the `motogp-ingest` command line. Data lives in `/data` (one SQLite file), so mount a volume there.

## Ready-made image

Each release is published for amd64 and arm64 (a Raspberry Pi 4/5 or an Apple Silicon Mac work too) on the GitHub Container Registry, so nothing has to be built:

```bash
docker run -d --name kneedown -p 8000:8000 -v kneedown-data:/data \
  -e SEED_DEMO=true -e IMPORT_TOKEN=change-me-to-a-long-secret \
  ghcr.io/sbksba/kneedown:latest
# or the same with: podman run ... ghcr.io/sbksba/kneedown:latest
```

Tags: `latest` (newest release), `0.4` (newest 0.4.x) and `0.4.0` (that exact version). Pin `0.4` or an exact version on a server you care about. With compose, replace `build: .` and `image:` by `image: ghcr.io/sbksba/kneedown:0.4`; with Quadlet, set `Image=ghcr.io/sbksba/kneedown:0.4` in `kneedown.container`.

Images are built by `.github/workflows/release.yml` when a `v*` tag is pushed.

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

## Podman

The same image, compose file and commands work with [Podman](https://podman.io), rootless included. Base images are fully qualified (`docker.io/library/...`) and the local image is named `localhost/motogp-stints`, so Podman needs no short-name configuration.

```bash
podman build -t localhost/motogp-stints .
podman run -d --name motogp -p 8000:8000 -v motogp-data:/data \
  -e IMPORT_TOKEN=change-me-to-a-long-secret localhost/motogp-stints
```

With compose, use `podman compose up -d --build` (Podman 4.7 or later, which hands over to `podman-compose` or `docker-compose`), or call `podman-compose up -d --build` directly. On Fedora: `sudo dnf install podman podman-compose`.

**Volumes and SELinux.** The named volume (`motogp-data`) needs nothing special. To keep the database in a host folder instead, add `:Z` so SELinux (Fedora, RHEL) lets the container use it, and, when rootless, give the folder to the container's user (uid 10001) inside your user namespace:

```bash
mkdir -p data && podman unshare chown 10001:10001 data
podman run -d --name motogp -p 8000:8000 -v ./data:/data:Z localhost/motogp-stints
```

The same `:Z` works with Docker on an SELinux host (`./data:/data:Z` in `docker-compose.yml`).

**Start at boot (Quadlet).** Rootless Podman has no daemon to restart containers, so `restart: unless-stopped` does not survive a reboot. Run Kneedown as a systemd user service instead, with the files in [`docker/quadlet/`](../docker/quadlet/):

```bash
podman build -t localhost/motogp-stints:latest .
mkdir -p ~/.config/containers/systemd
cp docker/quadlet/kneedown.container docker/quadlet/kneedown-data.volume ~/.config/containers/systemd/
echo "IMPORT_TOKEN=$(openssl rand -hex 24)" > ~/.config/kneedown.env   # optional
systemctl --user daemon-reload
systemctl --user start kneedown
loginctl enable-linger "$USER"   # keep running after logout and start at boot
```

Rootless containers cannot bind ports below 1024: keep 8000 and put a reverse proxy in front (see below).

## Settings

| Variable | Default | Meaning |
|---|---|---|
| `IMPORT_TOKEN` | empty | Enables web/HTTP imports and live data injection ([LIVE.md](LIVE.md)); 16+ characters. Empty = both off. |
| `READ_ONLY` | `false` | `true` opens the database read-only (public mirror). |
| `SEED_DEMO` | `false` (`true` in compose) | Load the demo session when the database does not exist yet. |
| `SEED_TRIBUTE` | `false` (`true` in compose) | Also download Marc Márquez's last race (Valencia 2026, race and sprint) from the official results, on this machine; the app then opens on it, with a tribute line. The Valencia circuit layout comes from OpenStreetMap the same way (© OpenStreetMap contributors, ODbL), with the finish line estimated at the middle of the main straight. Runs in the background at every start and fetches only what is missing, so a failed download is tried again at the next start. To fetch it now: `motogp-ingest tribute --if-missing`. No Dorna data is shipped with Kneedown. |
| `LIVE_SOURCE` | `pulselive` | `pulselive` polls motogp.com during sessions, `off` disables it, `sim:<session id>` replays a stored session as a live feed. |
| `LIVE_SIM_SPEED` | `1` | Speed of the simulated feed. |
| `PUBLIC_URL` | | The `https://` address riders' phones use to reach this server, for the pit board's QR code, when it differs from the address the pits' screen opened (a laptop behind a tunnel). See [PITS.md](PITS.md). |
| `PIT_SHARE` | on | `off` turns off sharing a live track day with the pits (`/api/pit`) and session links for friends (`/api/share`). Both are in memory only: at most 500 rooms and 500 links at once. |
| `PORT` | `8000` | |
| `MOTOGP_DB` | `/data/motogp.db` | |
| `CIRCUITS_DIR` | `/app/circuits` | Bundled layouts; imported layouts override them. |

## Backups

The database is the single file `/data/motogp.db` (plus `-wal`/`-shm` while running):

```bash
docker exec motogp sh -c 'cp /data/motogp.db /data/backup-$(date +%F).db'
```

With Podman, replace `docker` with `podman`.

## Public deployment

Any host that runs a container and keeps a volume works (a small VM, Fly.io, Railway, Render with a disk...). Put it behind HTTPS (the host's proxy, or Caddy/Traefik) before enabling `IMPORT_TOKEN`: the token travels in a header. HTTPS is also what lets phones use their GPS for live track-day timing. Behind nginx, turn off buffering for `/api/live/stream` and `/api/pit/*/stream` (`proxy_buffering off;`) and allow WebSocket upgrades on `/api/live/ingest`; the page falls back on polling if the stream is buffered.
