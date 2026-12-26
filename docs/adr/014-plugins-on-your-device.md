# ADR-014: Plugins on the User's Device

## Status

Accepted, 2026-12-22 (issue #79), and built. No plugin has run on a real Android phone yet.

## Context

An app such as Taskies can encrypt an account end to end. Its MCP server then needs the account's key, so today it runs on a computer or a host the user trusts. The user wants to install a plugin in Copilot that opens the records on their own device, on Android and Linux first, and in the browser.

The owner accepted that what a tool returns reaches the AI provider and stays in the chat history on the Copilot server. The app's keys never leave the device.

## Decision

### Where It Runs

- **The turn stays on the server.** A plugin is an MCP server compiled to WebAssembly that answers over the device link ([ADR-011](./011-tools-on-your-computer.md)). Tool lists, approvals, limits, and errors are the ones every tool server has.
- **One implementation.** The plugin runs in a Web Worker of the web view, the same on Linux, Android, and in the browser, and later on Windows and macOS.
- **The newest linked device answers**, of those where the user allowed the plugin. Of several tabs of a browser, one has the link. With none open, the chat goes on and says that the tool server is not connected.
- **In the background.** Android may stop a page that is not on the screen. The call then fails like any call to a device that went away, and the chat goes on. Nothing keeps the phone awake.

### What the User Installs

- **The manifest names one exact file.** An entry of the type `wasm` in `copilot-plugins.json` has the file's path, SHA-256, and size, the hosts it may call, and its tools ([schema](../schemas/copilot-plugins.schema.json)). Copilot shows all of it in the review and refuses a file that does not match.
- **The server keeps a copy** and hands it to the user's devices. A repository that disappears takes nothing with it. An encrypted account keeps the copy on the device.
- **Each device checks for itself.** The user allows the plugin on every device that runs it, on the page of its tool server. In the apps, a dialog of the app's own Rust code asks too, as for programs. The device remembers the digest and the hosts the user allowed and runs no other file, so an upgrade is allowed again on each device.
- **The reviewed tools are the tools.** When the module lists other ones, all of them ask until the user reviewed them.

### What a Plugin Can Do

A module imports four functions from `copilot`, and nothing else exists for it: no page, no session, no other plugin, no files.

| Import | What it does |
| --- | --- |
| `send(pointer, length)` | Sends one MCP message to the server |
| `request(pointer, length) -> number` | Starts a request, whose answer arrives later under that number |
| `now() -> milliseconds` | The time |
| `random(pointer, length)` | Random bytes |

| Export | What Copilot calls it for |
| --- | --- |
| `memory` | Reading and writing the messages |
| `copilot_allocate(length) -> pointer` | Room for the next message, which the module owns afterwards |
| `copilot_receive(pointer, length)` | One MCP message from the server |
| `copilot_answer(number, pointer, length)` | The answer to a request: `{"value": ...}` or `{"error": "..."}` |

Requests are JSON objects with one of these types:

| Type | Fields | Value |
| --- | --- | --- |
| `fetch` | `method`, `url`, `headers` (pairs), `body` (Base64 or `null`) | `status`, `body` (Base64) |
| `address` | | The address the user entered, or `null` |
| `read`, `readSecret` | `key` | The text, or `null` |
| `write`, `writeSecret` | `key`, `value` (`null` deletes) | `null` |

- **Hosts.** `fetch` reaches the public HTTPS origins the manifest names, and the address the user entered, without following redirects. A manifest names at most 16 origins, without wildcards.
- **A self-hosted app** has no address its publisher could name. The manifest asks for it with a label (`address`), and the user enters it on the device. The Copilot server never gets it: a server that could change it could send a plugin that holds a key to a host of its own.
- **What the plugin needs to know**, such as a token, the manifest lists as `secrets`, each with a name and a label (at most 8). The user enters them on the device. An `optional` one is never reported as missing, so a plugin can take a password, sign in once, and delete it. As a tool's argument, they would pass the server and the model.
- **Secrets** go to the system's secure storage in the apps. A browser keeps them in memory and shares them between its tabs with Copilot until the last one closes.
- **Storage** (`read`, `write`) is the page's IndexedDB on every platform, at most 5 MB for each plugin, and not encrypted.
- **The end.** Signing out, forgetting the plugin, or connecting the app to another server deletes what the device kept. A device where an uninstalled plugin was allowed forgets it the next time Copilot opens there.
- **Limits.** A module has at most 4 MB, and a user 20 of them. On the device, a module that runs 10 seconds without a pause or holds more than 256 MB afterwards is stopped. It has at most 32 requests under way, each with 30 seconds and an answer of at most 8 MB, and 16 sessions run at once.
- **Revision.** A module speaks MCP `2026-07-28` and needs no older handshake. The kit in `packages/plugin-kit` does all of this for a plugin in Rust.

### Private Browser Sign-In

An optional `copilot_sign_in()` export opts a reviewed module into a separate action in Settings ([#149](https://github.com/host39/copilot/issues/149)). The page checks the digest and inspects the export without running the plugin. A user gesture starts a new worker for that action only. It has no device link, no MCP input or output and no access to other approved hosts. The settings action discards private error details. No server callback or deep link is needed.

The plugin uses the external service's device authorization client over its existing `fetch` interface. It keeps the device code in memory and polls the configured origin. Copilot knows only how to show a public verification link and a user code. The user opens the link in the browser, enters the code there, signs in and approves the request. The app shells already open external links in the system browser.

| Private request | Fields | Value |
| --- | --- | --- |
| `elapsedMs` | None | Monotonic milliseconds since the action started, or `null` once inactive |
| `showCode` | `uri` on the saved HTTPS origin without credentials, query or fragment, `code` (4 to 32 ASCII letters, digits or hyphens), `seconds` until expiry | Whether the page accepted it |
| `wait` | `seconds` before polling | Whether to continue |
| `commitSecret` | `key` read before `showCode`, `value` | Whether the host saved this session |
| `signInEnd` | None | Ends the worker |

Durations are whole seconds. The action lasts at most 15 minutes. The grant and each secret the action read are checked again before its one write. A canceled or expired operation cannot commit a late answer. The host allows 35 seconds for cleanup after cancellation or a successful save. A closed page or a suspended device can prevent cleanup, so the service must expire approvals. Only one sign-in per tool server runs at a time.

The browser action requires Web Locks and BroadcastChannel. Settings changes, ordinary writes and commits share a lock. Each write gives the plugin a fresh random revision in local storage. The revision contains no secret material. Tabs exchange the corresponding secrets in memory only. A tab missing the latest revision requests the current values and refuses sign-in until it catches up. The first page after all tabs close drops the old revisions. The apps check and write under the same lock as ordinary settings and plugin writes.

The [kit](../../packages/plugin-kit/README.md#sign-in-with-a-browser) leaves account checks, cancellation and revocation to the service client. The publisher remains trusted with the plugin's secrets. After a commit, normal workers of that plugin can use the saved secret just as they use one typed in settings.

### The Web Page

- **In the apps**, the page reaches the network only through Rust. A plugin's requests go the same way, after a check of the origin, so they need no CORS.
- **In the browser**, the worker's file comes with a policy of its own that allows WebAssembly and requests to any host, and the page's policy stays as it is. The policy cannot name the plugin's hosts: the server does not know the address the user entered. The worker checks the origin of each request instead. That is code a plugin cannot reach, since it is WebAssembly with the four imports above. The app's server has to allow Copilot's origin with CORS.
- **Only over HTTPS** (or on `localhost`): a page over plain HTTP has no digests to check a file with, and says so.

## Threat Model

| Who | What they can do | What stops them, or remains |
| --- | --- | --- |
| The plugin's publisher | Ship a harmful module | It reaches only the reviewed hosts and its own storage. **Remains:** it can send what it opens to those hosts and to the chat |
| Whoever takes over the repository | Swap the file | The digest. Nothing changes without a review of the new file |
| A person in the network | Change the file on its way | HTTPS and the digest |
| The Copilot server | Send another file | The device's own digest. **Remains:** the first file the user allows comes from the server. The dialog shows its digest, to compare with the publisher's |
| The Copilot server | Call the plugin's tools without asking the user | **Remains**, as in ADR-011: approvals are the server's. It can read what the tools return and never gets the key. The user trusts it with these results already |
| The Copilot server, in the browser | Deliver a page that leaks the key | **Remains**, since the server delivers the page. The apps bundle theirs. The browser has to say so before a plugin takes a secret |
| Text that a tool returns (prompt injection) | Make the model send private data out with another tool of the chat | Tools ask first. **Remains** for tools the user set to Auto |
| Someone with the lost device | Read the secrets | The system's secure storage and the device's lock. The app's own sign-out ends the access |

## Security Review

The server's part was reviewed on 2026-12-22 and the devices' part on 2026-12-23, both with the `copilot-security-review` skill (issue #83).

| Checked | Result |
| --- | --- |
| Files from repositories | Read through the hardened client with a size limit, no redirects, and the network rights of the source |
| Digest | Covers the entry and the module. Checked on install, on upgrade, and each time the copy is read. A changed copy is never served |
| Isolation | Only the owner reads the module and the tool server, and neither can be shared or created through the tool server routes |
| Encrypted accounts | The routes refuse such an account on the server like every other plaintext route. The entry is sealed, and the file is read again on a new device |
| Hidden text | A tool with characters that do not show is refused |
| Secrets | The server has no field for a plugin's address, secrets, or storage |
| Storage | Copies do not count toward the user's storage limit. Accepted: at most 80 MB for each user |
| What a module reaches | Only its four imports, tested with a real module. Requests it makes up are refused by type |
| Its requests | The origin is compared as a whole, in the worker and in Rust. A user name in the URL, another port, `blob:` (which carries the origin of a page), and redirects are refused. No cookie or session goes along. In the apps, a host of the manifest has to resolve to a public address, and only the address the user entered may be private |
| The file | Its digest is checked before every start, also in the apps, where the page is part of the app |
| Hosts that change | A manifest that names other hosts for the same file is an upgrade too. **Fixed in the review:** the digest alone decided at first |
| The dialog of the apps | Shows every host, the address, and the digest. Text that could hide or add a line is refused or removed |
| Secrets | In the system's store under the plugin's tool server, never in a file, and not readable for another Copilot server's plugin of the same id. The browser warns before one is entered |
| Another user of the browser | A plugin that the signed-in user does not have is forgotten before the link opens. **Fixed in the review:** connecting an app to another server kept the plugins of the one before |
| A module that floods | Accepted: it can fill its own device's memory with messages, or grow past 256 MB within one call, until the browser stops the worker. The server limits what one user sends |

The first published plugin, [Taskies](https://github.com/host39/taskies/blob/main/docs/copilot.md), was reviewed on 2026-12-23 with the skill `taskies-security-review`. Its password, session and key stay in the device's secret store, and a session ended in Taskies stops the plugin at its next call. **Fixed in the review:** on a first sign-in, a server that hid the key vault could have made the plugin write in plain text although the user had entered a passphrase. Accepted: without a passphrase, a first sign-in trusts the server's answer that the account has no encryption.

## Consequences

- A publisher needs no server for an encrypted app's tools, and has to publish the new digest, size, and tools with each version.
- A schedule that needs a plugin works only while a device with it is open.
- The user allows a plugin once per device, and again after each upgrade.
- What a tool returns is on the Copilot server in plain text, unless the account is encrypted.

## Alternatives Considered

| Alternative | Why rejected |
| --- | --- |
| The app's MCP server on a host | Needs a computer or a host that holds the key |
| JavaScript plugins | A worker with JavaScript has the network and more by default. A module has what it imports |
| A WebAssembly runtime in Rust inside the apps | A second implementation next to the browser's, and a larger app |
| Running the module on the Copilot server | The server would get the key |
| WASI | Files, environment, and sockets that a plugin should not have, and a browser would need a layer for it |
| Storing the self-hosted app's address on the server | The server could send the plugin's secrets elsewhere |
| Not storing the file on the server | Every device would depend on the repository and its CORS headers |
| Signatures of publishers | Needs keys and trust in them. The digest already names what the user reviewed |
