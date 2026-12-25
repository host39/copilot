#!/usr/bin/env bash
# Runs the Bruno collection against the API.
#
# Without BASE_URL, it builds this checkout's API and runs it on its own throwaway database
# (created on the Postgres of `apps/api/.env.local`, migrated, and dropped afterwards) and its own
# port (BRUNO_PORT, default 3092), so it works next to a running `make dev` and never touches the
# development data. If something already answers on that port it refuses to run.
#
# With BASE_URL set explicitly, it tests the server already running there and starts nothing.
#
# It registers three run-unique accounts and passes their session tokens to the collection.
# On a database without accounts that first registration needs the setup token, and the account
# becomes the administrator; afterwards it needs open registration. So the server this script
# starts gets AUTH_REGISTRATION=open and AUTH_SETUP_TOKEN (the env file's, or a generated
# one), unless the shell sets them, PUBLIC_URL (the sign-in callback tests) and AUTH_PUBLIC_URL
# set to its own base URL, and stdio tool servers on (MCP_STDIO_ENABLED, MCP_STDIO_DIR in the run folder; the
# stdio tests, which also need the run's account to be the administrator). Against BASE_URL, pass
# the server's AUTH_SETUP_TOKEN in the shell or the env file when its database has no account
# yet.
#
# The provider and sharing tests (folders "04 Providers" and "12 Sharing") chat with the fake model
# server (scripts/tests/mockllm), which this script starts on BRUNO_MOCK_PORT (default 4092) unless
# something answers there already. The server it starts gets a providers file with the two
# connections to it that those folders expect ($RUN_DIR/providers.toml); a server at BASE_URL needs
# them in its own.
#
# Usage: bash scripts/test-bruno.sh                                  (with Postgres up)
#        BASE_URL=http://localhost:3001 bash scripts/test-bruno.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

ENV_FILE="apps/api/.env.local"
RUN_DIR="apps/api/tests/bruno/.run"
mkdir -p "$RUN_DIR"

up() {
  curl -sf "$1/health" >/dev/null
}

api_pid=""
mock_pid=""
db_created=""
cleanup() {
  for pid in "$api_pid" "$mock_pid"; do
    if [[ -n "$pid" ]]; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  if [[ -n "$db_created" ]]; then
    sql "DROP DATABASE IF EXISTS $DB_NAME WITH (FORCE)" || true
  fi
}
trap cleanup EXIT

# The fake model server for the provider and sharing tests.
mock_url="http://127.0.0.1:${BRUNO_MOCK_PORT:-4092}"
mock_key="${BRUNO_MOCK_KEY:-bruno-fake-key}"
if ! curl -sf "$mock_url/health" >/dev/null; then
  cargo build -q -p mockllm
  MOCKLLM_PORT="${BRUNO_MOCK_PORT:-4092}" MOCKLLM_KEY="$mock_key" MOCKLLM_CHUNK_MS=5 \
    "${CARGO_TARGET_DIR:-target}/debug/mockllm" >"$RUN_DIR/mockllm.log" 2>&1 &
  mock_pid=$!
  for _ in $(seq 1 50); do
    curl -sf "$mock_url/health" >/dev/null && break
    sleep 0.2
  done
  if ! curl -sf "$mock_url/health" >/dev/null; then
    echo "scripts.test-bruno.mockllm-not-ready $mock_url" >&2
    tail -n 20 "$RUN_DIR/mockllm.log" >&2 || true
    exit 1
  fi
fi

cat >"$RUN_DIR/providers.toml" <<EOF
default_model = "gateway/fake-chat"

[[connection]]
id = "gateway"
name = "Bruno Gateway"
preset = "custom"
api = "chat_completions"
base_url = "$mock_url/v1"
api_key = "$mock_key"
tags = ["team:shared"]

[[connection]]
id = "locked"
name = "Bruno Locked Gateway"
preset = "custom"
api = "chat_completions"
base_url = "$mock_url/v1"
api_key = "$mock_key"
tags = ["team:shared"]
access = "selected"
EOF

if [[ -n "${BASE_URL:-}" ]]; then
  if ! up "$BASE_URL"; then
    echo "scripts.test-bruno.not-reachable $BASE_URL (start the API there, or unset BASE_URL to start one)" >&2
    exit 1
  fi
