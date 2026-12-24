#!/usr/bin/env bash
# Builds the web app without the optional features and checks that none of their screens are in it
# (docs/ENV.md, Optional Features). Run from the repository root:
#
#   bash scripts/tests/light-web.sh
#
# Each marker is a text only that feature's screens have; one that the full build lost too (the
# screen's words changed) fails as well, so this check cannot pass by looking for nothing.
# `apps/web/dist` must hold the full build, and is left as it is.
set -euo pipefail

full="apps/web/dist"
[[ -d "$full" ]] || {
  echo "::error::build the web app first (pnpm --filter @copilot/web build)" >&2
  exit 1
}
light="$(mktemp -d)"
trap 'rm -rf "$light"' EXIT

FEATURE_MEMORY=false FEATURE_RETRIEVAL=false FEATURE_RAG=false \
  FEATURE_SPECIALISTS=false FEATURE_PLUGINS=false \
  pnpm --filter @copilot/web exec rsbuild build --dist-path "$light" >"$light.log" 2>&1 || {
  cat "$light.log" >&2
  exit 1
}
rm -f "$light.log"

failed=0
while IFS='|' read -r feature marker; do
  if ! grep -rqF --include='*.js' -- "$marker" "$full"; then
    echo "::error::$feature: the full build does not have \"$marker\" (update scripts/tests/light-web.sh)"
    failed=1
  elif grep -rqF --include='*.js' -- "$marker" "$light"; then
    echo "::error::$feature: a build without it still has \"$marker\""
    failed=1
  else
    echo "$feature: left out"
  fi
done <<'MARKERS'
memory|Let the Model Propose Memories
memory|No memories apply to this chat.
retrieval|Search is off for you, so no chat reads another one.
rag|Try to Read 
rag|source-number
rag|Start Using This Model
specialists|Who May Ask It
specialists|Does one narrow job and asks nobody.
plugins|Whoever wrote it is telling your models what to do.
plugins|Check for an Upgrade
MARKERS

size() { find "$1" -name '*.js' -exec cat {} + | gzip -9c | wc -c; }
echo "all scripts, gzip: $(size "$full") bytes with every feature, $(size "$light") without"
exit "$failed"
