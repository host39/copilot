# CLAUDE.md

Before starting a substantial task, check the current [DotMCP development working agreement](https://github.com/atb00ker/dotmcp/blob/main/development/CLAUDE.md) and its linked rules and skills on the default branch. Follow the guidance relevant to the task alongside the user’s latest instructions and this repository’s instructions. If DotMCP is unavailable, use the owner’s reviewed brief and local guidance, and report the access limitation.

Start with the [DotMCP development working agreement](https://github.com/atb00ker/dotmcp/blob/main/development/CLAUDE.md) and follow its links for the current task, including planning, quality, security, model choice, review and shipping. This file maps those steps to the workspace. If access is unavailable, use the owner's reviewed brief and the local instructions below. For Copilot-specific security checks, use the [Copilot security review](.claude/skills/copilot-security-review/SKILL.md).

Copilot: a lightweight self-hosted chat app for OpenAI-compatible, Anthropic, Gemini, and Ollama-type models, with projects, MCP tool servers, voice where the provider supports it, and schedules. A Rust (axum) API and a Rsbuild/React web app (also in Tauri shells for Linux and Android) on clean/DDD layering.

## Commands

Run these yourself from the repo root to verify work:

| Command | Checks |
| --- | --- |
| `make check` | Everything in one go, and it writes: rustfmt and Biome fixes, markdownlint fixes, regenerated contract bindings and fixtures (`packages/contracts/ts/generated/`, `packages/contracts/test/fixtures/`), Clippy (`-D warnings`), Rust import paths, `tsc`, `cargo test --workspace`, the TypeScript tests, `pnpm boundaries`, the Tauri crates (`scripts/tests/native.sh`), and everything that needs Postgres (`scripts/tests/integration.sh`: the tests marked `#[ignore]` through `scripts/tests/test-db.sh`, then the scripts below, the browser test only with Google Chrome). It creates `apps/api/.env.local` when missing and starts the development Postgres with `pnpm db:start` when nothing answers; it fails naming the tool when `curl`, `jq`, or `git` is missing. The Tauri step skips where WebKitGTK is missing, and the browser test where Google Chrome is |
| `bash scripts/tests/test-bruno.sh` | Bruno API tests: builds this checkout's API and runs it on its own throwaway database and port (`BRUNO_PORT`, default 3092), so it works next to `make dev`; `BASE_URL=<url>` tests a running server instead. Registers a run-unique account, which becomes the administrator of the fresh database |
| `bash scripts/tests/smoke.sh` | The API against `scripts/tests/mockllm` over HTTP: providers of both kinds, streamed replies, a provider error, an approved MCP tool call. Creates and drops its own throwaway database (needs Postgres and `jq`) |
| `bash scripts/tests/check-upgrade.sh` | The previous release tag's smoke test writes a database, this checkout's `migrate` upgrades it, and its server must read the data and answer a new turn (before the first tag both sides are this checkout). Needs Postgres, `jq`, and the full git history |
| `bash scripts/tests/e2e.sh` | The phone-size browser test (`scripts/tests/e2e`, Playwright in the system's Google Chrome at 390x844 with touch) against the server serving the production bundle and `scripts/tests/mockllm`, on a throwaway database (needs Postgres, `jq`, and Chrome) |
| `make mockllm` | Runs the fake model and MCP server on port 4010 (key `fake-key`) for trying the app by hand; keywords in `scripts/tests/mockllm/README.md` |
| `make migrations name=<name>` | Scaffolds a migration pair |
| `make migrate` | Applies migrations + readonly role grants, and the server role's when `DB_SERVER_PASSWORD` is set (needs Postgres) |

Run `make check` before considering work done. If a check needs infrastructure that is not running (WebKitGTK, Postgres, Chrome), the step prints that it skipped: say so instead of skipping it silently.

With Postgres up, `make check` also creates throwaway databases and starts local servers on test ports; that is expected.

**User-only** (these start Docker, change the database, or delete data): give the user the command instead of running it.

| Command | Purpose |
| --- | --- |
| `make setup` | Install, copy env, start Postgres, migrate, seed |
| `make dev` / `make dev-api` | Start Postgres and run the apps |
| `make seed` | Apply local SQL seed (`packages/database/seed/local/`) |
| `make clean` | Remove build output, dependencies, and the database volume |

After bumping `@biomejs/biome` in the catalog, run `pnpm biome migrate --write` if Biome reports deprecated configuration fields. Keep the local `$schema` path (`node_modules/@biomejs/biome/configuration_schema.json`) in `biome.json` files.

## Package Map

| Path | Role |
| --- | --- |
| `apps/api` | axum HTTP adapter: composition root (`helpers/bootstrap.rs`), the rsauth adapter (`helpers/auth.rs`, the only module that names `rsauth`), the run registry (`helpers/runs.rs`), the scheduler loop (`helpers/scheduler.rs`), turn launches shared by the routes and the scheduler (`helpers/turns.rs`), per-user stream limits (`helpers/streams.rs`), core to wire mapping (`wire/convert.rs`, `wire/serializer.rs`), OpenAPI routes under `/api` (server-sent events through `routes/sse.rs`), the web bundle (`WEB_DIR`), the `server` binary |
| `apps/web` | Rsbuild + React Router SPA |
| `scripts/tests/e2e` | Playwright browser tests at phone size (`tests/`), run by `scripts/tests/e2e.sh`; no Copilot code imports it |
| `apps/deb` | The Linux app (`.deb`, AppImage): the `copilot-deb` crate around `packages/shell`, its `tauri.conf.json`, capability, desktop entry, and configuration tests; see `apps/deb/README.md` |
| `apps/apk` | The Android app (APK): the `copilot-apk` library around `packages/shell`, its `tauri.conf.json`, capability, the committed Android project (`gen/android`), and configuration tests; see `apps/apk/README.md` |
| `packages/shell` | `copilot-shell`: the Tauri 2 shell both apps share (plugins, `save_file`, the navigation guard, the microphone answer) and their icons; see `packages/shell/README.md` |
| `packages/core` | Domain entities, services, repository traits (ports), `DomainError` |
| `packages/database` | Postgres pool, env parsing, sqlx migrations, seed, repository implementations, `migrate` and `seed` binaries |
| `packages/contracts` | Shared DTOs: Rust structs (source of truth, OpenAPI schemas) + generated TS types + Zod schemas; re-exports `@rsauth/contracts` for the web app; Rstest tests in `test/` |
| `packages/middleware` | CORS, error handler, request id, request logger, `JsonBody` extractor (authentication comes from rsauth's guard) |
| `packages/logger` | tracing subscriber setup |
| `packages/providers` | `copilot-providers`: OpenAI-compatible (Chat Completions and Responses) and Anthropic wire protocols over reqwest (implements `LlmGateway`) |
| `packages/mcp` | `copilot-mcp`: MCP client over Streamable HTTP and stdio child processes with rmcp (implements `ToolHost`) and the OAuth requests of a tool server sign-in (implements `ToolAuth`) |
| `packages/security` | `copilot-security`: AES-256-GCM sealing (`SecretCipher`) and the hardened outbound reqwest client builder |
| `scripts/tests/mockllm` | Dev only: a scriptable fake model server (OpenAI Chat Completions and Responses, and Anthropic) with an MCP server at `/mcp` (and over stdio with `--stdio`); no Copilot crate depends on it and it depends on none (`pnpm boundaries`), so it never reaches the image |

The three adapter crates use only core ports and the outbound client the composition root injects. The Tauri apps (`apps/deb`, `apps/apk`) and their shell (`packages/shell`) are excluded from the Cargo workspace, so `make check` never needs WebKitGTK; check them with `scripts/tests/native.sh` where WebKitGTK is installed. An app's build script reads plugin permissions only from its own dependencies, so each app also depends on the plugins its capability grants.

Identity comes from rsauth (`atb00ker/rsauth`, a Cargo git dependency): users, sessions, passwords, roles, user administration, and the `auth` schema. `copilot-core` never depends on it.

## Scripts

`scripts/` holds the helpers the Makefile, CI, and the Dockerfile call. A name says what a script acts on and when it runs (`*.dev.*` for local development); everything that tests the app lives in `scripts/tests/`.

| Path | Job |
| --- | --- |
| `scripts/api.dev.sh` | Runs the API with `apps/api/.env.local` (`make dev`, `make dev-api`), restarting on change when `watchexec` is installed |
| `scripts/env.dev.sh` | Creates the local env files from their samples and generates a `SECRET_KEY` (`make setup`, CI) |
| `scripts/with-env.sh` | Runs a command with an env file loaded, shell variables winning; the Rust binaries read only the process environment |
| `scripts/lint.rust.dev.sh` | The `rust-imports` rule's `super::` check (`make check`); no Clippy lint covers it |
| `scripts/boundaries.mjs` | Checks `boundaries.config.mjs` against `cargo metadata` (`pnpm boundaries`) |
| `scripts/web.compress.mjs` | Writes the gzip and Brotli copies of the web bundle (the image build) |
| `scripts/release.sh` | Version, tag, image tag, and release note helpers for the release workflows |
| `scripts/tests/` | Test runners (`integration.sh`, `smoke.sh`, `e2e.sh`, `check-upgrade.sh`, `test-bruno.sh`, `test-db.sh`, `footprint.sh`, `native.sh`), `psql.sh` (the local `psql`, else the one in the Postgres container), the Playwright tests (`e2e/`), the Bruno CLI's own workspace (`bruno/`), and the fake model server (`mockllm/`) |

## Non-Negotiables

- Domain logic lives in `copilot-core`; sqlx adapters in `copilot-database`. No domain logic in repositories or handlers.
- `copilot-core` must not depend on `axum`, `sqlx`, `utoipa`, `tokio`, `reqwest`, `rmcp`, contracts, database, middleware, logger, the adapter crates (providers, mcp, security), rsauth crates, or apps (`pnpm boundaries`). Only `apps/api` and `copilot-database` may depend on rsauth, through its `rsauth` facade; `copilot-database` only with the `migrate` feature, for the `auth` migrations.
- Services fail with `DomainError` variants carrying human-readable messages; HTTP mapping lives in `copilot-middleware` (`HttpError`). Infrastructure failures use `DomainError::internal("<dotted.key>", error)`.
- Wire services in the composition root (`ApiContext::create` / `create_app`), store them in `AppState`, and never construct repositories in handlers.
- Contracts are for the API and the web app; core does not depend on contracts. After changing a contract struct, update its samples in `packages/contracts/tests/fixtures.rs`, run `make check`, and update the Zod schema in `packages/contracts/ts/index.ts` (it must `satisfies` the generated type and parse every sample in `test/fixtures/`).
- `apps/web` only imports `@copilot/contracts` and talks to the API over HTTP.
- Log with `tracing` macros and dotted keys; no `println!` / `eprintln!` / `dbg!` (Clippy denies them) and no `console.*` outside `apps/web/src/logging.ts` (Biome denies it).
- TypeScript uses alias imports only (no `./` or `../`); Rust uses `crate::` paths (no `super::` outside test modules).
- No backward compatibility before `1.0.0` ([DotMCP compatibility](https://github.com/atb00ker/dotmcp/blob/main/development/rules/COMPATIBILITY.md)): no shims, fallbacks, or deprecated aliases; delete old code with its tests, docs, and env vars. Scaffold migrations with `make migrations name=<name>` and apply them with `make migrate`; until `1.0.0` they may be edited, squashed, or reset (`migrations`).
- Versions: everything stays at its current version (`0.1.0`) until the owner asks for a new one; then follow `/version-bump`. Until `1.0.0` a breaking change does not bump the version by itself; from `1.0.0` on, versions follow semver.
- Record every change an operator or user notices under "Unreleased" in `CHANGELOG.md`, with upgrade notes for anything an operator must do (a migration, a new or changed environment variable, a changed default).
- Dev uses `apps/api/.env.local` (API port **3000**); the web dev server runs on **4000**.

## Where to Look

- Architecture and domain workflow: [docs/adr/001-domain-driven-design.md](./docs/adr/001-domain-driven-design.md)
- Rust stack decisions: [docs/adr/003-rust-backend-stack.md](./docs/adr/003-rust-backend-stack.md)
- Contracts and TypeScript bindings: [docs/adr/004-contracts-and-type-sharing.md](./docs/adr/004-contracts-and-type-sharing.md)
- Migrations and seed: [docs/adr/002-database-migrations-and-seed.md](./docs/adr/002-database-migrations-and-seed.md)
- Environment variables: [docs/ENV.md](./docs/ENV.md)
- Self-hosting (compose, proxy, upgrades, backups): [docs/SELF-HOSTING.md](./docs/SELF-HOSTING.md)
- Footprint CI budgets: `scripts/tests/footprint.sh`
- Running it on your desktop: [docs/DEV.md](./docs/DEV.md)
- Product idea, requirements, and gaps: [docs/product/](./docs/product/)
- AI connections, the providers file: [docs/PROVIDERS.md](./docs/PROVIDERS.md), [docs/adr/008-connections-from-a-file.md](./docs/adr/008-connections-from-a-file.md)
- Memories, search over files and chats, and how an optional feature is built: [docs/adr/009-memories-and-search.md](./docs/adr/009-memories-and-search.md)
- Plugins, their two JSON files, and how far they are trusted: [docs/adr/006-plugin-marketplace.md](./docs/adr/006-plugin-marketplace.md)
- Agents and experts, and who may ask whom: [docs/adr/010-specialists-are-projects.md](./docs/adr/010-specialists-are-projects.md)
- One assistant and its permission boundaries: [docs/adr/007-one-assistant.md](./docs/adr/007-one-assistant.md)
- OpenAPI and Swagger UI: the `/add-domain` skill
- Dependency boundaries: [boundaries.config.mjs](./boundaries.config.mjs)

## AI Assistants

| Kind | Location |
| --- | --- |
| Rules | `.claude/rules/*.md`, each loaded for the paths in its frontmatter |
| Skills | `.claude/skills/`: `/add-domain`, `/architecture`, `/api-response-patterns`, `/bruno-tests`, `/dotted-error-messages`, `/undraw-illustrations`, `/brand-kit`, `/copilot-security-review`, `/version-bump` |
| Hooks | [Migration edit guard](.claude/hooks/deny-migration-edits.py), paused until `1.0.0` |
| Permissions | `.claude/settings.json`: checks and `make migrate` pre-allowed; other infrastructure and database commands ask first |

Use skills when adding domains, API routes, Bruno tests, or reviewing layer boundaries. Quality, security review, model choice, and agent limits come from DotMCP (linked above). Dotted keys are for logs and infrastructure errors only; client-facing `DomainError` messages stay human-readable.

## Project Rules

| Rule | Topic |
| --- | --- |
| `import-paths` | TypeScript alias imports; no `./` or `../` |
| `rust-imports` | `crate::` paths; no `super::` outside test modules |
| `migrations` | Edit or reset migrations until `1.0.0`, immutable after |
| `postgres-column-alignment` | Column order in `CREATE TABLE` for row alignment |
| `structured-logging` | Dotted keys for tracing logs and infrastructure errors |
| `markdown-title-case` | Title case for Markdown headings |
| `document-titles` | `Copilot \| <Action>` via `PageTitle` |
| `shared-css-styles` | Shared Tailwind classes in `main.css`, not TS exports |
| `parallel-db-reads` | Parallel SELECTs outside transactions, bounded by the pool |
| `cargo-habits` | Cargo habits for the Rust compile and lint loop; model choice links DotMCP |
