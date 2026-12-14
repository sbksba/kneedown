#!/usr/bin/env bash
# Kneedown on a laptop at the track, reachable by the riders' phones.
#
# Starts the container (Podman, else Docker) on 127.0.0.1 and an HTTPS
# tunnel in front of it, sets PUBLIC_URL so the pit board's QR code points at
# the tunnel, and stops everything on Ctrl-C. See docs/PITS.md.
#
#   deploy/trackside.sh                      Cloudflare quick tunnel, no account
#   deploy/trackside.sh --tunnel tailscale   Tailscale Funnel (stable address)
#   deploy/trackside.sh --public-url https://pits.example.org
#                                            your own tunnel already pointing here
set -euo pipefail

PORT=8000
TUNNEL=cloudflare
PUBLIC_URL=""
IMAGE="${KNEEDOWN_IMAGE:-ghcr.io/sbksba/kneedown:latest}"
LOCAL_IMAGE=localhost/motogp-stints:latest
NAME=kneedown-trackside
VOLUME=kneedown-data

usage() {
	sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
	cat <<'USAGE'
Options:
  --tunnel cloudflare|tailscale|none   default: cloudflare
  --public-url URL                     address phones use (implies --tunnel none)
  --port N                             local port, default 8000
  --image IMAGE                        default: $KNEEDOWN_IMAGE or ghcr.io/sbksba/kneedown:latest
USAGE
}

while [[ $# -gt 0 ]]; do
	case "$1" in
	--tunnel) TUNNEL="${2:?}"; shift 2 ;;
	--public-url) PUBLIC_URL="${2:?}"; TUNNEL=none; shift 2 ;;
	--port) PORT="${2:?}"; shift 2 ;;
	--image) IMAGE="${2:?}"; shift 2 ;;
	-h | --help) usage; exit 0 ;;
	*) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
	esac
done
[[ "$PORT" =~ ^[0-9]+$ ]] || { echo "--port must be a number" >&2; exit 2; }

if command -v podman >/dev/null; then ENGINE=podman
elif command -v docker >/dev/null; then ENGINE=docker
else echo "Podman or Docker is needed." >&2; exit 1; fi

LOG="$(mktemp -t kneedown-tunnel.XXXXXX)"
TUNNEL_PID=""
cleanup() {
	trap - EXIT INT TERM
	echo
	echo "Stopping…"
	[[ -n "$TUNNEL_PID" ]] && kill "$TUNNEL_PID" 2>/dev/null || true
	[[ "$TUNNEL" == tailscale ]] && tailscale funnel --https=443 "localhost:$PORT" off >/dev/null 2>&1 || true
	"$ENGINE" stop -t 5 "$NAME" >/dev/null 2>&1 || true
	"$ENGINE" rm -f "$NAME" >/dev/null 2>&1 || true
	rm -f "$LOG"
	echo "Stopped. Sessions saved on the server stay in the '$VOLUME' volume."
}
trap cleanup EXIT INT TERM

# Something already answers on the port (often `compose up`): say so now.
if curl --noproxy "*" -fsS -m 2 "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then
	echo "Port $PORT is already in use (another Kneedown? stop it with 'podman compose down', or use --port 8001)." >&2
	exit 1
fi

# The published image, else the one built from this checkout by compose.
if ! "$ENGINE" image exists "$IMAGE" 2>/dev/null && ! "$ENGINE" pull -q "$IMAGE" >/dev/null 2>&1; then
	if "$ENGINE" image exists "$LOCAL_IMAGE" 2>/dev/null || "$ENGINE" image inspect "$LOCAL_IMAGE" >/dev/null 2>&1; then
		echo "Cannot pull $IMAGE (private package or no release yet): using the local build $LOCAL_IMAGE." >&2
		IMAGE="$LOCAL_IMAGE"
	else
		echo "Cannot pull $IMAGE and there is no local build. Build one from this folder with:" >&2
		echo "  $ENGINE build -t $LOCAL_IMAGE .        (then run this script again)" >&2
		exit 1
	fi