else
  port="${BRUNO_PORT:-3092}"
  BASE_URL="http://localhost:$port"

  if up "$BASE_URL"; then
    echo "scripts.test-bruno.server-running $BASE_URL (stop it, or set BASE_URL=$BASE_URL to test it)" >&2
    exit 1
  fi

  export AUTH_REGISTRATION="${AUTH_REGISTRATION:-open}"
  if [[ -z "${AUTH_SETUP_TOKEN:-}" ]]; then
    AUTH_SETUP_TOKEN="$(bash scripts/with-env.sh "$ENV_FILE" bash -c 'printf "%s" "${AUTH_SETUP_TOKEN:-}"')"
  fi
  if [[ -z "$AUTH_SETUP_TOKEN" ]]; then
    AUTH_SETUP_TOKEN="$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
  fi
  export AUTH_SETUP_TOKEN
  # Tool server sign-in comes back to the server it started on (the callback tests).
  export PUBLIC_URL="$BASE_URL" AUTH_PUBLIC_URL="$BASE_URL"
  # stdio tool servers on, with their directories in this run's folder (the stdio tests).
  export MCP_STDIO_ENABLED=true
  export MCP_STDIO_DIR="$ROOT/$RUN_DIR/mcp-stdio"

  export PROVIDERS_FILE="$ROOT/$RUN_DIR/providers.toml"

  # A database of its own: the collection's first account must be the administrator.
  # shellcheck disable=SC2016
  read -r DB_HOST DB_PORT DB_USER DB_PASSWORD < <(bash scripts/with-env.sh "$ENV_FILE" \
    bash -c 'printf "%s %s %s %s\n" "${DB_HOST:-localhost}" "${DB_PORT:-5432}" "${DB_USER:-postgres}" "${DB_PASSWORD:-}"')
  export DB_HOST DB_PORT DB_USER DB_PASSWORD
  DB_NAME="copilot_bruno_$(date +%s)_$$"
  export DB_NAME PORT="$port" HOST=127.0.0.1
  sql() {
    PGPASSWORD="$DB_PASSWORD" bash "$ROOT/scripts/tests/psql.sh" -h "$DB_HOST" -p "$DB_PORT" -U "$DB_USER" \
      -d postgres -v ON_ERROR_STOP=1 -qAtc "$1" >/dev/null
  }
  sql "CREATE DATABASE $DB_NAME"
  db_created=yes

  cargo build -q -p copilot-api --bin server -p copilot-database --bin migrate
  bash scripts/with-env.sh "$ENV_FILE" "${CARGO_TARGET_DIR:-target}/debug/migrate" >"$RUN_DIR/migrate.log" 2>&1 || {
    echo "scripts.test-bruno.migrate-failed (see $RUN_DIR/migrate.log)" >&2
    exit 1
  }
  bash scripts/with-env.sh "$ENV_FILE" "${CARGO_TARGET_DIR:-target}/debug/server" >"$RUN_DIR/api.log" 2>&1 &
  api_pid=$!

  for _ in $(seq 1 50); do
    up "$BASE_URL" && break
    if ! kill -0 "$api_pid" 2>/dev/null; then
      break
    fi
    sleep 0.2
  done

  if ! up "$BASE_URL"; then
    echo "scripts.test-bruno.api-not-ready $BASE_URL" >&2
    tail -n 20 "$RUN_DIR/api.log" >&2 || true
    exit 1
  fi
  # The connections' models are read right after the start.
  for _ in $(seq 1 50); do
    [[ "$(grep -c 'core.providers.refreshed' "$RUN_DIR/api.log")" -ge 2 ]] && break
    sleep 0.2
  done
fi

setup_token="${AUTH_SETUP_TOKEN:-}"
if [[ -z "$setup_token" && -f "$ENV_FILE" ]]; then
  setup_token="$(bash scripts/with-env.sh "$ENV_FILE" bash -c 'printf "%s" "${AUTH_SETUP_TOKEN:-}"')"
fi

# The Bruno CLI has its own dev-only workspace and lockfile (scripts/tests/bruno), which
# `make setup` installs; install it here when it is missing (CI, or a checkout set up by hand).
BRU="$ROOT/scripts/tests/bruno/node_modules/.bin/bru"
if [[ ! -x "$BRU" ]]; then
  pnpm --dir scripts/tests/bruno install --frozen-lockfile
fi

# The collection cannot run an OPAQUE client, so its three accounts (the caller, another user, and
# the viewer of the sharing tests) are registered here.
run_id="$(date +%s)_$$"
account() {
  node scripts/tests/e2e/session.mjs "$BASE_URL" "bruno_$1_$run_id" \
    "bruno-$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')" "Bruno $1" "${2:-}"
}
token="$(account a "$setup_token")"
other_token="$(account b)"
viewer_token="$(account v)"

cd apps/api/tests/bruno
"$BRU" run --env development \
  --env-var "baseUrl=$BASE_URL" \
  --env-var "username=bruno_a_$run_id" \
  --env-var "token=$token" \
  --env-var "otherToken=$other_token" \
  --env-var "viewerToken=$viewer_token" \
  --env-var "mockUrl=$mock_url" \
  --env-var "mockKey=$mock_key"
