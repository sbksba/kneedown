#!/usr/bin/env bash
# Builds the online demo of the web-app into site/demo/ (or the folder given):
# a static copy that GitHub Pages serves next to the showcase site.
#
# No server runs there. The script starts the API once, on synthetic data
# (`motogp-ingest demo`), and saves its answers as .json files under api/.
# The app reads them in demo mode. "My track day" starts with the synthetic
# Barcelona sessions of examples/import/trackday. No Dorna data.
#
#   scripts/build-demo.sh            -> site/demo/
#   scripts/build-demo.sh /tmp/demo  -> another folder
#
# Needs: cargo, trunk, the wasm32-unknown-unknown target, curl, jq.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/site/demo}"
PORT="${DEMO_PORT:-8765}"
WORK="$(mktemp -d)"
API_PID=""
cleanup() {
	[[ -n "$API_PID" ]] && kill "$API_PID" 2>/dev/null || true
	rm -rf "$WORK"
}
trap cleanup EXIT
cd "$ROOT"

# 1. The web-app, with relative links: it is served under /<repo>/demo/.
(cd front && trunk build --release --locked --public-url ./ --dist "$WORK/dist")
# Demo mode: read the saved API answers, keep nothing after the tab closes.
sed -i 's|<meta charset="utf-8" />|&\n    <meta name="kneedown-demo" content="1" />|' "$WORK/dist/index.html"
grep -q 'name="kneedown-demo"' "$WORK/dist/index.html"
# No offline worker and no install in the demo.
sed -i '/rel="manifest"/d; /rel="apple-touch-icon"/d' "$WORK/dist/index.html"
rm -f "$WORK/dist/sw.js" "$WORK/dist/manifest.webmanifest" "$WORK/dist/.trunk-lock"

# 2. The API answers, from a server on synthetic data.
cargo build --release --locked -p motogp-api -p motogp-ingest
MOTOGP_DB="$WORK/demo.db" target/release/motogp-ingest demo
MOTOGP_DB="$WORK/demo.db" READ_ONLY=true LIVE_SOURCE=off PIT_SHARE=off PORT="$PORT" \
	STATIC_DIR="$WORK/dist" target/release/motogp-api &
API_PID=$!
ok=""
for _ in $(seq 1 30); do
	if curl --noproxy '*' -fsS "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then ok=1; break; fi
	sleep 1
done
[[ -n "$ok" ]] || { echo "the API did not start" >&2; exit 1; }

save() { # save /api/<path> as api/<path>.json
	mkdir -p "$(dirname "$WORK/dist$1.json")"
	curl --noproxy '*' -fsS "http://127.0.0.1:$PORT$1" -o "$WORK/dist$1.json"
}
save /api/seasons
for year in $(jq -r '.[]' "$WORK/dist/api/seasons.json"); do
	save "/api/seasons/$year/events"
	for id in $(jq -r '.[].sessions[].id' "$WORK/dist/api/seasons/$year/events.json"); do
		save "/api/sessions/$id/laps"
		save "/api/sessions/$id/stints"
		save "/api/sessions/$id/track" || echo "no layout for session $id"
	done
done

# 3. "My track day": the synthetic Barcelona sessions (session + backup).
TD=examples/import/trackday
jq -s '[.[0]] + .[1].sessions' "$TD/kneedown-session.json" "$TD/kneedown-backup.json" \
	>"$WORK/dist/sessions.json"

rm -rf "$OUT"
mkdir -p "$(dirname "$OUT")"
cp -r "$WORK/dist" "$OUT"
echo "demo written to $OUT"