fi

case "$TUNNEL" in
cloudflare)
	command -v cloudflared >/dev/null || {
		echo "cloudflared is not installed: see docs/PITS.md (Fedora: sudo dnf install https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-x86_64.rpm)." >&2
		exit 1
	}
	# A quick tunnel needs no account; its address changes on every start.
	cloudflared tunnel --no-autoupdate --url "http://127.0.0.1:$PORT" >"$LOG" 2>&1 &
	TUNNEL_PID=$!
	for _ in $(seq 1 60); do
		PUBLIC_URL="$(grep -Eo 'https://[a-z0-9-]+\.trycloudflare\.com' "$LOG" | head -n1 || true)"
		[[ -n "$PUBLIC_URL" ]] && break
		kill -0 "$TUNNEL_PID" 2>/dev/null || break
		sleep 0.5
	done
	[[ -n "$PUBLIC_URL" ]] || { echo "The Cloudflare tunnel did not start:" >&2; tail -n 20 "$LOG" >&2; exit 1; }
	;;
tailscale)
	command -v tailscale >/dev/null || { echo "tailscale is not installed: see docs/PITS.md." >&2; exit 1; }
	tailscale funnel --bg --https=443 "localhost:$PORT" >/dev/null
	HOST="$(tailscale status --json | python3 -c 'import json,sys; print(json.load(sys.stdin)["Self"]["DNSName"].rstrip("."))')"
	PUBLIC_URL="https://$HOST"
	;;
none) ;;
*) echo "--tunnel must be cloudflare, tailscale or none" >&2; exit 2 ;;
esac

"$ENGINE" rm -f "$NAME" >/dev/null 2>&1 || true
# Only the tunnel (and this laptop) reach the server.
"$ENGINE" run -d --name "$NAME" \
	-p "127.0.0.1:$PORT:8000" \
	-v "$VOLUME:/data" \
	-e PUBLIC_URL="$PUBLIC_URL" \
	-e SEED_DEMO="${SEED_DEMO:-true}" \
	-e SEED_TRIBUTE="${SEED_TRIBUTE:-false}" \
	-e LIVE_SOURCE="${LIVE_SOURCE:-off}" \
	"$IMAGE" >/dev/null

for _ in $(seq 1 60); do
	curl --noproxy "*" -fsS "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1 && break
	"$ENGINE" container inspect -f '{{.State.Running}}' "$NAME" 2>/dev/null | grep -q true || {
		echo "The container stopped:" >&2; "$ENGINE" logs "$NAME" >&2; exit 1; }
	sleep 0.5
done
curl --noproxy "*" -fsS "http://127.0.0.1:$PORT/api/health" >/dev/null || { echo "Kneedown did not answer on port $PORT." >&2; exit 1; }

LOCAL="http://localhost:$PORT/?board=new"
cat <<MSG

  Kneedown is running.
  On this laptop:  http://localhost:$PORT  (open "Pit board", or $LOCAL)
  Phones reach:    ${PUBLIC_URL:-nothing yet: give --public-url or a tunnel}

  Press Ctrl-C to stop the server and the tunnel.

MSG
command -v xdg-open >/dev/null && [[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]] && xdg-open "$LOCAL" >/dev/null 2>&1 || true

# Stay in the foreground; stop if the tunnel or the container stops.
while true; do
	if [[ -n "$TUNNEL_PID" ]] && ! kill -0 "$TUNNEL_PID" 2>/dev/null; then
		echo "The tunnel stopped:" >&2; tail -n 20 "$LOG" >&2; exit 1
	fi
	"$ENGINE" container inspect -f '{{.State.Running}}' "$NAME" 2>/dev/null | grep -q true || {
		echo "The container stopped." >&2; exit 1; }
	sleep 2
done
