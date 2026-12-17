#!/usr/bin/env bash
# Kneedown demo in one command: a server with the demo data, then a
# synthetic race injected live, as an engineer's timing system would do.
#
# Makes an IMPORT_TOKEN the first time and keeps it in .env (only you can
# read it; docker/podman compose read the same file). Starts the server
# (Podman, else Docker, else the code with cargo), fills it with
# `motogp-ingest demo` (and the tribute when online), then replays the demo
# race through `motogp-ingest inject`. Ctrl-C stops everything.
#
#   scripts/demo.sh                 container: published image, else local build
#   scripts/demo.sh --cargo         from this checkout (needs Rust and front/dist)
#   scripts/demo.sh --speed 20      faster replay (default 10)
#   scripts/demo.sh --no-live       demo data only, nothing injected
set -euo pipefail

PORT=8000
SPEED=10
MODE=""
LIVE=1
IMAGE="${KNEEDOWN_IMAGE:-ghcr.io/sbksba/kneedown:latest}"
LOCAL_IMAGE=localhost/motogp-stints:latest
NAME=kneedown-demo
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ENV_FILE="$ROOT/.env"

usage() {
	sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
	cat <<'USAGE'
Options:
  --cargo           run from source instead of a container
  --speed N         replay speed, default 10 (×10 real time)
  --no-live         do not inject the live race
  --port N          local port, default 8000
  --image IMAGE     default: $KNEEDOWN_IMAGE or ghcr.io/sbksba/kneedown:latest
USAGE
}

while [[ $# -gt 0 ]]; do
	case "$1" in
	--cargo) MODE=cargo; shift ;;
	--speed) SPEED="${2:?}"; shift 2 ;;
	--no-live) LIVE=0; shift ;;
	--port) PORT="${2:?}"; shift 2 ;;
	--image) IMAGE="${2:?}"; shift 2 ;;
	-h | --help) usage; exit 0 ;;
	*) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
	esac
done
[[ "$PORT" =~ ^[0-9]+$ ]] || { echo "--port must be a number" >&2; exit 2; }
[[ "$SPEED" =~ ^[0-9]+([.][0-9]+)?$ ]] || { echo "--speed must be a number" >&2; exit 2; }

if [[ -z "$MODE" ]]; then
	if command -v podman >/dev/null; then MODE=podman
	elif command -v docker >/dev/null; then MODE=docker
	elif command -v cargo >/dev/null; then MODE=cargo
	else echo "Podman, Docker or Rust (cargo) is needed." >&2; exit 1; fi
fi

# 1. The token: read from .env, else made once and written there.
TOKEN=""
if [[ -f "$ENV_FILE" ]]; then
	TOKEN="$(sed -n 's/^IMPORT_TOKEN=//p' "$ENV_FILE" | tail -n1 | tr -d "\"' ")"
