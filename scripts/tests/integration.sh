#!/usr/bin/env bash
# The checks that need Postgres, as the last step of `make check`: the database tests, the Bruno
# collection, the smoke test, the upgrade check, and (when Google Chrome is installed) the
# phone-size browser test. Each creates its own throwaway database or account, so the
# development data is never touched.
#
# Without a reachable Postgres (DB_HOST and DB_PORT from the shell, then apps/api/.env.local) it
# prints why and skips; start it with `make dev` or `pnpm db:start`. CI runs the scripts one by
# one instead.
#
# Usage: bash scripts/tests/integration.sh   (part of `make check`)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

ENV_FILE="apps/api/.env.local"
if [[ ! -f "$ENV_FILE" ]]; then
  echo "scripts.integration.skipped no $ENV_FILE (run \`make setup\`)" >&2
  exit 0
fi

# The shell wins over the file, as everywhere else (scripts/with-env.sh).
read -r host port < <(bash scripts/with-env.sh "$ENV_FILE" \
  bash -c 'printf "%s %s\n" "${DB_HOST:-localhost}" "${DB_PORT:-5432}"')
if ! (exec 3<>"/dev/tcp/$host/$port") 2>/dev/null; then
  echo "scripts.integration.skipped Postgres is not reachable on $host:$port (start it with \`pnpm db:start\`)" >&2
  exit 0
fi

bash scripts/with-env.sh "$ENV_FILE" bash scripts/tests/test-db.sh
bash scripts/tests/test-bruno.sh
bash scripts/tests/smoke.sh
bash scripts/tests/check-upgrade.sh

if command -v google-chrome >/dev/null 2>&1 || command -v google-chrome-stable >/dev/null 2>&1; then
  bash scripts/tests/e2e.sh
else
  echo "scripts.integration.skipped-e2e Google Chrome is not installed (the browser test uses it)" >&2
fi
