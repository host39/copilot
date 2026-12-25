#!/usr/bin/env bash
# Browser test at phone size (scripts/tests/e2e, Playwright with the system's Google Chrome): the server
# serving the production web bundle, against the fake model server, on a throwaway database.
#
# It creates a database (copilot_e2e_<random>), migrates it, starts mockllm and the server (with
# WEB_DIR pointing at the built bundle, as in the image), and prepares over HTTP what a person
# would have set up before picking up their phone: the administrator account, a
# providers file with a connection to the fake server (the `openai` preset, so the Responses API)
# that offers only fake-chat, the fake MCP server as a tool server that asks before each call, and
# a repository with the plugin kit's example (scripts/tests/plugin-repository.mjs). Then
# `pnpm --filter @copilot/e2e e2e` runs the tests in scripts/tests/e2e/tests against it, and
# everything stops and the database is dropped (E2E_KEEP=1 keeps the database).
#
# Settings: DB_HOST, DB_PORT, DB_USER, DB_PASSWORD (the shell, then apps/api/.env.local, then
# localhost:5432 and postgres/postgres); E2E_API_PORT (3095), E2E_FAKE_PORT (4095), and
# E2E_PLUGINS_PORT (4094); E2E_BIN_DIR, a folder with prebuilt `server`, `migrate`, and `mockllm` (CI), otherwise this
# checkout's debug builds. The web bundle is built for the run into target/e2e/web the way the
# image builds it (no `.env` files, so no PUBLIC_API_URL: the app calls the server that served
# it). Needs curl, jq, Node.js, psql, the wasm32-unknown-unknown target, and Google Chrome
# (Playwright's `chrome` channel).
#
# Usage: bash scripts/tests/e2e.sh [playwright arguments]   (needs Postgres)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

ENV_FILE="apps/api/.env.local"
if [[ -z "${E2E_ENV_LOADED:-}" && -f "$ENV_FILE" ]]; then
  export E2E_ENV_LOADED=1
  exec bash scripts/with-env.sh "$ENV_FILE" bash "$0" "$@"
fi

