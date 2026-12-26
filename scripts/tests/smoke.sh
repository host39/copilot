#!/usr/bin/env bash
# Smoke test: Copilot's API against the fake model server (scripts/tests/mockllm), over HTTP only.
#
# It creates a throwaway database (copilot_smoke_<random>) on the DB_* server, migrates it,
# starts mockllm and the API on ports of their own, and drives the API the way a person would:
#
#   1. register the first account with the setup token;
#   2. the connections of the providers file this script writes, all to the fake server, are read
#      at startup. An OpenAI-compatible one (the `openai` preset on Chat Completions, with the
#      fake's base URL): chat "hello" (streamed "You said: hello" with usage and the cost
#      estimated from the file's price), then "failed 403" (a PROVIDER_AUTH error), and read the
#      saved messages back; a `custom` connection's "hello" completes without usage (none was
#      asked); a `custom` connection to the fake's gateway behind Cloudflare Access (`/access`)
#      sends its custom headers on every request, and the same one without them says why it does
#      not work; a `custom` connection to the fake's LiteLLM proxy (`/litellm`) with default tags
#      sends them as `x-litellm-tags` (the fake's `tags` keyword echoes them), a chat's own tags
#      replace them (`[]` sends none), and each answer keeps its details (requested and served
#      model, tags, timings, the streamed cost it asked for, LiteLLM's routing headers, cached
#      tokens);
#   3. add the fake MCP server as a tool server, Test it, ask for `tool echo {...}`, approve the
#      call, and check the result and "Tool said: ..."; then the same over stdio, with
#      `mockllm --stdio` as a stdio tool server that the API starts for the Test and the run;
#   4. an `openai` preset connection on its default API, Responses: the text flow, a refusal,
#      an approved tool round whose encrypted reasoning the fake checks on replay, and a decision
#      after the chat moved to another model (the reasoning must not follow it);
#   5. the same text flow over an Anthropic connection to the fake server;
#   6. a written memory goes with a turn, `search_chats` finds an earlier chat, and a proposed
#      memory waits;
#   7. the assistant asks Fitness to log a meal with approval and Notes to look up a Notion
#      page on Auto. SMOKE_HOME_ASSISTANT=1 also tests a virtual light in Docker;
#   8. a marketplace is added, one plugin of each type is reviewed and installed, a chat reads the
#      installed skill, and removing the MCP plugin removes its tool server;
#   9. a WASM plugin runs on a device (scripts/tests/plugin-device.mjs), and once that device is
#      gone the chat goes on without its tools.
#
# Both servers stop and the database is dropped when the script exits. The dev database (DB_NAME in
# apps/api/.env.local) is never used.
#
# Settings: DB_HOST, DB_PORT, DB_USER, DB_PASSWORD (the shell, then apps/api/.env.local, then
# localhost:5432 and postgres/postgres); SMOKE_API_PORT (3091) and SMOKE_FAKE_PORT (4091);
# SMOKE_BIN_DIR, a folder with prebuilt `server`, `migrate`, and `mockllm` binaries (CI),
# otherwise this checkout's debug builds. Needs curl, jq, Node.js (after `pnpm install`), and psql.
#
# Usage: bash scripts/tests/smoke.sh   (needs Postgres)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

ENV_FILE="apps/api/.env.local"
if [[ -z "${SMOKE_ENV_LOADED:-}" && -f "$ENV_FILE" ]]; then
  export SMOKE_ENV_LOADED=1
  exec bash scripts/with-env.sh "$ENV_FILE" bash "$0" "$@"
fi

RUN_DIR="$ROOT/target/smoke"
mkdir -p "$RUN_DIR"

export DB_HOST="${DB_HOST:-localhost}"
export DB_PORT="${DB_PORT:-5432}"
export DB_USER="${DB_USER:-postgres}"
export DB_PASSWORD="${DB_PASSWORD:-postgres}"
API_PORT="${SMOKE_API_PORT:-3091}"
FAKE_PORT="${SMOKE_FAKE_PORT:-4091}"
DEVICE_PORT="${SMOKE_DEVICE_PORT:-4093}"
API="http://127.0.0.1:$API_PORT"
FAKE="http://127.0.0.1:$FAKE_PORT"
FAKE_KEY="smoke-key-$(head -c 8 /dev/urandom | od -An -tx1 | tr -d ' \n')"
SECRET_KEY_VALUE="$(head -c 32 /dev/urandom | base64 | tr -d '\n')"
SETUP_TOKEN="smoke-setup-$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
PROVIDERS="$RUN_DIR/providers.toml"
DB="copilot_smoke_$(head -c 6 /dev/urandom | od -An -tx1 | tr -d ' \n')"

fail() {
  echo "scripts.smoke.failed $*" >&2
  exit 1
}

pass() {
  echo "scripts.smoke.passed $*"
}

for tool in curl jq node; do
  command -v "$tool" >/dev/null || fail "missing $tool (install it to run the smoke test)"
done

for url in "$API" "$FAKE"; do
  if curl -s -o /dev/null "$url"; then
    fail "something already answers on $url (stop it, or set SMOKE_API_PORT / SMOKE_FAKE_PORT)"
  fi
done

sql() {
  PGPASSWORD="$DB_PASSWORD" bash "$ROOT/scripts/tests/psql.sh" -h "$DB_HOST" -p "$DB_PORT" -U "$DB_USER" -d postgres \
    -v ON_ERROR_STOP=1 -qAtc "$1"
}

fake_pid=""
api_pid=""
device_pid=""
repository_pid=""
created=""
cleanup() {
  local code=$?
  for pid in "$device_pid" "$repository_pid" "$api_pid" "$fake_pid"; do
    if [[ -n "$pid" ]]; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  if [[ $code -ne 0 ]]; then
    for log in api mockllm device; do
      if [[ -s "$RUN_DIR/$log.log" ]]; then
        echo "--- last lines of $RUN_DIR/$log.log" >&2
        tail -n 25 "$RUN_DIR/$log.log" >&2
      fi
    done
  fi
  if [[ -n "$created" ]]; then
    sql "DROP DATABASE IF EXISTS $DB WITH (FORCE)" || echo "scripts.smoke.drop-failed $DB" >&2
  fi
  exit "$code"
}
trap cleanup EXIT

# Binaries: prebuilt (CI) or this checkout's debug builds.
if [[ -n "${SMOKE_BIN_DIR:-}" ]]; then
  BIN="$(cd "$SMOKE_BIN_DIR" && pwd)"
