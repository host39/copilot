#!/usr/bin/env bash
# `psql` for the test scripts: the local client when it is installed, otherwise the one inside
# the development Postgres container (`docker compose`, service `postgres`), so a machine with
# only Docker runs every test too. Inside the container the server is local, so -h and -p are
# dropped; PGPASSWORD and every other argument pass through.
#
# Usage: bash scripts/tests/psql.sh [psql arguments...]
set -euo pipefail

if command -v psql >/dev/null 2>&1; then
  exec psql "$@"
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
args=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    -h | -p) shift 2 ;;
    -h* | -p*) shift ;;
    *) args+=("$1") && shift ;;
  esac
done

if ! docker compose -f "$ROOT/docker-compose.yml" ps --status running --services 2>/dev/null | grep -qx postgres; then
  echo "scripts.psql.missing install the Postgres client (psql), or start the development Postgres with \`pnpm db:start\`" >&2
  exit 1
fi
exec docker compose -f "$ROOT/docker-compose.yml" exec -T -e PGPASSWORD="${PGPASSWORD:-}" postgres psql "${args[@]}"
