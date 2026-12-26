# Run Copilot on Your Desktop

How to try Copilot on your own computer, from this checkout. These steps assume a Linux desktop (Ubuntu 24.04 or similar); macOS works the same way for the server and the web app.

For interface work, follow the [Copilot UI Guide](./UI.md).

## 1. Install the Prerequisites

| Tool | Version | Notes |
| --- | --- | --- |
| Git | any | With access to `host39/copilot` |
| Rust | stable | Install [rustup](https://rustup.rs); `rust-toolchain.toml` picks the toolchain on the first build |
| Node.js | 26 (`.nvmrc`) | For example `nvm install 26` |
| pnpm | 12 | `npm install -g pnpm@12` (pnpm then switches to the exact version in `package.json`) |
| Docker | with Compose | Runs the local Postgres |
| Make | any | |
| `jq` | any | The API tests use it (`sudo apt-get install jq` or `brew install jq`) |
| Google Chrome | optional | The phone-size browser test (`scripts/tests/integration.sh`) runs only where it is installed |

## 2. Get the Code

```bash
git clone https://github.com/host39/copilot.git
```

```bash
cd copilot
```

## 3. Set Up Once

If you have a database from before RSAuth server sealing, preserve it and its keys. Use a [fresh database](./SELF-HOSTING.md#upgrades) for this build.

This installs the dependencies, writes `apps/api/.env.local` (with fresh server keys), starts Postgres in Docker, applies the migrations, and loads the local seed:

```bash
make setup
```

## 4. Start the App

```bash
make dev
```

This starts Postgres, the API on <http://localhost:3000>, and the web dev server on <http://localhost:4000>. Leave it running.

## 5. Create the First Account

While no account exists, the API prints a setup token in its log (look for `rsauth.setup.token-issued` in the `make dev` output; it changes at every start). Open <http://localhost:4000>, create the administrator account with that token.

## 6. Try It without an API Key

In a second terminal, start the fake model and tool server on port 4010:

```bash
make mockllm
```

Then add it to `apps/api/providers.toml` (which `make setup` created) and restart `make dev`:

```toml
[[connection]]
id = "fake"
preset = "custom"
base_url = "http://127.0.0.1:4010/v1"
api_key = "fake-key"
```

Optionally add a tool server in Settings at `http://127.0.0.1:4010/mcp` (tools `echo` and `add`).

Send `hello` for a streamed echo, `think` for reasoning, `tool echo {"text": "hi"}` for a tool call to approve, or `failed 429` for a provider error. Every keyword is in [scripts/tests/mockllm/README.md](../scripts/tests/mockllm/README.md).

To use a real model instead, add its connection to the same file ([AI Connections](./PROVIDERS.md)).

## 7. Try the Linux App (Optional)

The desktop app wraps the same web app with Tauri and needs WebKitGTK:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev patchelf file xdg-utils
```

Keep the API running (`make dev`, or `make dev-api` for the API alone), then open the app on the web dev server:

```bash
make dev-desktop
```

When it asks for the server, enter `http://localhost:4000`, the `AUTH_PUBLIC_URL` of the development server. To build an installable package instead, run `pnpm --filter @copilot/dca tauri:build`; the `.deb` lands in `target/tauri/release/bundle/deb/`. More in [apps/dca/README.md](../apps/dca/README.md); the Android app is in [apps/apk/README.md](../apps/apk/README.md).

## Package Map

| Path | Role |
| --- | --- |
| `apps/api` | The `server` binary, its Dockerfile, settings sample and Bruno tests; everything it serves is `packages/routes` |
| `apps/web` | Rsbuild + React Router SPA |
| `scripts/tests/e2e` | Playwright browser tests at phone size (`tests/`), run by `scripts/tests/e2e.sh`; no Copilot code imports it |
| `apps/dca` | The Linux app (`.deb`): the `copilot-dca` crate around `packages/native`, its `tauri.conf.json`, capability, the programs it runs as tool servers, desktop entry, and configuration tests; see `apps/dca/README.md` |
| `apps/apk` | The Android app (APK): the `copilot-apk` library around `packages/native`, its `tauri.conf.json`, capability, the committed Android project (`gen/android`), and configuration tests; see `apps/apk/README.md` |
| `packages/native` | `copilot-native`: the Tauri 2 shell both apps share (plugins, the page's requests to `packages/device`, the secret store, `save_file`, the navigation guard, the microphone answer) and their icons; see `packages/native/README.md` |
| `packages/core` | Domain entities, services, repository traits (ports), `DomainError` |
| `packages/routes` | axum HTTP adapter of the server and of an encrypted account's app: the services on any storage (`helpers/services.rs`), the run registry (`helpers/runs.rs`), the scheduler loop (`helpers/scheduler.rs`), turn launches shared by the routes and the scheduler (`helpers/turns.rs`), per-user stream limits (`helpers/streams.rs`), core to wire mapping (`wire/convert.rs`, `wire/serializer.rs`), OpenAPI routes under `/api` (server-sent events through `routes/sse.rs`). Its feature `accounts` has what only the server needs: the composition root (`helpers/bootstrap.rs`), the rsauth adapter (`helpers/auth.rs`, the only module that names `rsauth`), Postgres, sharing, encrypted accounts, the web bundle (`WEB_DIR`) |
| `packages/database` | Postgres pool, env parsing, sqlx migrations, seed, repository implementations, `migrate` and `seed` binaries |
| `packages/records` | The rows of the tables and the versioned JSON in them, to and from core entities; shared by Postgres and the database of an encrypted account's device |
| `packages/device` | `copilot-device`: an encrypted account on its own device. Its SQLCipher database (`store/`) implements the repositories of `packages/core` for one account and marks what sync still has to send. `encryption/` holds the key, unlocks the account and exchanges its sealed records with the server, `local.rs` runs Copilot's routes over the database, and `routes.rs` answers `/app`, which only the window of an app asks. Everything else goes to the server. Its tests (`tests/account`) run two devices against the real server |
| `packages/contracts` | Shared DTOs: Rust structs (source of truth, OpenAPI schemas) + generated TS types + Zod schemas; re-exports `@rsauth/contracts` for the web app; Rstest tests in `test/` |
| `packages/middleware` | CORS, error handler, request id, request logger, `JsonBody` extractor (authentication comes from rsauth's guard) |
| `packages/logger` | tracing subscriber setup |
| `packages/providers` | `copilot-providers`: OpenAI-compatible (Chat Completions and Responses) and Anthropic wire protocols over reqwest (implements `LlmGateway`) |
| `packages/mcp` | `copilot-mcp`: MCP client over Streamable HTTP, stdio child processes, and the links of devices (programs on the user's computer, plugins) with rmcp (implements `ToolHost`) and the OAuth requests of a tool server sign-in (implements `ToolAuth`) |
| `packages/plugin-kit` | `copilot-plugin`: the kit for plugins that run on the user's device as WebAssembly, and an example; outside the Cargo workspace, checked by `scripts/tests/plugin-kit.sh`; see `packages/plugin-kit/README.md` |
| `packages/documents` | `copilot-documents`: the text of PDF and Word files, read in a child process of the server (`server read-document`) or of an app (implements `DocumentReader`) |
| `packages/security` | `copilot-security`: the hardened outbound reqwest client builder |
| `scripts/tests/mockllm` | Dev only: a scriptable fake model server (OpenAI Chat Completions and Responses, and Anthropic) with an MCP server at `/mcp` (and over stdio with `--stdio`); no Copilot crate depends on it and it depends on none (`pnpm boundaries`), so it never reaches the image |

The four adapter crates use only core ports and the outbound client the composition root injects. The Tauri apps (`apps/dca`, `apps/apk`) and their shell (`packages/native`) are excluded from the Cargo workspace, so `make check` never needs WebKitGTK; check them with `scripts/tests/native.sh` where WebKitGTK is installed. An app's build script reads plugin permissions only from its own dependencies, so each app also depends on the plugins its capability grants.

Identity comes from rsauth (`atb00ker/rsauth`, a Cargo git dependency): users, sessions, passwords, roles, user administration, and the `auth` schema. `copilot-core` never depends on it.

## Scripts

`scripts/` holds the helpers the Makefile, CI, and the Dockerfile call. A name says what a script acts on and when it runs (`*.dev.*` for local development); everything that tests the app lives in `scripts/tests/`.

| Path | Job |
| --- | --- |
| `scripts/dev-api.sh` | Runs the API with `apps/api/.env.local` (`make dev`, `make dev-api`), restarting on change when `watchexec` is installed |
| `scripts/env.dev.sh` | Creates the local env files from their samples and generates the server keys (`make setup`, CI) |
| `scripts/with-env.sh` | Runs a command with an env file loaded, shell variables winning; the Rust binaries read only the process environment |
| `scripts/lint-rust-imports.sh` | The `rust-imports` rule's `super::` check (`make check` and CI); no Clippy lint covers it |
| `scripts/boundaries.mjs` | Checks `boundaries.config.mjs` against `cargo metadata` (`pnpm boundaries`) |
| `scripts/web.compress.mjs` | Writes the gzip and Brotli copies of the web bundle (the image build) |
| `scripts/release.sh` | Version, tag, image tag, and release note helpers for the release workflows |
| `scripts/test-bruno.sh` | Bruno API tests: builds this checkout's API and runs it on its own throwaway database and port (`BRUNO_PORT`, default 3092), so it works next to `make dev`; `BASE_URL=<url>` tests a running server instead |
| `scripts/ci-scope.sh` | Selects the CI jobs a change needs; `scripts/test-ci-scope.sh` tests it |
| `scripts/delete-merged-branch` | Deletes a local branch only when its ancestry is in the default branch |
| `scripts/tests/` | Test runners (`integration.sh`, `smoke.sh`, `e2e.sh`, `test-db.sh`, `footprint.sh`, `light-web.sh`, `native.sh`), `psql.sh` (the local `psql`, else the one in the Postgres container), the Playwright tests (`e2e/`), the Bruno CLI's own workspace (`bruno/`), and the fake model server (`mockllm/`) |

## Stopping and Cleaning Up

- Stop `make dev` and `make mockllm` with `Ctrl+C`.
- `pnpm db:stop` stops Postgres and keeps its data.
- `make clean` removes build output, dependencies, and the database volume (all local data).
- `pnpm db:reset` wipes only the database. Run it once if your local database was created with Postgres 18: Postgres 19 starts empty and the old data is never read again.

## Troubleshooting

- **Port 3000 or 4000 is taken:** stop whatever uses it; the web dev server insists on port 4000.
- **The setup token scrolled away:** restart `make dev`; a new token is issued at each start while no account exists.
- **Something else:** every environment variable is in [docs/ENV.md](./ENV.md), and the full command list is in [README.md](../README.md#development).

## Running It as a Server Instead

To run the released image with Docker Compose instead of a development setup, follow [Quick Start](../README.md#quick-start) in the README and [docs/SELF-HOSTING.md](./SELF-HOSTING.md).
