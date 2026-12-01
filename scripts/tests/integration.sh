#!/usr/bin/env bash
# The checks that need Postgres, as the last step of `make check`: the database tests, the Bruno
# collection, the smoke test, the upgrade check, and (when Google Chrome is installed) the
# phone-size browser test. Each creates its own throwaway database or account, so the
# development data is never touched.
#
# It sets up what it needs by itself: the env files (scripts/env.dev.sh, which never changes an
# existing value) and the development Postgres (`pnpm db:start`, Docker) when nothing answers on
# DB_HOST:DB_PORT. It fails, naming what to install, when a tool is missing, instead of
# skipping. CI runs the scripts one by one instead.
#
# Usage: bash scripts/tests/integration.sh   (part of `make check`)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

fail() {
  echo "scripts.integration.failed $*" >&2
  exit 1
}

ENV_FILE="apps/api/.env.local"
[[ -f "$ENV_FILE" ]] || bash scripts/env.dev.sh

missing=()
for tool in curl jq git; do
  command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
done
if [[ ${#missing[@]} -gt 0 ]]; then
  fail "missing ${missing[*]}: install with \`sudo apt-get install ${missing[*]}\` (Debian, Ubuntu) or \`brew install ${missing[*]}\` (macOS)"
fi

# The shell wins over the file, as everywhere else (scripts/with-env.sh).
read -r host port < <(bash scripts/with-env.sh "$ENV_FILE" \
  bash -c 'printf "%s %s\n" "${DB_HOST:-localhost}" "${DB_PORT:-5432}"')
reachable() {
  (exec 3<>"/dev/tcp/$host/$port") 2>/dev/null
}
if ! reachable; then
  command -v docker >/dev/null 2>&1 ||
    fail "Postgres is not reachable on $host:$port and Docker is not installed to start it"
  echo "scripts.integration.starting-postgres pnpm db:start" >&2
  pnpm db:start || fail "could not start Postgres with \`pnpm db:start\` (is Docker running?)"
  for _ in $(seq 1 50); do
    reachable && break
    sleep 0.2
  done
  reachable || fail "Postgres did not answer on $host:$port after \`pnpm db:start\`"
fi

# The upgrade check compares with the previous release tag, so it needs the whole history.
if [[ "$(git rev-parse --is-shallow-repository)" == true ]]; then
  git fetch --quiet --unshallow --tags || fail "could not fetch the full git history for the upgrade check"
fi

bash scripts/with-env.sh "$ENV_FILE" bash scripts/tests/test-db.sh
bash scripts/tests/test-bruno.sh
bash scripts/tests/smoke.sh
bash scripts/tests/check-upgrade.sh

if command -v google-chrome >/dev/null 2>&1 || command -v google-chrome-stable >/dev/null 2>&1 ||
  [[ -x "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" ]]; then
  bash scripts/tests/e2e.sh
else
  echo "scripts.integration.skipped-e2e Google Chrome is not installed; install it to run the phone-size browser test" >&2
fi
