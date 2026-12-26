#!/usr/bin/env bash
# Sourced by smoke.sh in a subshell so the EXIT trap only owns this container.
set -euo pipefail

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  echo "Run SMOKE_HOME_ASSISTANT=1 bash scripts/tests/smoke.sh" >&2
  exit 1
fi

container="$(docker run --rm --detach --publish 127.0.0.1::8123 --tmpfs /config \
  --env "CONFIG=$(cat scripts/tests/home-assistant.yaml)" --entrypoint /bin/sh \
  ghcr.io/home-assistant/home-assistant:2026.5.4@sha256:ceb1202133a5a036e8b03e20a10eb113186cc2f871968323c6fc6c3fc4205716 -c '
    printf "%s\n" "$CONFIG" > /config/configuration.yaml
    exec python3 -m homeassistant --config /config --skip-pip')"
trap 'docker rm --force "$container" >/dev/null' EXIT
address="$(docker port "$container" 8123/tcp)"
[[ "$address" == 127.0.0.1:* ]] || fail "Home Assistant must be local"
ha="http://$address"

home() {
  curl -fsS --noproxy '*' --max-time 10 "$ha$1" "${@:2}"
}

for _ in $(seq 1 90); do
  home /api/onboarding >/dev/null 2>&1 && break
  sleep 1
done
home /api/onboarding >/dev/null || fail "Home Assistant did not start"

# Use the container's own onboarding flow. No real account or saved credentials.
set +x
password="$(head -c 18 /dev/urandom | od -An -tx1 | tr -d ' \n')"
account="$(jq -cn --arg password "$password" --arg client "$ha/" \
  '{name:"Smoke", username:"smoke", password:$password, language:"en", client_id:$client}')"
code="$(home /api/onboarding/users --json "$account" | jq -er .auth_code)"
access="$(home /auth/token --data grant_type=authorization_code --data-urlencode "code=$code" \
  --data-urlencode "client_id=$ha/" | jq -er .access_token)"
auth="Authorization: Bearer $access"
flow=/api/config/config_entries/flow
id="$(home "$flow" -H "$auth" --json '{"handler":"mcp_server"}' | jq -er .flow_id)"
home "$flow/$id" -H "$auth" --json '{"llm_hass_api":["assist"]}' |
  jq -e '.type == "create_entry"' >/dev/null || fail "could not configure the Home Assistant MCP server"

lamp() {
  home /api/states/light.reading_lamp -H "$auth" | jq -er .state
}

ask_agent Home 'Home Assistant' "$ha/api/mcp" HassTurnOn ask '{"name":"Reading Lamp","domain":["light"]}' "$access"
[[ "$(lamp)" == off ]] || fail "Reading Lamp must stay off until approval"
approve_action
for _ in $(seq 1 20); do
  [[ "$(lamp)" == on ]] && break
  sleep 0.25
done
[[ "$(lamp)" == on ]] || fail "Reading Lamp is still off after approval"
read_answer "Reading Lamp"
pass "Home Assistant: Reading Lamp stays off until approval and turns on after approval"
