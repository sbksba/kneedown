<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/assets/brand/kneedown-logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="site/assets/brand/kneedown-logo-light.svg">
    <img alt="Kneedown" src="site/assets/brand/kneedown-logo-dark.svg" height="56">
  </picture>
</h1>

**Race pace, tyres and live timing for motorcycle racing. Rust from the database to the browser.**

Kneedown reads motorcycle race pace the way a race engineer does: lap times, front and rear tyre choices, how fast each rider's pace drops off, and a circuit map that replays the race or follows it live. It has two uses:

- **Follow MotoGP like a race engineer**, from the official timing data.
- **Give amateur riders the same tool for their own track days**: drop the file from a lap timer, GPS logger or phone, and get laps, sectors, an ideal lap and a replay on your own GPS trace. The file is read in the browser and never leaves the device.

It ships as one container, and teams can **plug in their own data** (CSV, JSON, GeoJSON, or live events over HTTP and WebSocket).

![Analysis view: replay with the fastest rider per sector, lap chart and stints (synthetic data)](docs/screens/analysis-en.png)

<sub>All screenshots use synthetic demo data (`motogp-ingest demo`), not real results. The working name is set in one place: `APP_NAME` in `front/src/main.rs`.</sub>

## Highlights

| | |
|---|---|
| **Stint analysis** | Front and rear compounds per run, median and best lap, and the drop-off per lap (least-squares slope over clean laps: the standing start, cancelled laps and incident laps are left out). |
| **Replay** | Riders move around the circuit, positioned from the four sector crossings of every lap. Each sector takes the colour of the rider holding its fastest time. |
| **Live** | Follows the public live feed, or your own timing system and GPS loggers pushed over HTTP or WebSocket and streamed to every browser with Server-Sent Events. |
| **2D or isometric** | Every circuit map can be tilted into an isometric view on a glowing plinth and rotated a quarter turn at a time. |
| **My track day** | GPX, NMEA, VBO (RaceBox, VBOX), GPS CSV (RaceChrono, AiM, RaceBox) and transponder lap lists. The finish line and sectors are found from the trace. Runs in the browser as WebAssembly, with no account. **Live timing** with the phone's GPS: lap time, sectors and delta to your best lap while you ride, and an opt-in link or QR code so friends in the pits can follow. |
| **Self-hosted** | One container image for Docker or Podman: API, web-app and ingest CLI. Imports and live ingest are protected by a token. |
| **English, French, Italian and Spanish** | Language picker at the top right. Adding a language is one JSON file and one line of code. |
| **Aurora themes** | Aurora (default) and seven variants: Boréale, Crépuscule, Abysses, Aube (light), Graphite, Volcan, Paddock. Glass cards over slow colour blobs. A theme is a set of CSS variables, so maps and charts follow it. |

<table>
<tr>
<td><img src="docs/screens/live-iso-en.png" alt="Live view, isometric, fed by the injector"></td>
<td><img src="docs/screens/trackday-fr.png" alt="My track day, in French"></td>
</tr>
<tr>
<td align="center"><sub>Live, isometric, fed by the injector</sub></td>
<td align="center"><sub>My track day, in French, from a synthetic GPX file</sub></td>
</tr>
</table>

## Quick start

The ready-made image (amd64 and arm64) needs nothing else:

```bash
docker run -d -p 8000:8000 -v kneedown-data:/data -e SEED_DEMO=true ghcr.io/sbksba/kneedown:latest
# podman run works the same; then open http://localhost:8000
```

For a demo in one command, with a live race injected as a timing system would do:

```bash
scripts/demo.sh             # Podman, else Docker, else --cargo; Ctrl-C stops it
scripts/demo.sh --cargo     # from this checkout
```

It makes an `IMPORT_TOKEN` the first time and keeps it in `.env` (also read by compose), loads the demo data and the tribute, then runs `motogp-ingest inject`.

To build it yourself with Docker or Podman, demo data is loaded on first start:

```bash
docker compose up -d --build        # then open http://localhost:8000
podman compose up -d --build        # same with Podman, rootless included
```

