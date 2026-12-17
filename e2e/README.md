# End-to-end tests

```mermaid
flowchart LR
    T[Playwright tests] -->|Chromium, desktop and phone| W[web-app front/dist]
    W -->|HTTP, SSE| A[motogp-api :8123]
    A --> D[(target/e2e.db, demo data)]
```

These tests use the built web-app in a real browser, against a real
`motogp-api`. Playwright starts the server with fresh demo data. No test
uses the outside network: the weather calls are blocked.

## Run

1. **Build** the server and the web-app:

   ```bash
   cargo build -p motogp-api -p motogp-ingest
   (cd front && trunk build --release)
   ```

2. **Install** Playwright, one time:

   ```bash
   cd e2e
   npm ci
   npx playwright install chromium
   ```

3. **Run** the tests:

   ```bash
   npx playwright test            # all, desktop and phone
   npx playwright test share      # one file
   npx playwright test --ui       # watch them run
   ```

To use an installed Chrome instead of Playwright's Chromium, set
`CHROME_PATH=/usr/bin/google-chrome`.

## What the tests cover

| File | Path through the app |
|---|---|
| `analysis.spec.js` | Demo Grand Prix opens; language kept after a reload; map tilts to ISO and turns with a tween |
| `trackday.spec.js` | Import GPX, VBO and Kneedown files; the session stays after a reload |
| `share.spec.js` | Share link opened in another browser, kept, compared; a changed file is refused |
| `live.spec.js` | Phone replays a ride as live; the pits and the follow link see it until "session over" |

## Add a test

- **Use** `open(page)` from `tests/helpers.js`. It sets English, blocks the
  outside network and collects page errors.
- **Find** elements by role and text first, by CSS class only when the
  element has no role.
- **Give** each test its own data (pit room, share, imported file). The
  tests run side by side on one server.
