#!/bin/sh
# First start: create the database, with demo data if SEED_DEMO=true.
set -e
if [ ! -f "$MOTOGP_DB" ]; then
  if [ "$SEED_DEMO" = "true" ]; then
    motogp-ingest demo
  fi
fi
exec "$@"
