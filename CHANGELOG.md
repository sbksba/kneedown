# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.5.1] - 2026-12-19

Not released: this version groups the Aurora redesign.

### Added

- **Aurora themes** in the app: Aurora, the new default, and seven variants: Boréale, Crépuscule, Abysses, Aube (light), Graphite, Volcan and Paddock. Glass cards over three slow colour blobs. The blobs stop when the system asks for reduced motion. Same theme ids as the showcase site.
- **New interface**, the same on every page (see the README screens):
  - Header with the page tabs, a theme menu (**Aurora ▾**) and the profile avatar. On a phone, a tab bar at the bottom; language and theme are on the profile page.
  - MotoGP: the map, the headline numbers, the best sectors, the lap chart, the stints and a new **Laps** card (sectors of each lap, best of each column marked). In **Live**: the followed rider's time, sectors, the live order and the feed state.
  - My track day: a home page (drop zone, sessions, start the timer, friends), and a page for each session (best, ideal lap, top speed, today's goal ring, laps as table or chart, replay, records, logbook, share).
  - Phone timer: big time, delta pill, sectors and a goal ring. The map and the pit share are under **more**.
  - Pit board, leaderboard of the day, live follow, import and a full **My profile** page in the same cards.
  - Lap times are written `1:53.525` (was `1'53.525`).
  - Plus Jakarta Sans (self-hosted, SIL OFL 1.1) replaces Space Grotesk and JetBrains Mono in the app.
- **Online demo** on the showcase site (`/demo/`, button **Try the demo** in the first screen): the real web-app, read-only, on synthetic data only. MotoGP tab: the synthetic demo Grand Prix, saved as static `.json` answers of the API. My track day: the 3 synthetic Barcelona sessions of `examples/import/trackday`. Data stays in the tab (`sessionStorage`); pit board and import are hidden. Built by `scripts/build-demo.sh`, published by the Pages workflow.

### Removed

- **Neon paddock, Carbone and Suisse minimal** themes. Aurora replaces them as the new look of the app. A saved old theme opens in Aurora.

## [0.5.0] - 2026-12-17

### Added

- **Today's goal**: set a lap time to beat before the live timing starts. A bar shows the progress on the phone and on the pit screen, from the best of the first 3 laps to the goal. See [docs/TRACKDAY.md](docs/TRACKDAY.md#todays-goal).
- **Progress on this circuit**: on each session, the best lap and the regularity (spread of the clean laps) of every session on that circuit, as 2 small charts and a table. See [docs/TRACKDAY.md](docs/TRACKDAY.md#progress-on-this-circuit).
- **Send a session to a friend**: as a file, or as a short link with a QR code that lasts 7 days. The device key signs it; the friend sees the key code, and a file changed on the way is refused. Friends' sessions are kept apart and never count in your records. `POST /api/share`, `GET /api/share/{id}`. See [docs/TRACKDAY.md](docs/TRACKDAY.md#send-a-session-to-a-friend).
- **Against friends**: on a session, compare with up to 3 friends' sessions of the same circuit (4 riders side by side): best lap, sectors and ideal lap with your gap to each, and lap by lap. See [docs/TRACKDAY.md](docs/TRACKDAY.md#against-friends).
- **Link for someone close**: while sharing with the pits, the phone sends a read-only link (`/?follow=<room>`) to a simple page: on track, stopped, no news or session over, with laps and position. A help, not a safety system. See [docs/TRACKDAY.md](docs/TRACKDAY.md#a-link-for-someone-close).

- **Demo in one command**: `scripts/demo.sh` makes an `IMPORT_TOKEN` (kept in `.env`), starts the server (Podman, Docker or cargo) with the demo data and the tribute, then injects the demo race live with `motogp-ingest inject`.
- **Integration and end-to-end tests**: `crates/api/tests/` starts the real server and calls it over HTTP (restart, SSE streams, SIGTERM). `e2e/` runs the web-app in Chromium with Playwright, on desktop and phone screens: analysis, map turn and tilt, languages, file imports, share link and compare, live phone to pits to someone close. CI runs both.

### Changed

- **Smoother app**, with the feel of the showcase site: cards rise in when a page or a session opens, circuits and sectors draw themselves, the rider's dot glides between GPS fixes, maps turn and tilt smoothly when you rotate them or switch between 2D and ISO, buttons react to hover and press, live colours fade. Nothing moves when the system asks for reduced motion.
- **Lap chart and stints follow the map**: in Replay they show the laps done at the replay clock (the replay opens at the end, so the whole race shows first); in Live they show the laps of the live session (pushed data, new `GET /api/live/laps`), with its two fastest riders picked.
- The pits' screen no longer rebuilds itself on every update from the phone: only the values that changed are redrawn.

### Fixed

- **Tribute without a circuit**: the Valencia layout (OpenStreetMap) was fetched only when the database was first created. A failed download, or a database older than the layout, left the replay without a map for good. The container now runs `motogp-ingest tribute --if-missing` at every start, in the background, and fetches only what is missing.

### Security

- **Signed releases**: the release workflow signs the container image with cosign keyless (Sigstore) and checks the signature before it ends. Tags and commits are signed with SSH. See [SECURITY.md](SECURITY.md#verify-a-release) to verify an image.
- The release workflow accepts pre-release tags such as `v0.5.0-rc.1` when `Cargo.toml` says `0.5.0`.

## [0.4.0] - 2026-12-14

### Added

- **Session report as a PDF**, made in the browser: the phone offers it when a live session stops (also after joining a pit board), each rider on the pits' screen has a PDF button, and saved track-day sessions can be exported too. Summary, ideal lap, circuit map and every lap with sectors. See [docs/TRACKDAY.md](docs/TRACKDAY.md#session-report-as-a-pdf).
- **Auto PDF in the pits**, on by default: each rider's PDF is saved on the pits' computer when the session ends or after 30 s without news from the rider.
- **Rider profile and device key**: nickname, bike and number kept on the device, used for new sessions and pit board sign-ups; an Ed25519 key made on the device (fingerprint shown) for signing sessions later.
- **Records and medals per circuit**: lap record, ideal lap over all sessions, gap to the record, and gold/silver/bronze medals on laps and sectors among the three fastest ever ridden on that circuit. See [docs/TRACKDAY.md](docs/TRACKDAY.md#records-and-medals-per-circuit).
- **Session logbook**: tyre set, cold and hot pressures, tyre warmers, sessions per set with a warning past the planned life, suspension clicks, fork height, final drive, feeling and notes; "copy last time"; printed in the PDF report. See [docs/TRACKDAY.md](docs/TRACKDAY.md#logbook-tyres-setup-and-feeling).
- **Weather of each session**: air temperature, wind, gusts, rain and sky over the hours ridden, fetched by the browser from Open-Meteo for the circuit's position (rounded to about 1 km), shown in the logbook and the PDF; can be turned off in the profile. Session files now keep their hours (UTC) when the clock is known.
- **Today's leaderboard on a pit board**, per level group chosen when joining, with the most improved riders of the day; every session of the day counts, even after the rider has stopped; full-screen view for the pits' TV. `GET /api/board/{board}/day`.
- **Import examples**: [`examples/import/`](examples/import/README.md) holds one synthetic file per format the app reads (GPX, NMEA, VBO, GPS CSV, AiM CSV, lap list, Kneedown session and backup) and a live NDJSON feed, with how to import each. Made by `cargo run -p motogp-core --example make_import_examples`; a test checks they all open.
- **Kneedown PDF reports can be imported again**: the report carries the session as a JSON attachment, and dropping the PDF on *My track day* brings the session back whole (map, sectors, logbook). Reports saved without it are read from their lap table. See [docs/TRACKDAY.md](docs/TRACKDAY.md#session-report-as-a-pdf).
- **Backup of the whole logbook**: one file with the profile, the key and every session, and a restore that merges sessions by id. See [docs/TRACKDAY.md](docs/TRACKDAY.md#profile-device-key-and-backup).

### Changed

- **One version for the whole app**: `[workspace.package] version` in the root `Cargo.toml` is read by every crate, the API (`/api/config`), the front (shown at the bottom of every page) and the service worker, whose cache is now named after the version, so an update drops the old cache.
- *My track day*: sessions can be deleted from the list (one at a time, or all), in two clicks each.
- Every text field shows an example ("e.g. 2.1", "e.g. SC1 #2"…) in the four languages, the bike, event name and notes fields included.

### Fixed

- The pit screen now shows a rider as silent when the phone stops sending: the stream's 15-second repeat of the last update no longer counts as news.
- *My track day*: AiM CSV exports are recognised from their `"Format","AiM CSV File"` row (the beacon markers then line up with the samples), and the date of AiM (`Saturday, June 14, 2026`) and VBOX (`File created on 14/06/2026`) files, and of GPS CSV files timed in Unix seconds, is read.
- *My track day*: picking a file from the drop zone no longer raises a "closure invoked recursively" error (the file input's click bubbled back into the drop zone).

## [0.3.0] - 2026-12-13

### Added

- **Installable app (PWA)** on phones, tablets and computers: web manifest, icons (maskable and Apple touch), and a service worker that keeps the app and the last data seen for offline use (never live data, pit rooms or boards). See [docs/MOBILE.md](docs/MOBILE.md).
- **Ready for a native shell (Tauri 2, planned)**: every API call, link and QR code goes through a configurable server address (`kneedown.server` in `localStorage`, or `<meta name="kneedown-server">`), same origin by default.

## [0.2.0] - 2026-12-13

### Added

- **Live timing in My track day**: lap times, sectors and delta to the best lap while riding, from the phone's GPS, with the screen kept on. The finish line comes from a saved session of the same circuit or is found after a few laps. A file can be replayed as live to try it. The session is saved on the device at the end.
- **Share with the pits**: while timing live, an opt-in link and QR code let friends follow the rider's lap time, delta, sectors and position. Updates go through short-lived in-memory rooms on the Kneedown server (`/api/pit`), which end when the rider stops, after 30 minutes idle or after 12 hours. `PIT_SHARE=off` turns it off.
- **Three themes**: Neon paddock (default), Carbon and Swiss minimal, picked at the top right and remembered on the device (`kneedown.theme`, shared with the showcase site). `?theme=neon|carbon|swiss` also works.
- **Tribute demo**: `motogp-ingest tribute` (and `SEED_TRIBUTE=true`, on in compose) downloads Marc Márquez's last MotoGP race, Valencia 2026, from the official results on the user's machine; the app opens on it with a tribute line. The Valencia circuit layout, missing from the bundled layouts, comes from OpenStreetMap the same way, so the replay has its map. Nothing from Dorna or OpenStreetMap is shipped.
- **Pits on a laptop**: follow up to 8 riders on one screen (`/?pit=<room>,<room>` or paste a link), and keep a rider's saved session on the laptop at the end (the room stays readable 30 minutes after a save).
- **Pit board with QR sign-up**: the pits' laptop opens a board (`/?board=<id>`) showing a QR code; riders scan it, enter their name and number, agree to share their GPS position, and their phone's live timing appears on the board (`/api/board`, in memory, up to 40 riders, 12 hours). The laptop that opened a board can close it and open a new one.
- **Two ways to run the pits** ([docs/PITS.md](docs/PITS.md)): a hosted kit (`deploy/vps/`: the ghcr image behind Caddy with automatic HTTPS for your domain) and `deploy/trackside.sh`, which runs Kneedown on the pits' laptop behind a Cloudflare quick tunnel or Tailscale Funnel. `PUBLIC_URL` sets the address in the pit board's QR code; following a rider falls back to polling when a tunnel drops Server-Sent Events.
- **Ready-made image** on `ghcr.io/sbksba/kneedown` for amd64 and arm64, published by a release workflow on every `v*` tag (tags `X.Y.Z`, `X.Y` and `latest`).
- **Podman**: the image, compose file and docs work with Podman, rootless included (fully qualified base images, SELinux volume labels, a Quadlet unit to start at boot). CI builds the image with Podman too.
- **Italian and Spanish** in the web-app and the showcase site, beside English and French.

### Fixed

- The server stops at once on `docker stop` / `podman stop` (SIGTERM) instead of being killed after 10 seconds.
- Analysis PDF parser, checked on the real Valencia 2026 race and sprint: text rows are rebuilt by distance instead of fixed 3-point buckets, which cut some rows in two, and the two columns are read as one stream. Laps were lost and some riders' laps were given to the rider above.
- Replay: the running order keeps the finishing order at the end instead of falling back to race numbers, and finishers show the last lap.
- The Valencia layout download retries on busy OpenStreetMap servers and two public mirrors.

## [0.1.0] - 2026-12-11

First public version.

### Added

- **Core**: lap model, stint analysis with front and rear compounds and drop-off per lap, sector-based replay timelines, circuit geometry, live position estimate, live event protocol, track-day parsers (GPX, NMEA, VBO, GPS CSV, AiM CSV, transponder lap lists) with finish-line and sector detection.
- **Store**: SQLite schema and the CSV, JSON and GeoJSON import formats.
- **Ingest CLI**: motogp.com results and Analysis PDF ingestion, imports, synthetic demo season, `inject` to push live events, `trackday` to analyse or store a track-day file.
- **API**: Axum server with seasons, events, laps, stints, track and circuits routes; live feed from the public timing or from pushed events (HTTP and WebSocket), streamed with Server-Sent Events; token-protected imports.
- **Web-app**: Leptos front-end with stints, lap chart, replay and live map, the 2D / isometric switch on every circuit map, My track day (local, private), Import page, English and French.
- **Deployment**: Docker image and Compose file.
- **Showcase site** in `site/`, published to GitHub Pages.
- Documentation: deployment, import formats, live protocol, track day.

[Unreleased]: ../../compare/v0.5.1...HEAD
[0.5.1]: ../../compare/v0.5.0...v0.5.1
[0.5.0]: ../../compare/v0.4.0...v0.5.0
[0.4.0]: ../../compare/v0.3.0...v0.4.0
[0.3.0]: ../../compare/v0.2.0...v0.3.0
[0.2.0]: ../../compare/v0.1.0...v0.2.0
[0.1.0]: ../../releases/tag/v0.1.0
