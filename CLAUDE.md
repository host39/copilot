# CLAUDE.md

Before starting a substantial task, check the current [DotMCP development working agreement](https://github.com/atb00ker/dotmcp/blob/main/development/CLAUDE.md) and its linked rules and skills on the default branch. Follow the guidance relevant to the task alongside the user's latest instructions and this repository's instructions. Follow its links for the current task, including planning, review and shipping. This file maps those steps to the workspace. When private DotMCP access is unavailable, use the owner's reviewed brief and the repository's own instructions, and report the access limitation.

Copilot: a lightweight self-hosted chat app for OpenAI-compatible, Anthropic, Gemini, and Ollama-type models, with assistants and agents, MCP tool servers, voice where the provider supports it, and schedules. A Rust (axum) API and a Rsbuild/React web app (also in Tauri shells for Linux and Android) on clean/DDD layering. Product idea, requirements, and gaps are in [docs/product/](./docs/product/).

## Workspace

| Area | Local guidance |
| --- | --- |
| Layers and dependencies | [Architecture](.claude/skills/architecture/SKILL.md), [ADR-001](docs/adr/001-domain-driven-design.md), [ADR-003](docs/adr/003-rust-backend-stack.md) and [boundary checks](boundaries.config.mjs) |
| Domain features | [Add a domain](.claude/skills/add-domain/SKILL.md) in `packages/core`, implement ports in `packages/database` and wire services in `apps/api` |
| HTTP and shared types | [API response patterns](.claude/skills/api-response-patterns/SKILL.md), [contract generation](docs/adr/004-contracts-and-type-sharing.md) and [Bruno tests](.claude/skills/bruno-tests/SKILL.md) |
| Authentication | [RSAuth integration](.claude/rules/rsauth.md) and the [Copilot security review](.claude/skills/copilot-security-review/SKILL.md) |
| Database and runtime | [SQLx migrations](.claude/rules/migrations.md), [ADR-002](docs/adr/002-database-migrations-and-seed.md), [self-hosting](docs/SELF-HOSTING.md) and [environment variables](docs/ENV.md) |
| Models and assistant | [AI connections](docs/PROVIDERS.md), [ADR-008](docs/adr/008-connections-from-a-file.md) and [assistants](docs/adr/016-several-assistants.md) |
| Logs and errors | [Structured logging](.claude/rules/structured-logging.md) and [error messages](.claude/skills/dotted-error-messages/SKILL.md) |
| Web and assets | [Page titles](.claude/rules/document-titles.md), [shared styles](.claude/rules/shared-css-styles.md), [illustrations](.claude/skills/undraw-illustrations/SKILL.md) and [brand assets](.claude/skills/brand-kit/SKILL.md) |
| Apps | [Linux app](apps/dca/README.md), [Android app](apps/apk/README.md), [shared shell](packages/native/README.md) and [ADR-005](docs/adr/005-copilot-architecture.md) |
| Install and offline use | [Progressive web app](docs/PWA.md): list every path the server answers in `serverPaths` |
| Maintenance | [Version files and migration hook](.claude/skills/version-bump/SKILL.md), [dependency updates](docs/dependency-updates.md) and footprint budgets (`scripts/tests/footprint.sh`) |

The [package map](docs/DEV.md#package-map) describes the checkout. Read applicable [path rules](.claude/rules/) for the files you touch. The API uses port 3000 and the web dev server uses 4000 by default.

## Local Checks

Select checks using [DotMCP's verification guidance](https://github.com/atb00ker/dotmcp/blob/main/development/skills/run-checks/SKILL.md) and the repository's [CI path selection](scripts/ci-scope.sh). Run commands from the workspace root.

| Change | Commands |
| --- | --- |
| Markdown, rules or skills | `pnpm check:markdown` and `pnpm exec markdownlint ".claude/**/*.md"` for hidden instructions. Verify changed links and examples. |
| Rust | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo clippy -p copilot-routes --no-default-features --features accounts --all-targets -- -D warnings`, `cargo clippy -p copilot-routes --no-default-features -- -D warnings` (what the apps run), `bash scripts/lint-rust-imports.sh`, `cargo test --workspace`, `cargo test -p copilot-routes --no-default-features --features accounts`, `pnpm boundaries` |
| Web | `pnpm check:all`, `pnpm type-check`, `pnpm test`, `pnpm --filter @copilot/web build` |
| Contracts | `make contracts` regenerates `packages/contracts/ts/generated/` and `packages/contracts/test/fixtures/`. Review new files, update the Zod validators and check API and web consumers. |
| Database or API behavior | `bash scripts/with-env.sh apps/api/.env.local bash scripts/tests/test-db.sh` runs PostgreSQL tests. `bash scripts/test-bruno.sh` runs API tests on its own database. `bash scripts/tests/integration.sh` runs both plus the smoke test (`scripts/tests/smoke.sh`) and the phone-size browser test (`scripts/tests/e2e.sh`, needs Google Chrome). It starts the development Postgres with Docker when nothing answers. |
| Tauri apps | `make native-check` (needs WebKitGTK, [packages/native/README.md](packages/native/README.md)) |
| Integrated workspace or dependency changes | `make check` formats files, runs lint, type checks, tests and boundaries. CI regenerates TypeScript bindings to check for drift. After a dependency change, `make audit` checks advisories, licenses and sources against [`deny.toml`](deny.toml); the Security workflow runs it too. |

Use `make help` to discover optional targets. The Tauri shells build outside the Cargo workspace with platform-specific prerequisites. Consult [platform scope](https://github.com/atb00ker/dotmcp/blob/main/development/rules/PLATFORMS.md) before starting platform work.

After a Biome upgrade, run `pnpm biome migrate --write` if fields are deprecated. Keep the local schema path in `biome.json`.

## Copilot Rules

- Domain logic lives in `copilot-core`; sqlx adapters in `copilot-database`. No domain logic in repositories or handlers.
- `copilot-core` must not depend on `axum`, `sqlx`, `utoipa`, `tokio`, `reqwest`, `rmcp`, contracts, database, middleware, logger, the adapter crates (providers, mcp, documents, security), rsauth crates, or apps (`pnpm boundaries`). Only `copilot-routes`, `copilot-database` and `copilot-device` may depend on rsauth, through its `rsauth` facade; `copilot-database` only with the `migrate` feature, for the `auth` migrations, and `copilot-device` only with its vault, for the keys and records of encrypted accounts.
- Services fail with `DomainError` variants carrying human-readable messages; HTTP mapping lives in `copilot-middleware` (`HttpError`). Infrastructure failures use `DomainError::internal("<dotted.key>", error)`.
- Wire services in the composition root (`ApiContext::create` / `create_app`), store them in `AppState`, and never construct repositories in handlers.
- Contracts are for the API and the web app; core does not depend on contracts. After changing a contract struct, update its samples in `packages/contracts/tests/fixtures.rs`, run `make contracts`, and update the Zod schema in `packages/contracts/ts/index.ts` (it must `satisfies` the generated type and parse every sample in `test/fixtures/`).
- `apps/web` only imports `@copilot/contracts` and talks to the API over HTTP.
- Log with `tracing` macros and dotted keys; no `println!` / `eprintln!` / `dbg!` (Clippy denies them) and no `console.*` outside `apps/web/src/logging.ts` (Biome denies it).
- TypeScript uses alias imports only (no `./` or `../`); Rust uses `crate::` paths (no `super::` outside test modules).
- No backward compatibility before `1.0.0` ([DotMCP compatibility](https://github.com/atb00ker/dotmcp/blob/main/development/rules/COMPATIBILITY.md)): no shims, fallbacks, or deprecated aliases; delete old code with its tests, docs, and env vars. Scaffold migrations with `make migrations name=<name>` and apply them with `make migrate`; until `1.0.0` they may be edited, squashed, or reset (`migrations`).
- Versions: everything stays at its current version (`0.1.0`) until the owner asks for a new one; then follow `/version-bump`. Until `1.0.0` a breaking change does not bump the version by itself; from `1.0.0` on, versions follow semver.
- Record every change an operator or user notices under "Unreleased" in `CHANGELOG.md`, with upgrade notes for anything an operator must do (a migration, a new or changed environment variable, a changed default).
- Dev uses `apps/api/.env.local` (API port **3000**); the web dev server runs on **4000**.

## Local Safeguards

- [Claude permissions](.claude/settings.json) govern local commands. `make setup`, `make dev` and `make dev-api` start infrastructure. Setup also migrates and seeds. Keep configured database changes and resets under developer control. `make clean` deletes the database volume.
- Husky runs [staged checks](.husky/pre-commit) and the [push guard](.husky/pre-push). Refresh the cached default after a branch change with `git remote set-head origin --auto`. The [local deletion helper](scripts/delete-merged-branch) requires verified ancestry. Follow [DotMCP shipping](https://github.com/atb00ker/dotmcp/blob/main/development/skills/ship-change/SKILL.md) for rebased changes.
