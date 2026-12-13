# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **Live timing in My track day**: lap times, sectors and delta to the best lap while riding, from the phone's GPS, with the screen kept on. The finish line comes from a saved session of the same circuit or is found after a few laps. A file can be replayed as live to try it. The session is saved on the device at the end.
- **Share with the pits**: while timing live, an opt-in link and QR code let friends follow the rider's lap time, delta, sectors and position. Updates go through short-lived in-memory rooms on the Kneedown server (`/api/pit`), which end when the rider stops, after 30 minutes idle or after 12 hours. `PIT_SHARE=off` turns it off.
- **Three themes**: Neon paddock (default), Carbon and Swiss minimal, picked at the top right and remembered on the device (`kneedown.theme`, shared with the showcase site). `?theme=neon|carbon|swiss` also works.
- **Tribute demo**: `motogp-ingest tribute` (and `SEED_TRIBUTE=true`, on in compose) downloads Marc Márquez's last MotoGP race, Valencia 2026, from the official results on the user's machine; the app opens on it with a tribute line. The Valencia circuit layout, missing from the bundled layouts, comes from OpenStreetMap the same way, so the replay has its map. Nothing from Dorna or OpenStreetMap is shipped.
- **Pits on a laptop**: follow up to 8 riders on one screen (`/?pit=<room>,<room>` or paste a link), and keep a rider's saved session on the laptop at the end (the room stays readable 30 minutes after a save).
- **Pit board with QR sign-up**: the pits' laptop opens a board (`/?board=<id>`) showing a QR code; riders scan it, enter their name and number, agree to share their GPS position, and their phone's live timing appears on the board (`/api/board`, in memory, up to 40 riders, 12 hours).
- **Two ways to run the pits** ([docs/PITS.md](docs/PITS.md)): a hosted kit (`deploy/vps/`: the ghcr image behind Caddy with automatic HTTPS for your domain) and `deploy/trackside.sh`, which runs Kneedown on the pits' laptop behind a Cloudflare quick tunnel or Tailscale Funnel. `PUBLIC_URL` sets the address in the pit board's QR code; following a rider falls back to polling when a tunnel drops Server-Sent Events.
- **Ready-made image** on `ghcr.io/sbksba/kneedown` for amd64 and arm64, published by a release workflow on every `v*` tag (tags `X.Y.Z`, `X.Y` and `latest`).
- **Podman**: the image, compose file and docs work with Podman, rootless included (fully qualified base images, SELinux volume labels, a Quadlet unit to start at boot). CI builds the image with Podman too.
- **Italian and Spanish** in the web-app and the showcase site, beside English and French.

### Fixed

- The server stops at once on `docker stop` / `podman stop` (SIGTERM) instead of being killed after 10 seconds.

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

[Unreleased]: ../../compare/v0.1.0...HEAD
[0.1.0]: ../../releases/tag/v0.1.0