TARGET="${CARGO_TARGET_DIR:-target}"
[[ "$TARGET" == /* ]] || TARGET="$ROOT/$TARGET"
RUN_DIR="$TARGET/e2e"
mkdir -p "$RUN_DIR"

export DB_HOST="${DB_HOST:-localhost}"
export DB_PORT="${DB_PORT:-5432}"
export DB_USER="${DB_USER:-postgres}"
export DB_PASSWORD="${DB_PASSWORD:-postgres}"
API_PORT="${E2E_API_PORT:-3095}"
FAKE_PORT="${E2E_FAKE_PORT:-4095}"
PLUGINS_PORT="${E2E_PLUGINS_PORT:-4094}"
API="http://127.0.0.1:$API_PORT"
FAKE="http://127.0.0.1:$FAKE_PORT"
PLUGINS="http://127.0.0.1:$PLUGINS_PORT"
WEB="$RUN_DIR/web"
FAKE_KEY="e2e-key-$(head -c 8 /dev/urandom | od -An -tx1 | tr -d ' \n')"
SETUP_TOKEN="e2e-setup-$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
PASSWORD="e2e-password-$(head -c 6 /dev/urandom | od -An -tx1 | tr -d ' \n')"
DB="copilot_e2e_$(head -c 6 /dev/urandom | od -An -tx1 | tr -d ' \n')"

fail() {
  echo "scripts.e2e.failed $*" >&2
  exit 1
}

pass() {
  echo "scripts.e2e.passed $*"
}

for tool in curl jq node; do
  command -v "$tool" >/dev/null || fail "missing $tool"
done
for url in "$API" "$FAKE" "$PLUGINS"; do
  if curl -s -o /dev/null "$url"; then
    fail "something already answers on $url (stop it, or set E2E_API_PORT / E2E_FAKE_PORT / E2E_PLUGINS_PORT)"
  fi
done

sql() {
  PGPASSWORD="$DB_PASSWORD" bash "$ROOT/scripts/tests/psql.sh" -h "$DB_HOST" -p "$DB_PORT" -U "$DB_USER" -d postgres \
    -v ON_ERROR_STOP=1 -qAtc "$1"
}

fake_pid=""
api_pid=""
plugins_pid=""
created=""
cleanup() {
  local code=$?
  for pid in "$api_pid" "$fake_pid" "$plugins_pid"; do
    if [[ -n "$pid" ]]; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  if [[ $code -ne 0 ]]; then
    for log in api mockllm; do
      if [[ -s "$RUN_DIR/$log.log" ]]; then
        echo "--- last lines of $RUN_DIR/$log.log" >&2
        tail -n 25 "$RUN_DIR/$log.log" >&2
      fi
    done
  fi
  if [[ -n "$created" ]]; then
    if [[ -n "${E2E_KEEP:-}" ]]; then
      echo "scripts.e2e.kept $DB"
    else
      sql "DROP DATABASE IF EXISTS $DB WITH (FORCE)" || echo "scripts.e2e.drop-failed $DB" >&2
    fi
  fi
  exit "$code"
}
trap cleanup EXIT

if [[ -n "${E2E_BIN_DIR:-}" ]]; then
  BIN="$(cd "$E2E_BIN_DIR" && pwd)"
else
  # One build per package, as scripts/tests/smoke.sh builds them.
  cargo build -q -p copilot-api --bin server
  cargo build -q -p copilot-database --bin migrate
  cargo build -q -p mockllm
  BIN="$TARGET/debug"
fi
for binary in server migrate mockllm; do
  [[ -x "$BIN/$binary" ]] || fail "no executable $BIN/$binary"
done
(cd packages/plugin-kit && cargo build -q --workspace --release --target wasm32-unknown-unknown --locked)
rm -rf "$WEB"
env -u PUBLIC_API_URL pnpm --filter @copilot/web exec rsbuild build --no-env --dist-path "$WEB" \
  >"$RUN_DIR/web.log" 2>&1 || fail "the web build (see $RUN_DIR/web.log)"
[[ -f "$WEB/index.html" ]] || fail "the web build wrote no index.html to $WEB"

sql "CREATE DATABASE $DB" || fail "could not create the database $DB on $DB_HOST:$DB_PORT"
created=yes
DB_NAME="$DB" ENVIRONMENT=local "$BIN/migrate" >"$RUN_DIR/migrate.log" 2>&1 ||
  fail "migrate (see $RUN_DIR/migrate.log)"

MOCKLLM_PORT="$FAKE_PORT" MOCKLLM_KEY="$FAKE_KEY" MOCKLLM_CHUNK_MS=5 \
  "$BIN/mockllm" >"$RUN_DIR/mockllm.log" 2>&1 &
fake_pid=$!
cat >"$RUN_DIR/providers.toml" <<EOF
[[connection]]
id = "openai"
name = "Fake OpenAI"
preset = "openai"
base_url = "$FAKE/v1"
api_key = "$FAKE_KEY"
models = [{ id = "fake-chat" }, { id = "fake-artist" }]
EOF
wait_for() {
  local url="$1" pid="$2"
  for _ in $(seq 1 100); do
    curl -sf "$url" >/dev/null && return 0
    kill -0 "$pid" 2>/dev/null || return 1
    sleep 0.2
  done
  return 1
}
PORT="$PLUGINS_PORT" \
  MODULE=packages/plugin-kit/target/wasm32-unknown-unknown/release/copilot_plugin_example.wasm \
  node scripts/tests/plugin-repository.mjs >"$RUN_DIR/plugins.log" 2>&1 &
plugins_pid=$!
wait_for "$PLUGINS/copilot-plugins.json" "$plugins_pid" || fail "the plugin's repository did not start"
# The server reads the models right after it starts, so the fake server comes first.
wait_for "$FAKE/health" "$fake_pid" || fail "mockllm did not start on $FAKE"
env -u CORS_ALLOWED_ORIGINS \
  ENVIRONMENT=local HOST=127.0.0.1 PORT="$API_PORT" LOG_LEVEL=info WEB_DIR="$WEB" \
  DB_HOST="$DB_HOST" DB_PORT="$DB_PORT" DB_USER="$DB_USER" DB_PASSWORD="$DB_PASSWORD" DB_NAME="$DB" \
  SECRET_KEY="$(head -c 32 /dev/urandom | base64 | tr -d '\n')" \
  PROVIDERS_FILE="$RUN_DIR/providers.toml" FEATURE_RAG=true \
  ALLOW_PRIVATE_NETWORK=admins AUTH_REGISTRATION=off AUTH_SETUP_TOKEN="$SETUP_TOKEN" \
  AUTH_PUBLIC_URL="$API" AUTH_OPAQUE_SETUP="$("$BIN/server" opaque-setup)" \
  AUTH_ENCRYPTION_KEY="$(head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=\n')" \
  "$BIN/server" >"$RUN_DIR/api.log" 2>&1 &
api_pid=$!
wait_for "$API/health/ready" "$api_pid" || fail "the server did not get ready on $API"

# --- What the person set up before (over HTTP) --------------------------------------------------

token=""
body=""
# request <method> <path> [json]: the body of a successful answer in $body.
request() {
  local args=(-sS -o "$RUN_DIR/body" -w '%{http_code}' -X "$1" "$API/api$2") status
  if [[ -n "$token" ]]; then args+=(-H "authorization: Bearer $token"); fi
  if [[ $# -ge 3 ]]; then args+=(-H 'content-type: application/json' --data "$3"); fi
  status="$(curl "${args[@]}")"
  body="$(cat "$RUN_DIR/body")"
  [[ "$status" == 2* ]] || fail "$1 $2: HTTP $status: $body"
}

token="$(node scripts/tests/e2e/session.mjs "$API" phone "$PASSWORD" Phone "$SETUP_TOKEN")" ||
  fail "the first account"
request POST /tool-servers "{\"name\":\"Fake tools\",\"url\":\"$FAKE/mcp\",\"approval\":\"ask\"}"
server="$(jq -er .data.id <<<"$body")"
request POST "/tool-servers/$server/test"
request POST /plugin-sources "{\"kind\":\"repository\",\"link\":{\"url\":\"$PLUGINS\"}}"
pass "server on $API with the administrator, a connection, a tool server, and a plugin source"

# --- The browser -------------------------------------------------------------------------------

E2E_BASE_URL="$API" E2E_PLUGINS="$PLUGINS" E2E_USERNAME=phone E2E_PASSWORD="$PASSWORD" E2E_OUTPUT="$RUN_DIR/results" \
  pnpm --filter @copilot/e2e e2e "$@"
pass "the phone-size browser tests"
