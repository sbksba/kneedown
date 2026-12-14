# Kneedown on phones and tablets

Kneedown is a **progressive web app (PWA)**: open it in the browser, then install it on the home screen. It then opens full screen like an app, keeps working offline for what does not need the server, and updates itself when the server has a new version. A native app built with [Tauri 2](https://v2.tauri.app/) will follow; the web-app is already prepared for it (see below).

## Installing

The page must come over **HTTPS** (or `localhost`): a hosted server, or the pits' laptop behind a tunnel ([PITS.md](PITS.md)).

| Device | How |
|---|---|
| Android (Chrome, Edge, Samsung Internet) | Menu ⋮ → **Install app** (or the install banner) |
| iPhone / iPad (Safari) | Share → **Add to Home Screen** |
| Computer (Chrome, Edge) | Install icon at the right of the address bar |

## What works offline

A service worker (`front/sw.js`) keeps the app and the last data you looked at:

- **My track day**: everything, including live timing from the phone's GPS. Sessions are stored on the device.
- **MotoGP analysis**: the seasons, sessions, laps and circuits already opened, as last seen.
- **Not offline**: live MotoGP timing, sharing with the pits, pit boards and imports, which need the server. They are never cached.

Pages always try the network first, so a new version is used as soon as the server is reachable; the app's files are then refreshed in the background. Each release has its own cache (`kneedown-<version>`, the version being the one of the root `Cargo.toml`): the first visit after an update installs the new worker and drops the old cache. The version shows at the bottom of every page.

## Limits of a web app, and why Tauri later

A browser only gives GPS to the page while it is on screen: Kneedown keeps the screen on during live timing (Wake Lock), but if the phone locks or another app comes to the front, fixes stop. Browsers on iOS have no Web Bluetooth, so Bluetooth GPS loggers (RaceBox and others) are out of reach. A native shell lifts both limits.

## Ready for Tauri 2

The plan: wrap the same Leptos front (`front/dist`) in a Tauri 2 shell for Android and iOS, and add native plugins for background location, Bluetooth LE and keep-awake. What is already in place:

- **Server address.** In a native shell the page is local, so API calls need an absolute address. Every call goes through `api()` in `front/src/main.rs`: same origin by default (web and PWA), or the address saved in `localStorage` under `kneedown.server`, or given in a `<meta name="kneedown-server" content="https://…">` tag of the shell's page. Links and QR codes (pit sharing, pit boards) use that address too.
- **CORS.** The API already answers cross-origin requests, so a shell served from `tauri://localhost` can reach it.
- **No service worker in the shell.** It is only registered in a browser (not when `window.__TAURI_INTERNALS__` exists); the shell serves the app files itself.
- **One code base.** No browser-only API is required for the core features: geolocation, wake lock, storage and fetch all exist in the Tauri web view, and native plugins will take over where they are better.
