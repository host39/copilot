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

## Sign In With a Browser

For a self-hosted service that supports device authorization, add `copilot_plugin::sign_in!(authorize);` beside `plugin!`. Define `async fn authorize()` with no arguments and no return value. Once the user allows that build and saves an HTTPS address, **Sign In With Browser** appears in the plugin's tool server settings. It starts a separate instance with no MCP connection. A normal tool call cannot start this action.

Use the service's supported client library for the grant. Keep its device code in the instance only. For monotonic timing, take a reading with `elapsed_ms().await` immediately before requesting the grant. Subtract that reading from each later reading and divide by 1,000 for elapsed whole seconds. Stop if the host returns `None`. The existing `now()` reports wall time.

1. Read `address()` and `read_secret("session")` before starting. Request the grant from that server with `fetch`. Check the destination and call `show_code(verification_uri, user_code, expires_in).await` once. Only the public page on the configured origin and the short user code belong here. Never put a code or token in the URL. The page opens from a link the user selects.
2. Call `wait(interval).await` before each poll, observing the server's interval and backoff. Both durations are whole seconds, 1 through 900. If either function returns `false`, cancel the outstanding request at its original server and return. On denial or expiry return without saving.
3. Check that the returned session works at the expected server for the intended account, including any vault checks. Call `commit_secret("session", &value).await` once. Use the key you read before showing the code. If the host answers `false`, revoke the new session and keep the old one. On success the plugin can retire its previous session. The next tool call should read the saved session afresh.

Settings never displays the handler's result or errors. Only the approved HTTPS origin is reachable during sign-in. Ordinary storage and secret writes are disabled for this action. A browser needs Web Locks and BroadcastChannel. If another tab changes a secret, wait for the change to reach this tab and retry. Cancellation gives the handler a short chance to clean up, so the service must also expire abandoned requests. See [ADR-014](../../docs/adr/014-plugins-on-your-device.md#private-browser-sign-in) for the limits.

## Publish One

Build the module with `cargo build --release --target wasm32-unknown-unknown`, commit it, and name it in `copilot-plugins.json` at the repository's root ([schema](../../docs/schemas/copilot-plugins.schema.json)). `sha256` is what `sha256sum` prints, `size` is in bytes, and `tools` is the same JSON the plugin has. Every new build needs its own `sha256` and `size`.

## Test

`bash scripts/tests/plugin-kit.sh` checks the kit and runs the example in Node.js, with [`tests/host.mjs`](tests/host.mjs) in Copilot's place. `scripts/tests/smoke.sh` installs the example on a server and calls it in a chat, and `scripts/tests/e2e.sh` does so in a browser.
