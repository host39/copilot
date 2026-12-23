#!/usr/bin/env bash
# Only skip checks for positively identified paths. Include both sides of renames.
set -eu

classify() (
  case "$1" in
    push|pull_request) ;;
    *) return 1 ;;
  esac
  [[ "$2" =~ ^[0-9a-f]{40}$ ]] || return 1
  git merge-base --is-ancestor "$2" HEAD 2>/dev/null || return 1

  paths=$(mktemp) || return 1
  trap 'rm -f -- "$paths"' EXIT
  git diff --no-renames --name-only -z "$2" HEAD -- > "$paths" || return 1
  [[ -s "$paths" ]] || return 1
  rust=false web=false markdown=false
  while IFS= read -r -d '' path; do
    case "$path" in
      *.md) markdown=true ;;
      # The smoke and browser tests in the Rust job serve the web bundle.
      apps/web/*|packages/contracts/*) rust=true web=true ;;
      # The Rust job builds the kit, and Biome in the web job reads its scripts.
      packages/plugin-kit/*) rust=true web=true ;;
      # The Tauri apps build in the Apps workflow; here only their configuration tests run.
      apps/apk/*|apps/dap/*|packages/native/*) web=true ;;
      apps/api/*|packages/core/*|packages/database/*|packages/device/*|packages/logger/*|packages/mcp/*|\
      packages/middleware/*|packages/providers/*|packages/records/*|packages/routes/*|packages/documents/*|packages/security/*|scripts/tests/mockllm/*|\
      rustfmt.toml) rust=true ;;
      *) return 1 ;;
    esac
  done < "$paths"
  printf 'rust=%s\nweb=%s\nmarkdown=%s\n' "$rust" "$web" "$markdown"
)

classify "${1-}" "${2-}" || printf 'rust=true\nweb=true\nmarkdown=true\n'