Podman details (SELinux volumes, start at boot with Quadlet) are in [docs/DEPLOY.md](docs/DEPLOY.md#podman).

From source, you need Rust (stable, edition 2024), the `wasm32-unknown-unknown` target and [trunk](https://trunkrs.dev):

```bash
rustup target add wasm32-unknown-unknown
cargo install --locked trunk

cargo run -p motogp-ingest -- demo                  # synthetic season in motogp.db
(cd front && trunk build --release)                 # web-app into front/dist
IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-api   # http://localhost:8000
```

For front-end work, `trunk serve` in `front/` rebuilds on change and proxies `/api` to the API on :8000.

To watch the live view move, push a stored session as if it were happening now:

```bash
IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-ingest -- \
  inject --session demo-rac --speed 10 --gps-every-ms 500
```

## Documentation

| Guide | |
|---|---|
| [docs/DEPLOY.md](docs/DEPLOY.md) | Run the container, settings, reverse proxy, loading real data |
| [docs/IMPORT.md](docs/IMPORT.md) | Bring your own laps and circuits (CSV, JSON, GeoJSON) |
| [docs/LIVE.md](docs/LIVE.md) | Live event protocol: timing, sectors, GPS, pit and tyres |
| [docs/TRACKDAY.md](docs/TRACKDAY.md) | Track-day file formats, lap detection, privacy |
| [docs/MOBILE.md](docs/MOBILE.md) | Install it on a phone or tablet (PWA), offline use, the planned Tauri app |
| [docs/PITS.md](docs/PITS.md) | Pit board for a group: hosted server or the pits' laptop behind an HTTPS tunnel |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Build, test, conventions, adding a language |

Screenshots of every view, in English and French, in 2D and ISO, are in [docs/screens/](docs/screens/) (the main views also in Italian and Spanish), with Replay in each theme (`theme-<id>-<lang>.png`).

## Architecture

```
motogp-ingest (CLI) ──► motogp.db (SQLite) ◄── motogp-api (Axum) ──► front (Leptos, WASM)
                                                  ▲   │ SSE
        timing system / GPS logger / sim ─────────┘   └──────► browsers
        (HTTP, WebSocket, or `inject --stdin`)

motogp-core: types, stint analysis, replay, live estimate, track-day parsing.
No I/O, so the same code runs on the server and in the browser.
```

| Crate | Role |
|---|---|
| `crates/core` | Shared types, stint analysis, track geometry, replay timelines, live position estimate, the live event protocol, track-day parsers, lap detection and live track-day timing. Compiles to `wasm32`. |
| `crates/store` | SQLite schema, reads and writes, and the import formats (CSV, JSON, GeoJSON) with their validation. |
| `crates/ingest` | CLI: `official` (results API and Analysis PDFs), `import`, `circuit`, `delete`, `demo`, `parse-pdf`, `inject` (push live events), `trackday` (analyse or store a track-day file). |
| `crates/api` | Axum. Read-only data routes, the live feed and its SSE stream, token-protected imports and live ingest (HTTP and WebSocket), short-lived pit-sharing rooms. Serves the built web-app. |
| `front` | Leptos, client-side WebAssembly: MotoGP analysis, replay and live map, My track day, Import. Built with trunk. |

## Data and its limits

There is no public MotoGP telemetry, so Kneedown works from timing data:

- the results API behind motogp.com, used unofficially, for the calendar and sessions;
- Dorna's **Analysis PDF** of each session: every lap with its four sectors, top speed and the front and rear tyres of each run. It is parsed in Rust from the word coordinates of `pdftotext -bbox-layout` (poppler).

Positions on the map are therefore **estimated**: exact when a rider crosses a timing line, interpolated at constant speed in between. Pushed GPS fixes, when you have them, place riders where they really are. Circuit layouts come from [bacinger/f1-circuits](https://github.com/bacinger/f1-circuits) for the tracks both series share. Finish lines, directions and sector lines are not published and are approximated (see `circuits/index.json`). The PDF parser has not yet been checked against real PDFs from several seasons.

Unofficial project, not affiliated with MotoGP, Dorna or any team or rider.

## Tests

```bash
cargo test --workspace --exclude motogp-front
cargo clippy --workspace --all-targets -- -D warnings
(cd e2e && npm ci && npx playwright test)   # end-to-end, see e2e/README.md
```

The tests cover stint analysis, replay, the live estimate, pushed events, the PDF parser, import formats, track-day parsers (GPX, NMEA, VBO, GPS CSV, lap lists) and the API routes and auth. Integration tests start the real server and call it over HTTP. End-to-end tests (Playwright) drive the web-app in Chromium, on desktop and phone screens. CI runs them, along with the WebAssembly build and the container image (built with Docker and with Podman), on every push.

## Roadmap

- [x] Ingest, stints API, lap chart, stint table
- [x] Track map: replay with the fastest rider per sector, estimated live positions
- [x] Live data injection: sector times and GPS pushed over HTTP and WebSocket, streamed to browsers
- [x] Isometric view on every circuit map
- [x] My track day: amateur files analysed in the browser, kept on the device
- [x] Live track-day timing with the phone's GPS
- [x] Share a live track day with the pits (link or QR code, short-lived, in memory)
- [ ] Bluetooth GPS loggers (RaceBox and others) through Web Bluetooth
- [x] English, French, Italian and Spanish
- [ ] Parser checked against real Analysis PDFs from several seasons
- [ ] Finish line and direction checked for each layout; MotoGP-only circuits added
- [ ] Live mode checked during a real session
- [ ] Track-day parsers checked on real exports (RaceChrono, AiM, RaceBox, VBOX, Speedhive)
- [ ] Public top-100 per circuit for amateurs (needs a server, see [docs/TRACKDAY.md](docs/TRACKDAY.md))
- [ ] More languages

## Showcase site

`site/` holds the static showcase site (no build step): `index.html` presents the product to riders and teams, and `engineers.html` ("Under the hood") covers the features, data protocol, stack and how to run it. It is published to GitHub Pages by `.github/workflows/pages.yml`. In the repository settings, set Pages > Source to "GitHub Actions".

The site also carries an **online demo** of the web-app in `site/demo/` (not committed). The Pages workflow builds it with `scripts/build-demo.sh`:

```mermaid
flowchart LR
    I[motogp-ingest demo] --> A[motogp-api, once]
    A -->|saved answers| J[demo/api/*.json]
    F[trunk build] --> D[demo/]
    E[examples/import/trackday] -->|3 sessions| S[demo/sessions.json]
    J --> D
    S --> D
```

- The demo has no server. In demo mode the app reads the saved `.json` answers and keeps data only in the tab.
- All data is synthetic. No Dorna data.
- To try it locally, run `scripts/build-demo.sh`, then serve `site/` (for example `python3 -m http.server -d site`) and open `/demo/`.

## License

Kneedown is free software under the [GNU Affero General Public License v3.0 or later](LICENSE). If you run a modified version as a network service, you must offer its source code to its users.

Third-party material (circuit layouts, fonts, the approach of the PDF parser) keeps its own license: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
