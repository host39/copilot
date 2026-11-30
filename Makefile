.PHONY: help install update update-latest setup dev dev-api dev-web run-api mockllm migrate seed migrations contracts test test-db test-bruno smoke test-upgrade e2e lint format type-check boundaries check ci build app-lint app-test deb-dev deb-build apk-dev apk-build clean

.DEFAULT_GOAL := help

API_ENV := apps/api/.env.local
WITH_API_ENV := bash scripts/with-env.sh $(API_ENV)
CONTRACTS_TS := packages/contracts/ts/generated
CONTRACTS_FIXTURES := packages/contracts/test/fixtures

help:
	@echo "Targets:"
	@echo "  install        Install pnpm and Cargo dependencies"
	@echo "  update         Update dependencies within semver ranges"
	@echo "  update-latest  Update pnpm dependencies to latest stable (Cargo: see README)"
	@echo "  setup          Install, create env files (with a SECRET_KEY), start Postgres, migrate, seed"
	@echo "  dev            Start Postgres, then run API (:3000) + web (:4000)"
	@echo "  dev-api        Start Postgres, then run the API only"
	@echo "  dev-web        Run the web dev server only"
	@echo "  mockllm        Run the fake model and MCP server (:4010, key fake-key; scripts/tests/mockllm/README.md)"
	@echo "  migrate        Apply migrations + readonly grants"
	@echo "  seed           Apply local SQL seed files"
	@echo "  migrations     Scaffold a migration pair (name=<name>)"
	@echo "  contracts      Regenerate TypeScript bindings and conformance fixtures from Rust contracts"
	@echo "  test           Rust and TypeScript unit tests"
	@echo "  test-db        Tests that need Postgres (ignored by default; one throwaway database each)"
	@echo "  test-bruno     Bruno API tests (starts this checkout's API; BASE_URL=<url> tests a running one)"
	@echo "  smoke          The API against mockllm over HTTP, on a throwaway database (needs Postgres)"
	@echo "  test-upgrade   A database written by the previous release tag, upgraded and used by this commit (needs Postgres)"
	@echo "  e2e            Phone-size browser test (Playwright, Google Chrome) against the server and mockllm (needs Postgres)"
	@echo "  lint           rustfmt, clippy, Rust import paths, Biome, markdownlint"
	@echo "  format         Auto-fix formatting and lint"
	@echo "  type-check     cargo check + tsc across the workspace"
	@echo "  boundaries     Enforce crate dependency rules"
	@echo "  check          format + lint + type-check + test + boundaries"
	@echo "  ci             check without writes, plus contract drift"
	@echo "  build          Release API binaries + production web bundle"
	@echo "  app-lint       rustfmt and Clippy for the shell and both apps (needs WebKitGTK)"
	@echo "  app-test       Rust unit tests of the shell and the Linux app (needs WebKitGTK)"
	@echo "  deb-dev        Linux app on the web dev server (needs WebKitGTK; apps/deb/README.md)"
	@echo "  deb-build      Linux .deb (needs WebKitGTK)"
	@echo "  apk-dev        Android app on a device or emulator (needs the Android SDK and NDK; apps/apk/README.md)"
	@echo "  apk-build      Debug-signed arm64 APK (needs the Android SDK and NDK)"
	@echo "  clean          Wipe build output, dependencies, and the database volume"

install:
	pnpm install
	pnpm --dir scripts/tests/bruno install
	cargo fetch

update:
	pnpm update
	pnpm --dir scripts/tests/bruno update
	cargo update

update-latest:
	pnpm update-latest
	pnpm --dir scripts/tests/bruno update --latest
	cargo update

setup: install
	bash scripts/env-local.sh
	pnpm db:start
	$(MAKE) --no-print-directory migrate
	$(MAKE) --no-print-directory seed

dev:
	pnpm db:start
	$(MAKE) --no-print-directory -j 2 run-api dev-web

dev-api:
	pnpm db:start
	$(MAKE) --no-print-directory run-api

dev-web:
	pnpm --filter @copilot/web dev

run-api:
	bash scripts/dev-api.sh

mockllm:
	cargo run -q -p mockllm

migrate:
	$(WITH_API_ENV) cargo run -q -p copilot-database --bin migrate

seed:
	$(WITH_API_ENV) cargo run -q -p copilot-database --bin seed

migrations:
	bash packages/database/scripts/generate-migration.sh $(name)

contracts:
	rm -rf $(CONTRACTS_TS)
	cargo test -q -p copilot-contracts export_bindings
	cargo test -q -p copilot-contracts --test fixtures

test:
	cargo test --workspace
	pnpm test

test-db:
	$(WITH_API_ENV) bash scripts/tests/test-db.sh

test-bruno:
	bash scripts/tests/test-bruno.sh

smoke:
	bash scripts/tests/smoke.sh

test-upgrade:
	bash scripts/tests/check-upgrade.sh

e2e:
	bash scripts/tests/e2e.sh

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	bash scripts/lint-rust-imports.sh
	pnpm check:all
	pnpm check:markdown

format:
	cargo fmt --all
	pnpm check:fix:all
	pnpm check:markdown:fix

type-check:
	cargo check --workspace --all-targets --all-features
	pnpm type-check

boundaries:
	pnpm boundaries

check: format lint type-check test boundaries

ci: lint type-check test boundaries contracts
	git diff --exit-code -- $(CONTRACTS_TS) $(CONTRACTS_FIXTURES) || (echo "Run 'make contracts' and commit the result." && false)
	@test -z "$$(git ls-files --others --exclude-standard -- $(CONTRACTS_TS) $(CONTRACTS_FIXTURES))" || (echo "Untracked bindings or fixtures: run 'make contracts' and commit." && false)

build:
	cargo build --release -p copilot-api -p copilot-database
	pnpm --filter @copilot/web build

# The Tauri apps (apps/deb for Linux, apps/apk for Android) and the shell they share
# (packages/shell) build outside the Cargo workspace and outside `make check`. They share one
# target directory, so Tauri and its plugins compile once for all three.
TAURI_CRATES := packages/shell/Cargo.toml apps/deb/Cargo.toml apps/apk/Cargo.toml
TAURI_TARGET := $(CURDIR)/target/tauri

app-lint:
	@for crate in $(TAURI_CRATES); do \
		cargo fmt --manifest-path $$crate --check && \
		CARGO_TARGET_DIR=$(TAURI_TARGET) cargo clippy --manifest-path $$crate --all-targets -- -D warnings || exit 1; \
	done

app-test:
	@for crate in packages/shell/Cargo.toml apps/deb/Cargo.toml; do \
		CARGO_TARGET_DIR=$(TAURI_TARGET) cargo test --manifest-path $$crate || exit 1; \
	done

deb-dev:
	CARGO_TARGET_DIR=$(TAURI_TARGET) pnpm --filter @copilot/deb tauri dev

deb-build:
	CARGO_TARGET_DIR=$(TAURI_TARGET) pnpm --filter @copilot/deb tauri build --bundles deb

apk-dev:
	CARGO_TARGET_DIR=$(TAURI_TARGET) pnpm --filter @copilot/apk tauri android dev

apk-build:
	CARGO_TARGET_DIR=$(TAURI_TARGET) pnpm --filter @copilot/apk tauri android build --apk --target aarch64

clean:
	docker compose down -v
	cargo clean
	find . -name node_modules -type d -prune -exec rm -rf {} +
	find . \( -name dist -o -name out -o -name .run \) -type d -prune -exec rm -rf {} +
