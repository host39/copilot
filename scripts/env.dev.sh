#!/usr/bin/env bash
# Creates the local env files from their samples when they are missing, then gives the API
# generated secrets (SECRET_KEY, AUTH_ENCRYPTION_KEY, AUTH_OPAQUE_SETUP) where they are blank or absent. Existing values are never changed.
#
#   apps/api/.env.sample  -> apps/api/.env.local
#   apps/web/.env.example -> apps/web/.env.local
#   apps/api/providers.sample.toml -> apps/api/providers.toml
#
# `make setup` and CI run it.
#
# Usage: bash scripts/env.dev.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

API_ENV="apps/api/.env.local"
WEB_ENV="apps/web/.env.local"
PROVIDERS="apps/api/providers.toml"

[[ -f "$API_ENV" ]] || cp apps/api/.env.sample "$API_ENV"
[[ -f "$WEB_ENV" ]] || cp apps/web/.env.example "$WEB_ENV"
[[ -f "$PROVIDERS" ]] || cp apps/api/providers.sample.toml "$PROVIDERS"

# Fills in a variable that is blank or absent.
fill() {
  local name="$1" value="$2"
  if grep -q "^$name=" "$API_ENV"; then
    sed -i.bak "s|^$name=.*|$name=$value|" "$API_ENV" && rm -f "$API_ENV.bak"
  else
    printf '\n%s=%s\n' "$name" "$value" >>"$API_ENV"
  fi
  echo "scripts.env-dev.generated $name $API_ENV" >&2
}

missing() {
  ! grep -q "^$1=..*" "$API_ENV"
}

# 32 random bytes in standard base64, like `openssl rand -base64 32`.
random() {
  head -c 32 /dev/urandom | base64 | tr -d '\n'
}

if missing SECRET_KEY; then fill SECRET_KEY "$(random)"; fi
if missing AUTH_ENCRYPTION_KEY; then
  fill AUTH_ENCRYPTION_KEY "$(random | tr '+/' '-_' | tr -d '=')"
fi
if missing AUTH_OPAQUE_SETUP; then
  fill AUTH_OPAQUE_SETUP "$(cargo run -q -p copilot-api --bin server -- opaque-setup)"
fi
