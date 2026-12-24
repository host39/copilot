#!/usr/bin/env bash
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/ci-scope.sh"
fixture=$(mktemp -d)
trap 'rm -rf -- "$fixture"' EXIT
cd "$fixture"
git init -q
git config user.name 'Scope test'
git config user.email 'scope@example.test'
git config commit.gpgsign false

commit() {
  git add -A
  git commit -qm fixture
}
expect() {
  local actual
  actual=$(bash "$script" "$1" "$2" | cut -d= -f2 | paste -sd ' ')
  if [[ "$actual" != "$3" ]]; then
    printf 'Expected rust, web and markdown flags %s, got %s\n' "$3" "$actual" >&2
    exit 1
  fi
}
change() {
  mkdir -p "$(dirname "$1")"
  echo change >>"$1"
  commit
  expect push "$(git rev-parse HEAD^)" "$2"
}

mkdir -p apps/api apps/web/src
touch README.md
commit
base=$(git rev-parse HEAD)
full='true true true'
expect workflow_dispatch "$base" "$full"
expect push invalid "$full"
expect pull_request "$base" "$full"
touch apps/api/server.rs
commit
expect pull_request "$base" 'true false false'
git mv apps/api/server.rs apps/web/src/page.tsx
commit
expect push HEAD "$full"
expect push "$(git rev-parse HEAD^)" 'true true false'
git rm -q apps/web/src/page.tsx
commit
expect push "$(git rev-parse HEAD^)" 'true true false'
change packages/contracts/schema.rs 'true true false'
change packages/plugin-kit/src/lib.rs 'true true false'
change packages/core/src/lib.rs 'true false false'
change packages/device/src/lib.rs 'true false false'
change packages/mcp/src/lib.rs 'true false false'
change packages/records/src/lib.rs 'true false false'
change packages/providers/src/lib.rs 'true false false'
change packages/documents/src/lib.rs 'true false false'
change packages/security/src/lib.rs 'true false false'
change scripts/tests/mockllm/main.rs 'true false false'
change apps/dca/tauri.conf.json 'false true false'
change apps/apk/tauri.conf.json 'false true false'
change packages/native/src/lib.rs 'false true false'
change 'new notes.md' 'false false true'
change Cargo.lock "$full"
change unknown "$full"
