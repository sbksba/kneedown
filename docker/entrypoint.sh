#!/bin/sh
# First start: create the database, with demo data if SEED_DEMO=true.
# SEED_TRIBUTE=true also downloads, on this machine, Marc Márquez's last race
# (Valencia 2026) from the official results and its layout from
# OpenStreetMap. It runs in the background at every start and fetches only
# what is still missing, so a failed download (offline, busy server) or a
# database made before the layout existed is completed at the next start.
set -e
if [ ! -f "$MOTOGP_DB" ] && [ "$SEED_DEMO" = "true" ]; then
  motogp-ingest demo
fi
if [ "$SEED_TRIBUTE" = "true" ]; then
  (motogp-ingest tribute --if-missing || echo "tribute: not complete now (offline?); it is tried again at the next start" >&2) &
fi
exec "$@"
