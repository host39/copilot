# Copilot Plugin Kit

Write a Copilot plugin that runs on the user's device: an MCP server in Rust, compiled to WebAssembly. What a plugin can do, and why, is in [ADR-014](../../docs/adr/014-plugins-on-your-device.md).

> The apps do not run these plugins yet ([#82](https://github.com/host39/copilot/issues/82)). The server installs them, and the kit is tested against it.

## Write One

[`example`](example/src/lib.rs) is a whole plugin. It implements `Plugin` with its tools as JSON and an `async` function that runs them, and exports it with `plugin!`. The crate is a `cdylib`.

| Function | What it does |
| --- | --- |
| `fetch` | Calls one of the manifest's `hosts`, or the address the user entered |
| `address` | The address the user entered, for a self-hosted app |
| `read`, `write` | The plugin's own storage on the device |
| `read_secret`, `write_secret` | The system's secure storage. A browser forgets secrets when the page closes |
| `now`, `random` | The time and random bytes |

A call may wait for any of these while other calls go on. The kit's exports need `unsafe`, so the crate cannot forbid it.

## Publish One

Build the module with `cargo build --release --target wasm32-unknown-unknown`, commit it, and name it in `copilot-plugins.json` at the repository's root ([schema](../../docs/schemas/copilot-plugins.schema.json)). `sha256` is what `sha256sum` prints, `size` is in bytes, and `tools` is the same JSON the plugin has. Every new build needs its own `sha256` and `size`.

## Test

`bash scripts/tests/plugin-kit.sh` checks the kit and runs the example in Node.js, with [`tests/host.mjs`](tests/host.mjs) in Copilot's place. `scripts/tests/smoke.sh` installs the example on a server and calls it in a chat.
