# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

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
