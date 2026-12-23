# Copilot Plugin Kit

Write a Copilot plugin that runs on the user's device: an MCP server in Rust, compiled to WebAssembly. What a plugin can do, and why, is in [ADR-014](../../docs/adr/014-plugins-on-your-device.md).

## Write One

[`example`](example/src/lib.rs) is a whole plugin. It implements `Plugin` with its tools as JSON and an `async` function that runs them, and exports it with `plugin!`. The crate is a `cdylib`.

| Function | What it does |
| --- | --- |
| `fetch` | Calls one of the manifest's `hosts`, or the address the user entered |
| `address` | The address the user entered, for a self-hosted app. The manifest's `address` is the label of the field |
| `read`, `write` | The plugin's own storage on the device |
| `read_secret`, `write_secret` | The system's secure storage, also for what the user entered under the manifest's `secrets`. A browser forgets secrets when Copilot is closed, so expect `None` and say what to do |
| `now`, `random` | The time and random bytes |

`read` and `write` are not encrypted: keep keys and tokens as secrets. Mark a secret as `optional` when the plugin does without it, or uses it once and deletes it: a password that opens a session is better forgotten. A plugin that runs 10 seconds without a pause, or takes more than 256 MB, is stopped. In a browser, your server has to allow Copilot's origin with CORS.

A call may wait for any of these while other calls go on. The kit's exports need `unsafe`, so the crate cannot forbid it.

## Publish One

Build the module with `cargo build --release --target wasm32-unknown-unknown`, commit it, and name it in `copilot-plugins.json` at the repository's root ([schema](../../docs/schemas/copilot-plugins.schema.json)). `sha256` is what `sha256sum` prints, `size` is in bytes, and `tools` is the same JSON the plugin has. Every new build needs its own `sha256` and `size`.

## Test

`bash scripts/tests/plugin-kit.sh` checks the kit and runs the example in Node.js, with [`tests/host.mjs`](tests/host.mjs) in Copilot's place. `scripts/tests/smoke.sh` installs the example on a server and calls it in a chat, and `scripts/tests/e2e.sh` does so in a browser.
