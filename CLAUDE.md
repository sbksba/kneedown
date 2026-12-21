# kneedown

This file gives guidance to Claude Code (claude.ai/code) for the code in this repository.

## Project

| Item | Value |
|---|---|
| Goal | Motorcycle race-pace, tyre and live-timing web-app (MotoGP data, plus "My track day" for amateur riders) |
| Language | Rust: Axum + SQLite on the server, Leptos (WASM) in the browser |
| Build | `cargo build -p motogp-api -p motogp-ingest && (cd front && trunk build --release)` |
| Test | `cargo test --workspace --exclude motogp-front` |
| Run | `IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-api` |
| Notes | `~/Work/Notes/projects/kneedown/` |

The product is "Kneedown", but the crates are named `motogp-*` (`motogp-core`, `motogp-store`, `motogp-ingest`, `motogp-api`, `motogp-front`).

## Architecture

**Data flow: from data sources to the browser**

```mermaid
flowchart LR
    T[Timing system, GPS, inject] -- HTTP, WebSocket --> A[motogp-api]
    I[motogp-ingest CLI] --> D[(motogp.db)]
    D --> A
    A -- JSON, SSE --> F[front WASM in browser]
```

## Commands

Needs the `wasm32-unknown-unknown` target and `trunk`. `pdftotext` (poppler) is only needed to ingest real PDFs.

```bash
# Run from source
cargo run -p motogp-ingest -- demo                             # synthetic data into ./motogp.db
IMPORT_TOKEN=a-long-local-secret-123 cargo run -p motogp-api   # :8000, also serves front/dist
(cd front && trunk serve)                                      # :8080, rebuilds, proxies /api to :8000
cargo run -p motogp-ingest -- inject --session demo-rac --speed 10 --gps-every-ms 500  # live data (same IMPORT_TOKEN)

# Checks (same as CI); the front is linted for wasm32, separately, and has no cargo tests
cargo fmt --all
cargo clippy --workspace --exclude motogp-front --all-targets -- -D warnings
cargo clippy -p motogp-front --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace --exclude motogp-front
(cd front && trunk build --release)

# One test
cargo test -p motogp-core stints::tests::cancelled_laps_never_count
cargo test -p motogp-api --test server pushed_live_events_reach_the_stream   # starts the real binary

# End-to-end (web-app changes). Playwright does NOT build: it runs target/debug binaries and front/dist
cargo build -p motogp-api -p motogp-ingest && (cd front && trunk build --release)
(cd e2e && npm ci && npx playwright install chromium)          # once
(cd e2e && npx playwright test share --project=desktop)        # one file; projects: desktop, phone
```

`LIVE_SOURCE` defaults to polling the real motogp.com feed; set `LIVE_SOURCE=off`, or `sim:<session id>`, for local work. The other API settings are in `docs/DEPLOY.md`.

## Architecture details

- **`crates/core` holds the domain logic and must stay free of I/O.** The server, the CLI and the browser all run it. Platform needs (time, randomness, fetch) come from the caller: for example, `weather.rs` builds the request and reads the answer, and the front does the fetch.
- **`crates/store`** owns the SQLite schema (`SCHEMA_SQL`, `CREATE TABLE IF NOT EXISTS`, no migrations) and the import formats, shared by the API and the CLI.
- **`crates/api`**: `main.rs` has the router, settings and data routes. The connection is a single `Arc<Mutex<Connection>>`. Writes need the `IMPORT_TOKEN` bearer token, and are off without it or with `READ_ONLY=true`. Layouts imported into the database override the `circuits/` files.

**Live MotoGP data** has two sources behind `/api/live`: `live.rs` (public feed or simulation: laps and gaps only, positions estimated by `core/live.rs`) and `push.rs` (events pushed by an injector, with sectors and GPS). `current_snapshot` prefers recent pushed data.

**Track days are separate and local-first.** Files are parsed and analysed in the browser (`core/trackday.rs`, `trackday_live.rs`), and sessions stay in `localStorage` (`kneedown.sessions.v1`; friends' sessions are kept apart in `kneedown.friends.v1` and never count in records). Only opt-in sharing reaches the server: pit rooms, boards and share links in `api/src/pit.rs`, in memory only, never in the database or the logs. Shared sessions are signed with the device key over the exact JSON text sent, so do not re-serialize it before checking.

**Front**: there is no router crate. `main.rs` switches pages on a numeric signal (`Nav`) and on query parameters (`?pit=`, `?board=`, `?join=`, `?share=`, `?follow=`).
- Use `api()` / `get()` for requests and `store()` for rider data, not hard-coded URLs or `localStorage`. They handle a remote server and demo mode (`<meta name="kneedown-demo">`), where the app reads saved `.json` answers and uses `sessionStorage`.
- `sw.js` caches GET API answers for offline use, except paths matching its `LIVE` pattern. Add new real-time routes there.
- Themes are only CSS variables in `style.css`, selected by `data-theme`; colours in views must use the variables.

`site/` is the static showcase site (no build step). `scripts/build-demo.sh` builds the server-less demo into `site/demo/` (not committed) by saving API answers: a new read route that the demo needs must be saved there too.

## Rules for this project

1. Run the tests before you say that a change works.
2. Write the README and `docs/` with the `ste100-80` skill.
3. Obey the conventions below.

### Conventions

- Conventional Commits, scoped by crate or folder: `feat(core): …`, `fix(front): …`.
- Code, comments and docs are in English. User-facing strings go in `front/locales/*.json` (en, fr, it, es; missing keys fall back to English), never inline. The site has its own in `site/i18n/`.
- When a position or number is an estimate, the UI and the docs must say so.
- Every circuit view keeps the 2D / ISO switch: take the `map_view` prop and draw through `Proj` (`front/src/track_view.rs`).
- No team, rider, sponsor or series branding in the app, the site or the demo data. Demo riders are fictional (Rider A, Rider B…).
- Every parser or format change comes with a test on synthetic samples, never real personal data. The track-day files in `examples/import/` are generated: `cargo run -p motogp-core --example make_import_examples`.
- Keep the docs in step with the formats: `docs/IMPORT.md` (imports), `docs/LIVE.md` (live events), `docs/TRACKDAY.md` (track-day files).
- The version is set only in the root `Cargo.toml` (`[workspace.package]`). Release steps are in `CONTRIBUTING.md`.
