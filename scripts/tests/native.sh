#!/usr/bin/env bash
# Lints the Tauri crates (the shell and both apps: rustfmt and Clippy with -D warnings) and runs
# the Rust tests of the shell and the Linux app. They build outside the Cargo workspace and need
# WebKitGTK, so on a machine without it this prints why and skips, except in CI (`CI` set), where
# a missing WebKitGTK fails. The crates share one target directory, so Tauri compiles once.
#
# Usage: bash scripts/tests/native.sh   (`make native-check`; the app-linux CI job runs it)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

if ! pkg-config --exists webkit2gtk-4.1 2>/dev/null; then
  if [[ -n "${CI:-}" ]]; then
    echo "scripts.native.webkitgtk-missing install libwebkit2gtk-4.1-dev" >&2
    exit 1
  fi
  echo "scripts.native.skipped WebKitGTK 4.1 is not installed (packages/native/README.md lists the packages)" >&2
  exit 0
fi

export CARGO_TARGET_DIR="$ROOT/target/tauri"
CRATES=(packages/native/Cargo.toml apps/dca/Cargo.toml apps/apk/Cargo.toml)
TESTED=(packages/native/Cargo.toml apps/dca/Cargo.toml)

for crate in "${CRATES[@]}"; do
  cargo fmt --manifest-path "$crate" --check
  cargo clippy --manifest-path "$crate" --all-targets -- -D warnings
done

for crate in "${TESTED[@]}"; do
  cargo test --manifest-path "$crate"
done