fi
if [[ ${#TOKEN} -lt 16 ]]; then
	if command -v openssl >/dev/null; then TOKEN="$(openssl rand -hex 24)"
	else TOKEN="$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')"; fi
	touch "$ENV_FILE" && chmod 600 "$ENV_FILE"
	sed -i.bak '/^IMPORT_TOKEN=/d' "$ENV_FILE" && rm -f "$ENV_FILE.bak"
	echo "IMPORT_TOKEN=$TOKEN" >>"$ENV_FILE"
	echo "New IMPORT_TOKEN written to .env (keep it secret; compose reads it too)."
fi

if curl --noproxy "*" -fsS -m 2 "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then
	echo "Port $PORT is already in use (another Kneedown? stop it, or use --port 8001)." >&2
	exit 1
fi

SERVER_PID=""
DATA=""
cleanup() {
	trap - EXIT INT TERM
	echo
	echo "Stopping…"
	if [[ "$MODE" == cargo ]]; then
		[[ -n "$SERVER_PID" ]] && kill "$SERVER_PID" 2>/dev/null || true
		[[ -n "$DATA" ]] && rm -rf "$DATA"
	else
		"$MODE" rm -f "$NAME" >/dev/null 2>&1 || true
	fi
	echo "Stopped."
}
trap cleanup EXIT
trap 'cleanup; exit 0' INT TERM

# 2. The server, with its demo data (and the tribute, when online).
if [[ "$MODE" == cargo ]]; then
	[[ -f "$ROOT/front/dist/index.html" ]] || {
		echo "No web-app build: run '(cd front && trunk build --release)' first." >&2
		exit 1
	}
	(cd "$ROOT" && cargo build -q --release -p motogp-api -p motogp-ingest)
	BIN="$ROOT/target/release"
	# shortcut: a throw-away database per run; use MOTOGP_DB to keep one.
	DATA="$(mktemp -d -t kneedown-demo.XXXXXX)"
	export MOTOGP_DB="${MOTOGP_DB:-$DATA/demo.db}"
	"$BIN/motogp-ingest" demo
	"$BIN/motogp-ingest" tribute --if-missing 2>/dev/null &
	(cd "$ROOT" && PORT="$PORT" IMPORT_TOKEN="$TOKEN" LIVE_SOURCE=off \
		STATIC_DIR=front/dist exec "$BIN/motogp-api") &
	SERVER_PID=$!
	ingest() { "$BIN/motogp-ingest" "$@"; }
else
	if ! "$MODE" image inspect "$IMAGE" >/dev/null 2>&1 && ! "$MODE" pull -q "$IMAGE" >/dev/null 2>&1; then
		if "$MODE" image inspect "$LOCAL_IMAGE" >/dev/null 2>&1; then
			echo "Cannot pull $IMAGE: using the local build $LOCAL_IMAGE." >&2
			IMAGE="$LOCAL_IMAGE"
		else
			echo "Cannot pull $IMAGE and there is no local build. Build one with:" >&2
			echo "  $MODE build -t $LOCAL_IMAGE .    (or run with --cargo)" >&2
			exit 1
		fi
	fi
	"$MODE" rm -f "$NAME" >/dev/null 2>&1 || true
	# No volume: the demo starts clean each time.
	"$MODE" run -d --name "$NAME" -p "127.0.0.1:$PORT:8000" \
		-e IMPORT_TOKEN="$TOKEN" -e SEED_DEMO=true -e SEED_TRIBUTE=true -e LIVE_SOURCE=off \
		"$IMAGE" >/dev/null
	ingest() { "$MODE" exec "$NAME" motogp-ingest "$@"; }
fi

for _ in $(seq 1 60); do
	curl --noproxy "*" -fsS -m 2 "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1 && break
	sleep 0.5
done
curl --noproxy "*" -fsS -m 2 "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1 || {
	echo "The server did not start." >&2
	[[ "$MODE" != cargo ]] && "$MODE" logs "$NAME" >&2
	exit 1
}

echo
echo "Kneedown demo: http://localhost:$PORT"
echo "  MotoGP tab: the demo Grand Prix (and Valencia 2026 when the tribute downloaded)."
echo "  Import tab: paste the IMPORT_TOKEN from .env to send your own files."

# 3. The live race, as an engineer's timing system would push it.
if [[ "$LIVE" == 1 ]]; then
	echo "  Live: open the MotoGP tab, map 'Live'. Injecting the demo race at ×$SPEED…"
	if [[ "$MODE" == cargo ]]; then
		ingest inject --url "http://127.0.0.1:$PORT" --token "$TOKEN" \
			--session demo-rac --speed "$SPEED" --gps-every-ms 500
	else
		ingest inject --url http://127.0.0.1:8000 \
			--session demo-rac --speed "$SPEED" --gps-every-ms 500
	fi
	echo "Race over. The server keeps running: Ctrl-C to stop."
else
	echo "Ctrl-C to stop."
fi
wait "${SERVER_PID:-}" 2>/dev/null || while true; do sleep 3600; done
