#!/bin/sh
# First start: create the database, with demo data if SEED_DEMO=true.
# SEED_TRIBUTE=true also downloads, on this machine, Marc Márquez's last race
# (Valencia 2026) from the official results; without network it is skipped.
set -e
if [ ! -f "$MOTOGP_DB" ]; then
  if [ "$SEED_DEMO" = "true" ]; then
    motogp-ingest demo
  fi
  if [ "$SEED_TRIBUTE" = "true" ]; then
    motogp-ingest tribute || echo "tribute: could not download Valencia 2026 now (offline?); run 'motogp-ingest tribute' later" >&2
  fi
fi
exec "$@"