else
  # One build per package, as `scripts/test-bruno.sh`, `make migrate`, and `make mockllm` build them,
  # so their artifacts are reused and mockllm's rmcp server features stay out of the server.
  cargo build -q -p copilot-api --bin server
  cargo build -q -p copilot-database --bin migrate
  cargo build -q -p mockllm
  target="${CARGO_TARGET_DIR:-target}"
  [[ "$target" == /* ]] || target="$ROOT/$target"
  BIN="$target/debug"
fi
(cd packages/plugin-kit && cargo build -q --workspace --release --target wasm32-unknown-unknown --locked)
for binary in server migrate mockllm; do
  [[ -x "$BIN/$binary" ]] || fail "no executable $BIN/$binary"
done

sql "CREATE DATABASE $DB" || fail "could not create the database $DB on $DB_HOST:$DB_PORT"
created=yes
DB_NAME="$DB" ENVIRONMENT=local FEATURE_RAG=true "$BIN/migrate" >"$RUN_DIR/migrate.log" 2>&1 ||
  fail "migrate (see $RUN_DIR/migrate.log)"
pass "database $DB migrated"

MOCKLLM_PORT="$FAKE_PORT" MOCKLLM_KEY="$FAKE_KEY" MOCKLLM_CHUNK_MS=5 \
  "$BIN/mockllm" >"$RUN_DIR/mockllm.log" 2>&1 &
fake_pid=$!

# connection <id> <preset> <base URL> [more TOML lines]: one connection of the providers file.
connection() {
  printf '[[connection]]\nid = "%s"\npreset = "%s"\nbase_url = "%s"\napi_key = { env = "SMOKE_FAKE_KEY" }\n%s\n\n' \
    "$1" "$2" "$3" "${4:-}"
}
access_headers='headers = { "CF-Access-Client-Id" = "fake-access-id", "CF-Access-Client-Secret" = "fake-access-secret" }'
{
  echo 'default_model = "openai/fake-chat"'
  connection openai openai "$FAKE/v1" 'api = "chat_completions"
models = [
  { id = "fake-chat", price = { input = 2, output = 8 } },
  { id = "fake-audio" },
  { id = "fake-reasoner" },
]'
  connection compatible custom "$FAKE/chat-only/v1" 'api = "chat_completions"'
  connection access custom "$FAKE/access/v1" "api = \"responses\"
$access_headers"
  connection access-refused custom "$FAKE/access/v1" 'api = "responses"'
  connection litellm custom "$FAKE/litellm/v1" 'api = "chat_completions"
tags = ["team:smoke", "restricted"]'
  connection responses openai "$FAKE/v1"
  connection anthropic custom "$FAKE" 'kind = "anthropic"'
  printf '[embedding]\nmodel = "openai/fake-embedding"\ndimensions = 768\nprice = 1\n'
  printf '[scans]\nmodel = "openai/fake-chat"\nmax_pages = 0\npage_price = 0.5\n'
} >"$PROVIDERS"

wait_for() {
  local url="$1" pid="$2"
  for _ in $(seq 1 100); do
    curl -sf "$url" >/dev/null && return 0
    kill -0 "$pid" 2>/dev/null || return 1
    sleep 0.2
  done
  return 1
}
# The API reads the models right after it starts, so the fake server comes first.
wait_for "$FAKE/health" "$fake_pid" || fail "mockllm did not start on $FAKE"

env -u WEB_DIR -u CORS_ALLOWED_ORIGINS \
  ENVIRONMENT=local HOST=127.0.0.1 PORT="$API_PORT" LOG_LEVEL=info \
  DB_HOST="$DB_HOST" DB_PORT="$DB_PORT" DB_USER="$DB_USER" DB_PASSWORD="$DB_PASSWORD" DB_NAME="$DB" \
  SECRET_KEY="$SECRET_KEY_VALUE" PROVIDERS_FILE="$PROVIDERS" SMOKE_FAKE_KEY="$FAKE_KEY" \
  ALLOW_PRIVATE_NETWORK=all AUTH_REGISTRATION=off AUTH_SETUP_TOKEN="$SETUP_TOKEN" \
  AUTH_PUBLIC_URL="$API" AUTH_OPAQUE_SETUP="$("$BIN/server" opaque-setup)" \
  AUTH_ENCRYPTION_KEY="$(head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=\n')" \
  MCP_STDIO_ENABLED=true MCP_STDIO_DIR="$RUN_DIR/mcp-stdio" FEATURE_RAG=true \
  "$BIN/server" >"$RUN_DIR/api.log" 2>&1 &
api_pid=$!
wait_for "$API/health/ready" "$api_pid" || fail "the API did not get ready on $API"
pass "mockllm on $FAKE and the API on $API"

# --- HTTP helpers ---------------------------------------------------------------------------

token=""
status=""
body=""

# request <method> <path> [json]: the API's answer in $status and $body.
request() {
  local args=(-sS -o "$RUN_DIR/body" -w '%{http_code}' -X "$1" "$API/api$2")
  [[ -n "$token" ]] && args+=(-H "authorization: Bearer $token")
  [[ $# -ge 3 ]] && args+=(-H 'content-type: application/json' --data "$3")
  status="$(curl "${args[@]}")"
  body="$(cat "$RUN_DIR/body")"
}

# expect <status> <what>: the last request answered <status>.
expect() {
  [[ "$status" == "$1" ]] || fail "$2: expected HTTP $1, got $status: $body"
}

# field <jq filter>: one value of the last body (a failure ends the script where it is used as a
# command or an assignment).
field() {
  jq -er "$1" <<<"$body" || {
    echo "scripts.smoke.failed no $1 in: $body" >&2
    return 1
  }
}

events=""

# stream <path> <json>: POSTs a turn and reads its server-sent events (the data of each) into
# $events as a JSON array.
stream() {
  local code
  code="$(curl -sS -N --max-time 60 -o "$RUN_DIR/stream" -w '%{http_code}' -X POST "$API/api$1" \
    -H "authorization: Bearer $token" -H 'content-type: application/json' --data "$2")"
  [[ "$code" == 200 ]] || fail "POST $1: expected a 200 stream, got $code: $(cat "$RUN_DIR/stream")"
  events="$(sed -n 's/^data: \{0,1\}//p' "$RUN_DIR/stream" | jq -cs .)" ||
    fail "POST $1: unreadable events: $(cat "$RUN_DIR/stream")"
}

# check <what> <jq filter>: the filter holds for $events.
check() {
  jq -e "$2" >/dev/null <<<"$events" || fail "$1: $events"
  pass "$1"
}

# text: the streamed text of the last stream.
text() {
  jq -r '[.[] | select(.type == "text.delta") | .text] | join("")' <<<"$events"
}

# --- 1. The first account -------------------------------------------------------------------

request GET /auth/setup
expect 200 "setup status"
[[ "$(field .data.needsSetup)" == true ]] || fail "a fresh database should need setup: $body"
token="$(node scripts/tests/e2e/session.mjs "$API" smoke smoke-password-123 Smoke "$SETUP_TOKEN")" ||
  fail "register with the setup token"
pass "registered the administrator with the setup token"

# The connections of the providers file, once each was read.
for _ in $(seq 1 50); do
  request GET /providers
  expect 200 "list the connections"
  jq -e '.items | length == 7 and all(.status != null)' >/dev/null <<<"$body" && break
  sleep 0.2
done
connections="$body"
jq -e '.items | length == 7 and all(.status != null) and all(.hasApiKey)' >/dev/null <<<"$connections" ||
  fail "the connections should be read soon after the start: $connections"
[[ "$connections" != *"$FAKE_KEY"* && "$connections" != *fake-access-secret* ]] ||
  fail "a key or a header value came back"
jq -e '[.items[] | select(.status.error != null) | [.key, .status.error]]
  == [["access-refused", "The provider rejected its API key."]]' >/dev/null <<<"$connections" ||
  fail "only the connection without its Access headers should fail: $connections"
jq -e '.items[] | select(.key == "access") | .headerNames == ["CF-Access-Client-Id", "CF-Access-Client-Secret"]' \
  >/dev/null <<<"$connections" || fail "the header names should come back: $connections"
request GET /models
expect 200 "list the models"
models="$body"
pass "the connections of the providers file are read, and the one Cloudflare Access refuses says why"

# connect <connection id> <api>: checks the connection's API (`messages` for Anthropic) and the
# capabilities of its models (openai lists three in the file, the others all five), and sets $model to fake-chat's id.
model=""
connect() {
  local key="$1" api="$2" provider count=5
  [[ "$key" == openai ]] && count=3
  provider="$(jq -er --arg key "$key" --arg api "$api" \
    '.items[] | select(.key == $key and (.api // "messages") == $api) | .id' <<<"$connections")" ||
    fail "$key should use $api: $connections"
  body="$(jq -c --arg provider "$provider" '{items: [.items[] | select(.providerId == $provider)]}' <<<"$models")"
  [[ "$(field '.items | length')" == "$count" ]] || fail "$key should offer $count models: $body"
  model="$(field '.items[] | select(.remoteId == "fake-chat") | .id')"
  field '.items[] | select(.remoteId == "fake-reasoner") | .capabilities | select(.reasoning)' >/dev/null
  if [[ "$api" == chat_completions ]]; then
    field '.items[] | select(.remoteId == "fake-audio") | .capabilities | select(.audioIn and .audioOut)' >/dev/null
  else
    # Neither the Responses API nor Anthropic takes audio, whatever the list reports.
    field '.items[] | select(.remoteId == "fake-audio") | .capabilities | select((.audioIn or .audioOut) | not)' >/dev/null
  fi
  pass "$key ($api): $count models with their capabilities"
}

# chat <kind>: a chat on $model (its id in $chat_id); "hello", then "failed 403", then the saved
# messages.
chat_id=""
chat() {
  local kind="$1" id
  request POST /chats "{\"modelId\":\"$model\"}"
  expect 201 "create a $kind chat"
  id="$(field .data.id)"
  chat_id="$id"

  stream "/chats/$id/messages" '{"text":"hello"}'
  [[ "$(text)" == "You said: hello" ]] || fail "$kind hello: streamed $(text)"
  check "$kind: hello streams You said: hello and ends complete with usage" '
    (map(.type) | first == "message.started" and last == "done")
    and ([.[] | select(.type == "text.delta")] | length >= 1)
    and any(.[]; .type == "message.finished" and .status == "complete"
      and .finishReason == "stop" and (.usage.outputTokens // 0) > 0)'

  stream "/chats/$id/messages" '{"text":"failed 403"}'
  check "$kind: failed 403 ends with PROVIDER_AUTH" '
    any(.[]; .type == "error" and .code == "PROVIDER_AUTH"
      and .message == "The provider rejected its API key.")
    and any(.[]; .type == "message.finished" and .status == "error")
    and (map(.type) | last == "done")'

  request GET "/chats/$id/messages"
  expect 200 "read the $kind messages"
  jq -e '[.items[] | [.role, .status]] == [["user","complete"],["assistant","complete"],["user","complete"],["assistant","error"]]' \
    >/dev/null <<<"$body" || fail "$kind saved messages: $body"
  pass "$kind: both turns are saved (an answer, then an error)"
}

# --- 2. OpenAI-compatible ---------------------------------------------------------------------

# The `openai` preset with the fake's base URL on Chat Completions, so Copilot asks for streamed
# usage (`stream_options.include_usage`) and the fake sends it, as OpenAI does.
connect openai chat_completions
openai_model="$model"
jq -e --arg id "$model" '[.items[] | select(.isDefault) | .id] == [$id]' >/dev/null <<<"$models" ||
  fail "default_model should name openai's fake-chat: $models"
chat openai
request GET "/chats/$chat_id/messages"
expect 200 "read the priced answer"
jq -e '.items[1] | .details.costEstimated
  and (.details.cost - (.usage.inputTokens * 2 + .usage.outputTokens * 8) / 1e6 | fabs) < 1e-9' \
  >/dev/null <<<"$body" || fail "the cost should follow the file's price: $body"
pass "openai: the answer's cost is estimated from the providers file's price"

# A `custom` connection asks for no usage, so the fake sends none: the reply still completes.
connect compatible chat_completions
request POST /chats "{\"modelId\":\"$model\"}"
expect 201 "create a custom chat"
stream "/chats/$(field .data.id)/messages" '{"text":"hello"}'
[[ "$(text)" == "You said: hello" ]] || fail "custom hello: streamed $(text)"
check "custom: hello completes without usage (none was asked for)" '
  any(.[]; .type == "message.finished" and .status == "complete" and .finishReason == "stop"
    and ((.usage.outputTokens // 0) == 0))
  and (map(.type) | last == "done")'

# A gateway behind Cloudflare Access answers 403 without its service token headers.
connect access responses
request POST /chats "{\"modelId\":\"$model\"}"
expect 201 "create a chat behind Cloudflare Access"
stream "/chats/$(field .data.id)/messages" '{"text":"hello"}'
[[ "$(text)" == "You said: hello" ]] || fail "access hello: streamed $(text)"
pass "custom headers: the gateway behind Cloudflare Access lists its models and answers"

# A LiteLLM proxy: the connection's default tags go out as `x-litellm-tags` on every answer, a
# chat's own tags replace them, and each answer keeps how it was served. The streamed answer's
# cost (the body's, not the header's 0.0001) comes only because Copilot asks an own server for it
# (`x-litellm-include-cost-in-streaming-usage: true`).
connect litellm chat_completions
request POST /chats "{\"modelId\":\"$model\"}"
expect 201 "create a LiteLLM chat"
[[ "$(jq -r '.data.tags == null' <<<"$body")" == true ]] ||
  fail "a new chat uses the connection's tags: $body"
litellm_chat="$(field .data.id)"
stream "/chats/$litellm_chat/messages" '{"text":"tags"}'
[[ "$(text)" == "Tags: team:smoke,restricted" ]] || fail "litellm tags: streamed $(text)"
check "litellm: the connection's tags reach the proxy and the answer keeps how it was served" '
  any(.[]; .type == "message.finished" and .status == "complete"
    and .details.requestedModel == "fake-chat"
    and .details.servedModel == "upstream/fake-chat"
    and (.details.apiBase | test("^http://127\\.0\\.0\\.1:[0-9]+$"))
    and .details.tags == ["team:smoke", "restricted"]
    and .details.cost > 0 and .details.cost != 0.0001 and (.details.costEstimated | not)
    and .details.firstTokenMs != null and .details.totalMs >= .details.firstTokenMs
    and .details.litellm.modelId == "mockllm-deployment-1"
    and .details.litellm.modelApiBase == "https://upstream.mockllm.invalid"
    and .details.litellm.modelGroup == "fake-chat"
    and .details.litellm.routedTo == "Mock Routed Model"
    and .details.litellm.attemptedFallbacks == 1
    and .details.litellm.attemptedRetries == 0
    and (.details.litellm.callId | startswith("litellm-"))
    and .usage.cacheReadTokens > 0)'
finished="$(jq -c '[.[] | select(.type == "message.finished")] | last | .details' <<<"$events")"
request GET "/chats/$litellm_chat/messages"
expect 200 "read the LiteLLM messages"
[[ "$(jq -c '.items[1].details' <<<"$body")" == "$finished" ]] ||
  fail "the saved details should be the streamed ones: $body"
[[ "$(jq -c '.items[0].details' <<<"$body")" == null ]] || fail "a user message has no details: $body"
request PATCH "/chats/$litellm_chat" '{"tags":["restricted"]}'
expect 200 "set the chat's own tags"
[[ "$(field '.data.tags | join(",")')" == restricted ]] || fail "the chat's tags: $body"
stream "/chats/$litellm_chat/messages" '{"text":"tags"}'
[[ "$(text)" == "Tags: restricted" ]] || fail "chat tags: streamed $(text)"
request PATCH "/chats/$litellm_chat" '{"tags":[]}'
expect 200 "send no tags"
stream "/chats/$litellm_chat/messages" '{"text":"tags"}'
[[ "$(text)" == "Tags: none" ]] || fail "no tags: streamed $(text)"
check "litellm: a chat's own tags replace the connection's, and [] sends none" '
  any(.[]; .type == "message.finished" and .details.tags == null)'

# --- 3. Tools ---------------------------------------------------------------------------------

request POST /tool-servers "{\"name\":\"Fake tools\",\"url\":\"$FAKE/mcp\",\"approval\":\"ask\"}"
expect 201 "add the tool server"
server="$(field .data.id)"
request POST "/tool-servers/$server/test"
expect 200 "test the tool server"
[[ "$(field '[.data.server.tools[].name] | sort | join(",")')" == "add,echo" ]] ||
  fail "the tool server should list add and echo: $body"
pass "tool server: Test lists echo and add"

request POST /chats "{\"modelId\":\"$openai_model\",\"toolOverrides\":[{\"serverId\":\"$server\",\"enabled\":true}]}"
expect 201 "create a chat with the tool server"
tool_chat="$(field .data.id)"
stream "/chats/$tool_chat/messages" '{"text":"tool echo {\"text\":\"smoke check\"}"}'
check "tool echo asks for approval" '
  any(.[]; .type == "tool.requested" and .toolName == "echo" and .needsApproval
    and .arguments == {"text": "smoke check"} and .serverId != null)
  and any(.[]; .type == "message.finished" and .status == "awaiting_approval")'
message="$(jq -er '.[] | select(.type == "tool.requested") | .messageId' <<<"$events")"
call="$(jq -er '.[] | select(.type == "tool.requested") | .callId' <<<"$events")"

stream "/chats/$tool_chat/messages/$message/decisions" "{\"decisions\":[{\"callId\":\"$call\",\"decision\":\"approve\"}]}"
check "the approved call runs and the model reads its result" '
  any(.[]; .type == "tool.finished" and .status == "ok"
    and .output == [{"type": "text", "text": "smoke check"}])
  and any(.[]; .type == "message.finished" and .status == "complete")'
[[ "$(text)" == "Tool said: smoke check" ]] || fail "after the tool: streamed $(text)"
pass "the answer after the tool is Tool said: smoke check"

# A stdio server: the API starts `mockllm --stdio` itself (the first account is the
# administrator, and the server runs with MCP_STDIO_ENABLED), with nothing of its own environment.
program="$(jq -n --arg command "$BIN/mockllm" '{
  name: "Fake stdio", transport: "stdio",
  stdio: {command: $command, args: ["--stdio"], env: {FAKE_STDIO: "1"}}
}')"
request POST /tool-servers "$program"
expect 201 "add the stdio tool server"
stdio_server="$(field .data.id)"
[[ "$(field '.data.stdio.envNames | join(",")')" == "FAKE_STDIO" ]] ||
  fail "the stdio server should show its variable names only: $body"
request POST "/tool-servers/$stdio_server/test"
expect 200 "test the stdio tool server"
[[ "$(field '[.data.server.tools[].name] | sort | join(",")')" == "add,echo" ]] ||
  fail "the stdio server should list add and echo: $body"
pass "stdio tool server: Test starts mockllm --stdio and lists echo and add"

request POST /chats "{\"modelId\":\"$openai_model\",\"toolOverrides\":[{\"serverId\":\"$stdio_server\",\"enabled\":true}]}"
expect 201 "create a chat with the stdio tool server"
stdio_chat="$(field .data.id)"
stream "/chats/$stdio_chat/messages" '{"text":"tool echo {\"text\":\"over stdio\"}"}'
check "stdio: tool echo asks for approval" '
  any(.[]; .type == "tool.requested" and .toolName == "echo" and .needsApproval)
  and any(.[]; .type == "message.finished" and .status == "awaiting_approval")'
message="$(jq -er '.[] | select(.type == "tool.requested") | .messageId' <<<"$events")"
call="$(jq -er '.[] | select(.type == "tool.requested") | .callId' <<<"$events")"
stream "/chats/$stdio_chat/messages/$message/decisions" "{\"decisions\":[{\"callId\":\"$call\",\"decision\":\"approve\"}]}"
check "stdio: the approved call runs in the program and the model reads its result" '
  any(.[]; .type == "tool.finished" and .status == "ok"
    and .output == [{"type": "text", "text": "over stdio"}])
  and any(.[]; .type == "message.finished" and .status == "complete")'
[[ "$(text)" == "Tool said: over stdio" ]] || fail "after the stdio tool: streamed $(text)"
for key in mcp.stdio.started mcp.stdio.stopped; do
  grep -q "$key" "$RUN_DIR/api.log" || fail "the API log should show $key"
done
pass "stdio: the answer after the tool is Tool said: over stdio, and the process ended with the run"

# --- 4. The Responses API ---------------------------------------------------------------------

# The `openai` preset without a chosen API uses Responses: typed events, usage in the terminal
# event, and stateless replay. The fake refuses a replayed reasoning item whose encrypted content
# it did not give, so the tool round below also checks that Copilot sends it back verbatim.
connect responses responses
responses_model="$model"
chat responses

request POST /chats "{\"modelId\":\"$responses_model\"}"
expect 201 "create a responses chat"
stream "/chats/$(field .data.id)/messages" '{"text":"refuse"}'
check "responses: refuse ends refused with the model's explanation" '
  any(.[]; .type == "message.finished" and .status == "refused" and .finishReason == "refusal"
    and .refusal.explanation == "I can'"'"'t help with that.")
  and (map(.type) | last == "done")'

request POST /chats "{\"modelId\":\"$responses_model\",\"toolOverrides\":[{\"serverId\":\"$server\",\"enabled\":true}]}"
expect 201 "create a responses chat with the tool server"
tool_chat="$(field .data.id)"
stream "/chats/$tool_chat/messages" '{"text":"think tool echo {\"text\":\"over responses\"}"}'
check "responses: think streams a reasoning summary, then the call asks for approval" '
  any(.[]; .type == "reasoning.delta")
  and any(.[]; .type == "tool.requested" and .toolName == "echo" and .needsApproval
    and .arguments == {"text": "over responses"})
  and any(.[]; .type == "message.finished" and .status == "awaiting_approval")'
message="$(jq -er '.[] | select(.type == "tool.requested") | .messageId' <<<"$events")"
call="$(jq -er '.[] | select(.type == "tool.requested") | .callId' <<<"$events")"
stream "/chats/$tool_chat/messages/$message/decisions" "{\"decisions\":[{\"callId\":\"$call\",\"decision\":\"approve\"}]}"
check "responses: the approved call runs and the replayed round reads its result" '
  any(.[]; .type == "tool.finished" and .status == "ok")
  and any(.[]; .type == "message.finished" and .status == "complete")'
[[ "$(text)" == "Tool said: over responses" ]] || fail "responses after the tool: streamed $(text)"
grep -q 'mockllm.responses.reasoning-replayed' "$RUN_DIR/mockllm.log" ||
  fail "the round after the approval should replay the encrypted reasoning"
pass "responses: the encrypted reasoning went back verbatim (Tool said: over responses)"

# A decision after the chat moved to another model on the same connection: the paused answer's
# items (encrypted reasoning from fake-chat) must not reach fake-audio, which the fake refuses as
# OpenAI does ("Reasoning input items can only be provided to a reasoning ... model"), so the
# answer goes back rebuilt from its parts.
audio_model="$(jq -er --arg id "$responses_model" \
  '(.items[] | select(.id == $id) | .providerId) as $provider
    | .items[] | select(.providerId == $provider and .remoteId == "fake-audio") | .id' <<<"$models")"
request POST /chats "{\"modelId\":\"$responses_model\",\"toolOverrides\":[{\"serverId\":\"$server\",\"enabled\":true}]}"
expect 201 "create a responses chat that switches models"
switch_chat="$(field .data.id)"
stream "/chats/$switch_chat/messages" '{"text":"think tool echo {\"text\":\"after a switch\"}"}'
check "responses: the call before the switch asks for approval" '
  any(.[]; .type == "message.finished" and .status == "awaiting_approval")'
message="$(jq -er '.[] | select(.type == "tool.requested") | .messageId' <<<"$events")"
call="$(jq -er '.[] | select(.type == "tool.requested") | .callId' <<<"$events")"
request PATCH "/chats/$switch_chat" "{\"modelId\":\"$audio_model\"}"
expect 200 "switch the paused chat to fake-audio"
stream "/chats/$switch_chat/messages/$message/decisions" "{\"decisions\":[{\"callId\":\"$call\",\"decision\":\"approve\"}]}"
check "responses: the decision after a model switch completes on the new model" '
  any(.[]; .type == "tool.finished" and .status == "ok")
  and any(.[]; .type == "message.finished" and .status == "complete")'
[[ "$(text)" == "Tool said: after a switch" ]] || fail "responses after a model switch: streamed $(text)"
pass "responses: a model switch sends the paused answer rebuilt, without the other model's reasoning"

# --- 5. Anthropic -----------------------------------------------------------------------------

connect anthropic messages
anthropic_model="$model"
chat anthropic

# --- 6. Images and files ----------------------------------------------------------------------

# draw <connection id> <model>: draws, then asks for a change, and checks the saved picture.
draw() {
  local key="$1" remote="$2" drawing file
  drawing="$(jq -er --arg key "$key" --arg remote "$remote" --argjson connections "$connections" \
    '($connections.items[] | select(.key == $key) | .id) as $provider
      | .items[] | select(.providerId == $provider and .remoteId == $remote) | .id' <<<"$models")" ||
    fail "$key should offer $remote"
  request POST /chats "{\"modelId\":\"$drawing\"}"
  expect 201 "create a chat that draws"
  chat_id="$(field .data.id)"
  for prompt in "draw a hill" "draw it at night"; do
    stream "/chats/$chat_id/messages" "{\"text\":\"$prompt\"}"
    check "$key: $remote answers \"$prompt\"" '
      any(.[]; .type == "part.started" and .kind == "image")
      and any(.[]; .type == "message.finished" and .status == "complete")'
  done
  request GET "/chats/$chat_id/messages"
  expect 200 "read the drawn messages"
  file="$(field '[.items[] | select(.role == "assistant") | .parts[]
    | select(.type == "file" and .mediaType == "image/png")] | select(length == 2) | .[1].fileId')"
  curl -sSf -H "authorization: Bearer $token" "$API/api/files/$file/content" |
    cmp -s - scripts/tests/mockllm/assets/drawing.png || fail "$key: the saved picture differs"
  pass "$key: the pictures of $remote are saved as files of the chat"
}
draw compatible fake-artist
draw responses fake-artist
draw responses fake-image
grep -c 'mockllm.images.drawn' "$RUN_DIR/mockllm.log" | grep -qx 2 ||
  fail "the image-only model should use the Images API"

# Files is on by default and asks nothing.
request POST /chats "{\"modelId\":\"$responses_model\"}"
expect 201 "create a chat that writes a file"
stream "/chats/$(field .data.id)/messages" \
  '{"text":"tool create_file {\"name\":\"notes.md\",\"content\":\"# Notes\"}"}'
check "files: the model hands over a file it wrote" '
  any(.[]; .type == "tool.finished" and .status == "ok"
    and any(.output[]; .type == "file" and .name == "notes.md"))'

# --- 7. Memories and search -------------------------------------------------------------------

request GET /capabilities
expect 200 "read the capabilities"
field '.data.features | select(.memory and .retrieval and .rag and .specialists and .plugins)' >/dev/null
field '.data | select(.embeddingService == "openai" and .scanService == "openai")' >/dev/null
request PATCH /settings '{"proposeMemories":true,"search":true}'
expect 200 "turn on proposed memories and search"
request POST /memories '{"content":"Prefers tea."}'
expect 201 "write a memory"
memory="$(field .data.id)"
request POST /chats "{\"modelId\":\"$responses_model\"}"
expect 201 "create a chat that looks things up"
lookup_chat="$(field .data.id)"

# No approval card: these tools only read the user's own chats, or write a proposal.
stream "/chats/$lookup_chat/messages" '{"text":"tool search_chats {\"query\":\"over responses\"}"}'
check "search: the model finds an earlier chat, and the answer names its memory" "
  any(.[]; .type == \"tool.finished\" and .status == \"ok\")
  and any(.[]; .type == \"message.finished\" and .status == \"complete\"
    and .details.memories == [\"$memory\"])"
[[ "$(text)" == *"Tool said: "*"over responses"* ]] || fail "search_chats found: $(text)"

stream "/chats/$lookup_chat/messages" '{"text":"tool propose_memory {\"content\":\"Lives in Lisbon.\"}"}'
request GET "/memories?accepted=false"
expect 200 "list the proposed memories"
field '.items | select(length == 1) | .[0] | select(.content == "Lives in Lisbon." and .source == "model")' >/dev/null
pass "memory: a proposed one waits for the user"

# --- 8. Documents -----------------------------------------------------------------------------

# A PDF of two pages, one whose page has no text, one cut in half, and a Word file. The server reads each in a process of its
# own.
node - "$RUN_DIR" <<'JS'
const { writeFileSync } = require("node:fs");
const { crc32 } = require("node:zlib");
const page = (line) => `BT /F1 12 Tf 72 720 Td (${line}) Tj ET`;
const stream = (text) => `<< /Length ${text.length} >>\nstream\n${text}\nendstream`;
const pdf = (lastPage) => {
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
    stream(page("Contents")),
    "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>",
    stream(lastPage),
  ];
  let text = "%PDF-1.7\n";
  const offsets = objects.map((object, index) => {
    const offset = text.length;
    text += `${index + 1} 0 obj\n${object}\nendobj\n`;
    return `${String(offset).padStart(10, "0")} 00000 n \n`;
  });
  const xref = text.length;
  text += `xref\n0 8\n0000000000 65535 f \n${offsets.join("")}`;
  return `${text}trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
};
const manual = pdf(page("The valve closes at 80 degrees."));
writeFileSync(`${process.argv[2]}/manual.pdf`, manual);
writeFileSync(`${process.argv[2]}/broken.pdf`, manual.slice(0, manual.length / 2));
writeFileSync(`${process.argv[2]}/scan.pdf`, pdf("72 72 200 200 re f"));

// A zip archive with its parts stored as they are.
const office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const paragraph = (level, text) =>
  `<w:p><w:pPr><w:outlineLvl w:val="${level}"/></w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
const parts = {
  "[Content_Types].xml": "<Types/>",
  "_rels/.rels": `<Relationships><Relationship Type="${office}" Target="word/document.xml"/></Relationships>`,
  "word/document.xml": `<w:document><w:body>${paragraph(0, "Care")}${paragraph(9, "Oil the hinge.")}</w:body></w:document>`,
};
const files = [];
const directory = [];
let position = 0;
for (const [name, text] of Object.entries(parts)) {
  const common = Buffer.alloc(26);
  common.writeUInt16LE(20, 0);
  common.writeUInt16LE(33, 8);
  common.writeUInt32LE(crc32(text), 10);
  common.writeUInt32LE(text.length, 14);
  common.writeUInt32LE(text.length, 18);
  common.writeUInt16LE(name.length, 22);
  const place = Buffer.alloc(14);
  place.writeUInt32LE(position, 10);
  const file = Buffer.concat([Buffer.from("PK\x03\x04"), common, Buffer.from(name + text)]);
  directory.push(Buffer.from("PK\x01\x02\x14\0"), common, place, Buffer.from(name));
  files.push(file);
  position += file.length;
}
const index = Buffer.concat(directory);
const end = Buffer.alloc(18);
end.writeUInt16LE(3, 4);
end.writeUInt16LE(3, 6);
end.writeUInt32LE(index.length, 8);
end.writeUInt32LE(position, 12);
const docx = Buffer.concat([...files, index, Buffer.from("PK\x05\x06"), end]);
writeFileSync(`${process.argv[2]}/care.docx`, docx);
JS
request POST /personas "{\"name\":\"Machine\",\"defaultModelId\":\"$responses_model\"}"
expect 201 "create a persona for documents"
machine="$(field .data.id)"
for name in manual.pdf broken.pdf care.docx scan.pdf; do
  status="$(curl -sS -o "$RUN_DIR/body" -w '%{http_code}' -H "authorization: Bearer $token" \
    --form "file=@$RUN_DIR/$name" "$API/api/personas/$machine/files")"
  body="$(cat "$RUN_DIR/body")"
  expect 201 "upload $name"
  field '.data | select(.document == null)' >/dev/null
  request PATCH "/files/$(field .data.id)" '{"included":false}'
  expect 200 "leave $name out of the prompt"
done
# Turning the switch on reads the files that are already there.
request PATCH /settings '{"documents":true}'
expect 200 "turn on documents"
for _ in $(seq 1 100); do
  request GET "/personas/$machine/files"
  jq -e 'all(.items[]; .document.state == "ready" or .document.state == "failed")' <<<"$body" >/dev/null && break
  sleep 0.1
done
field '.items | select(map({(.name): .document}) | add == {
  "manual.pdf": {"state": "ready", "blankPages": 0, "scans": null},
  "broken.pdf": {"state": "failed", "reason": "damaged"},
  "care.docx": {"state": "ready", "blankPages": 0, "scans": null},
  "scan.pdf": {"state": "ready", "blankPages": 1, "scans": {"pages": 1, "waiting": true, "cost": 0.5}}})' >/dev/null
broken="$(field '.items[] | select(.name == "broken.pdf") | .id')"
request POST "/files/$broken/reading"
expect 200 "read the damaged file again"
field '.data | select(.document.state != "failed")' >/dev/null
for _ in $(seq 1 100); do
  request GET "/files/$broken/reading"
  expect 200 "read how far the damaged file is"
  jq -e '.data.document.state == "failed"' <<<"$body" >/dev/null && break
  sleep 0.1
done
field '.data | select(.document.reason == "damaged")' >/dev/null
# Then the embedding model gets the pieces of those that have text.
for _ in $(seq 1 100); do
  request GET /embedding
  expect 200 "read the embedding model"
  jq -e '.data.files == 0' <<<"$body" >/dev/null && break
  sleep 0.1
done
field '.data | select(.confirmed and .files == 0 and .error == null and .model == "openai/fake-embedding")' >/dev/null
# The fake cites the first passage and a made-up one. Only the first is a source, over each API.
for model in "$openai_model" "$responses_model" "$anthropic_model"; do
  request POST /chats "{\"modelId\":\"$model\",\"personaId\":\"$machine\"}"
  expect 201 "create a chat about the documents"
  manual_chat="$(field .data.id)"
  stream "/chats/$manual_chat/messages" '{"text":"tool search_files {\"query\":\"valve\"}"}'
  [[ "$(text)" == *'"page":2'*"80 degrees"*"[[00000000:1]]"* && "$(text)" == *"The file is damaged."* ]] ||
    fail "search_files found: $(text)"
  request GET "/chats/$manual_chat/messages"
  source="$(field '.items[-1].details.sources | select(length == 1) | .[0] |
    select(.name == "manual.pdf" and .page == 2) | @base64')" || fail "sources of $model"
done
source="$(base64 -d <<<"$source")"
passage="/files/$(jq -r .fileId <<<"$source")/passages/$(jq -r .part <<<"$source")"
request GET "$passage"
expect 200 "open the passage of a source"
field '.data | select(.page == 2 and (.text | contains("80 degrees")))' >/dev/null
stream "/chats/$manual_chat/messages" \
  "$(jq -c '{text: "tool read_pages \({ref: .reference, page: 1})"}' <<<"$source")"
[[ "$(text)" == *'"page":1'*"Contents"* ]] || fail "read_pages read: $(text)"
request POST /chats "{\"modelId\":\"$responses_model\",\"personaId\":\"$machine\"}"
expect 201 "create a chat about the Word file"
stream "/chats/$(field .data.id)/messages" '{"text":"tool search_files {\"query\":\"hinge\"}"}'
[[ "$(text)" == *'"heading":"Care"'* ]] || fail "search_files found: $(text)"
request DELETE "/files/$(jq -r .fileId <<<"$source")"
expect 204 "delete the manual"
request GET "$passage"
expect 404 "the passage of a deleted file"
# No picture of a scanned page leaves before the user asks, because the limit is 0 pages.
request GET "/personas/$machine/files"
scan="$(field '.items[] | select(.name == "scan.pdf" and .document.scans.waiting) | .id')"
request POST "/files/$scan/scan"
expect 200 "read the scanned page"
for _ in $(seq 1 100); do
  request GET "/files/$scan/reading"
  expect 200 "read how far the scan is"
  jq -e '.data.document.scans == null' <<<"$body" >/dev/null && break
  sleep 0.1
done
field '.data.document | select(.state == "ready" and .scans == null and .blankPages == 0)' >/dev/null
request POST /chats "{\"modelId\":\"$responses_model\",\"personaId\":\"$machine\"}"
expect 201 "create a chat about the scan"
scan_chat="$(field .data.id)"
stream "/chats/$scan_chat/messages" '{"text":"tool search_files {\"query\":\"attachment\"}"}'
[[ "$(text)" == *"with 1 attachment"* ]] || fail "search_files found: $(text)"
request GET "/chats/$scan_chat/messages"
field '.items[-1].details.sources | .[0] | select(.name == "scan.pdf" and .page == 2 and .scanned)' >/dev/null
pass "scans: a page without text is read by the named model when its user asks, found, and cited as a scan"
pass "documents: the page of a PDF and the heading of a Word file are found and cited, and a damaged file is named"

# --- 9. Specialists ---------------------------------------------------------------------------

request PATCH /settings '{"specialists":true}'
expect 200 "turn on specialists"

# The fake model repeats the specialist report as JSON. Check its fields in any order.
check_report() {
  local reply
  reply="$(text)"
  jq -e --arg id "$agent_chat" --arg status "$1" --arg expected "${2:-}" '
    .chat_id == $id and .status == $status and ((.answer // "") | contains($expected))
  ' <<<"${reply#Tool said: }" >/dev/null || fail "expected $1 from the agent: $reply"
}

# Add a single server to a new agent. Keep the server on Ask and grant only the named tool.
# The assistant's reply stays in $events and the agent's messages in $body.
ask_agent() {
  local name="$1" source="$2" url="$3" tool="$4" mode="$5" input="$6" bearer="${7:-}"
  local id modes agent task
  request POST /tool-servers "$(jq -cn --arg name "$source" --arg url "$url" --arg bearer "$bearer" \
    '{name:$name, url:$url, approval:"ask", bearer:$bearer}')"
  [[ "$status" == 201 ]] || fail "add $source: expected HTTP 201, got $status"
  id="$(field .data.id)"
  request POST "/tool-servers/$id/test"
  expect 200 "list tools from $source"
  modes="$(jq -ce --arg tool "$tool" --arg mode "$mode" '
    .data.server.tools | select(any(.[]; .name == $tool))
    | {toolModes: (map({key:.name, value:(if .name == $tool then $mode else "off" end)}) | from_entries)}
  ' <<<"$body")" || fail "$source must list $tool: $body"
  request PATCH "/tool-servers/$id" "$modes"
  expect 200 "allow only $tool on $source"
  request POST /personas "$(jq -cn --arg name "$name" --arg source "$source" --arg server "$id" --arg model "$openai_model" \
    '{name:$name, kind:"agent", purpose:("Use " + $source), defaultModelId:$model, toolServerIds:[$server]}')"
  expect 201 "create $name"
  agent="$(field .data.id)"
  request POST /chats "{\"modelId\":\"$openai_model\"}"
  expect 201 "create a chat that asks $name"
  asking_chat="$(field .data.id)"
  task="$(jq -cn --arg name "$name" --arg task "tool $tool $input" '{specialist:$name, task:$task}')"
  stream "/chats/$asking_chat/messages" "$(jq -cn --arg text "tool ask_specialist $task" '{text:$text}')"

  request GET "/chats?personaId=$agent"
  expect 200 "list the agent's chats"
  agent_chat="$(field '.items | select(length == 1) | .[0].id')"
  request GET "/chats/$agent_chat"
  expect 200 "read the agent's chat"
  [[ "$(field .data.callerChatId)" == "$asking_chat" ]] || fail "$name must name its caller: $body"
  request GET "/chats/$agent_chat/messages"
  expect 200 "read the agent's messages"
  jq -e --arg server "$id" --arg tool "$tool" --argjson input "$input" '
    [.items[].parts[] | select(.type == "toolCall")] | length == 1
      and .[0].serverId == $server and .[0].toolName == $tool and .[0].arguments == $input
  ' <<<"$body" >/dev/null || fail "expected $name to call $source's $tool with $input: $body"

  if [[ "$mode" == ask ]]; then
    check_report waiting_for_approval
    field '.items[-1] | select(.status == "awaiting_approval")' >/dev/null
    field '[.items[].parts[]] | any(.type == "toolCall" and .approval == "pending")
      and all(.type != "toolResult")' >/dev/null
    pass "$name asks before running $tool"
  else
    field '[.items[].parts[]] | any(.type == "toolCall" and .approval == "auto")
      and any(.type == "toolResult" and .status == "ok")' >/dev/null
  fi
}

approve_action() {
  local message call
  message="$(field '.items[-1].id')"
  call="$(field '.items[-1].parts[] | select(.type == "toolCall") | .callId')"
  stream "/chats/$agent_chat/messages/$message/decisions" "{\"decisions\":[{\"callId\":\"$call\",\"decision\":\"approve\"}]}"
  check "the agent's approved action runs and completes" '
    any(.[]; .type == "tool.finished" and .status == "ok")
    and any(.[]; .type == "message.finished" and .status == "complete")'
}

read_answer() {
  local arguments
  [[ "$(text)" == "Tool said: "*"$1"* ]] || fail "the approved agent streamed $(text)"
  arguments="$(jq -cn --arg id "$agent_chat" '{chat_id: $id}')"
  stream "/chats/$asking_chat/messages" "$(jq -cn --arg text "tool specialist_answer $arguments" '{text:$text}')"
  check_report answered "$1"
}

ask_agent Fitness Tracker "$FAKE/tracker/mcp" log_meal ask '{"meal":"oatmeal"}'
approve_action
read_answer "Logged oatmeal for breakfast."
pass "Fitness reports the approved meal to the assistant"

ask_agent Notes Notion "$FAKE/notion/mcp" lookup_page auto '{"title":"Trip plan"}'
check_report answered "Notion page Trip plan says the train leaves at 09:30."
pass "Notes returns the Notion page to the assistant in one turn on Auto"

if [[ "${SMOKE_HOME_ASSISTANT:-0}" == 1 ]]; then
  (source scripts/tests/home-assistant.sh)
fi

# --- 10. Plugins -------------------------------------------------------------------------------

request POST /plugin-sources "{\"kind\":\"marketplace\",\"link\":{\"url\":\"$FAKE/plugins/marketplace.json\"}}"
expect 201 "add a marketplace"
field '.data.catalogs | select((.[0].plugins | length) == 4 and (.[1].errors | length) == 1)' >/dev/null
choice="$(field '.data | {sourceId: .id, repository: .catalogs[0].repository}')"
for key in tea brief trip echo; do
  plugin="$(jq -c --arg key "$key" '. + {key: $key}' <<<"$choice")"
  request POST /plugins/review "$plugin"
  expect 200 "review the plugin $key"
  request POST /plugins "$(jq -c --arg digest "$(field .data.digest)" '. + {digest: $digest}' <<<"$plugin")"
  expect 201 "install the plugin $key"
done
plugin="$(field .data.id)"
plugin_server="$(field .data.toolServerId)"
request POST /chats "{\"modelId\":\"$openai_model\"}"
expect 201 "create a chat that uses a plugin"
plugin_chat="$(field .data.id)"
stream "/chats/$plugin_chat/messages" '{"text":"tool use_plugin {\"name\":\"tea\"}"}'
[[ "$(text)" == *"Boil the water first."* ]] || fail "the model read the skill: $(text)"
request GET "/tool-servers/$plugin_server"
expect 200 "read the plugin's tool server"
request DELETE "/plugins/$plugin"
expect 204 "remove the MCP plugin"
request GET "/tool-servers/$plugin_server"
expect 404 "its tool server went with it"
pass "plugins: installed as reviewed, and the model reads a skill"

# --- 11. A WASM plugin on a device -------------------------------------------------------------

PORT="$DEVICE_PORT" \
  MODULE=packages/plugin-kit/target/wasm32-unknown-unknown/release/copilot_plugin_example.wasm \
  node scripts/tests/plugin-repository.mjs 2>"$RUN_DIR/repository.log" &
repository_pid=$!
wait_for "http://127.0.0.1:$DEVICE_PORT/copilot-plugins.json" "$repository_pid" || fail "the plugin's repository did not start"
API="$API" TOKEN="$token" REPOSITORY="http://127.0.0.1:$DEVICE_PORT" \
  node scripts/tests/plugin-device.mjs >"$RUN_DIR/device.id" 2>"$RUN_DIR/device.log" &
device_pid=$!
for _ in $(seq 1 100); do
  [[ -s "$RUN_DIR/device.id" ]] && break
  kill -0 "$device_pid" 2>/dev/null || fail "the device did not link"
  sleep 0.1
done
plugin_server="$(cat "$RUN_DIR/device.id")"
[[ -n "$plugin_server" ]] || fail "the device did not link in time"
request POST "/tool-servers/$plugin_server/test"
expect 200 "test the WASM plugin's tool server"
field '.data.server | .tools | select(length == 4)' >/dev/null

request POST /chats "{\"modelId\":\"$openai_model\",\"toolOverrides\":[{\"serverId\":\"$plugin_server\",\"enabled\":true}]}"
expect 201 "create a chat with the WASM plugin"
plugin_chat="$(field .data.id)"
stream "/chats/$plugin_chat/messages" '{"text":"tool save_note {\"text\":\"water\"}"}'
check "the plugin's tool asks for approval" '
  any(.[]; .type == "tool.requested" and .toolName == "save_note" and .needsApproval)
'
message="$(jq -er '.[] | select(.type == "tool.requested") | .messageId' <<<"$events")"
call="$(jq -er '.[] | select(.type == "tool.requested") | .callId' <<<"$events")"
stream "/chats/$plugin_chat/messages/$message/decisions" "{\"decisions\":[{\"callId\":\"$call\",\"decision\":\"approve\"}]}"
[[ "$(text)" == "Tool said: Saved." ]] || fail "after the plugin's tool: streamed $(text)"

kill "$device_pid"
wait "$device_pid" 2>/dev/null || true
device_pid=""
stream "/chats/$plugin_chat/messages" '{"text":"still here"}'
check "the chat goes on without the device" 'any(.[]; .type == "message.finished")'
pass "plugins: a WASM plugin answers on a device, and the chat goes on once it is gone"

pass "all steps"
