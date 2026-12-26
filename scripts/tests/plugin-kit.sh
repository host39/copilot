#!/usr/bin/env bash
# The plugin kit and its example: formatting, Clippy, and the built module in Node.js.
set -euo pipefail
cd "$(dirname "$0")/../../packages/plugin-kit"

rustup target add wasm32-unknown-unknown
cargo fmt --all --check
cargo clippy --workspace --lib --examples --target wasm32-unknown-unknown --locked -- -D warnings
cargo build --workspace --lib --examples --release --target wasm32-unknown-unknown --locked
SIGN_IN_MODULE=target/wasm32-unknown-unknown/release/examples/sign_in.wasm \
PLUGIN_MODULE=target/wasm32-unknown-unknown/release/copilot_plugin_example.wasm \
  node --test tests/*.test.mjs
