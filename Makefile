.PHONY: help install update update-latest setup dev dev-api dev-web run-api mockllm migrate seed migrations contracts icons test audit check build clean

.DEFAULT_GOAL := help

API_ENV := apps/api/.env.local
WITH_API_ENV := bash scripts/with-env.sh $(API_ENV)
CONTRACTS_TS := packages/contracts/ts/generated

help:
	@echo "Targets:"
	@echo "  install        Install pnpm and Cargo dependencies"
	@echo "  update         Update dependencies within semver ranges"
	@echo "  update-latest  Update pnpm dependencies to latest stable (Cargo: see README)"
	@echo "  setup          Install, create env files (with a SECRET_KEY), start Postgres, migrate, seed"
	@echo "  dev            Start Postgres, then run API (:3000) + web (:4000)"
	@echo "  dev-api        Start Postgres, then run the API only"
	@echo "  dev-web        Run the web dev server only"
	@echo "  mockllm        Fake model and MCP server (:4010, key fake-key; scripts/tests/mockllm/README.md)"
	@echo "  migrate        Apply migrations + role grants"
	@echo "  seed           Apply local SQL seed files"
	@echo "  migrations     Scaffold a migration pair (name=<name>)"
	@echo "  contracts      Regenerate TypeScript bindings and fixtures from Rust contracts"
	@echo "  icons          Regenerate every icon from the brand kit (docs/brand/README.md)"
	@echo "  test           Rust and TypeScript unit tests"
	@echo "  audit          Dependency advisories, licenses, and sources (needs cargo-deny and the network)"
	@echo "  check          Format, lint, type-check, test, and check dependency boundaries"
	@echo "  build          Release API binaries + production web bundle"
	@echo "  native-check   rustfmt, clippy, and tests of the Tauri apps (needs WebKitGTK)"
	@echo "  dev-desktop    Run the Linux app against the web dev server (:4000; apps/dca/README.md)"
	@echo "  dev-apk        Run the Android app on a device or emulator (needs the Android SDK and NDK; apps/apk/README.md)"
	@echo "  clean          Wipe build output, dependencies, and the database volume"

install:
	pnpm install
	pnpm --dir scripts/tests/bruno install
	cargo fetch

update:
	pnpm update
	cargo update

update-latest:
	pnpm update-latest
	pnpm --dir scripts/tests/bruno up --latest
	cargo update

setup: install
	bash scripts/env.dev.sh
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

icons:
	bash docs/brand/scripts/icons.sh

test:
	cargo test --workspace
	cargo test -q -p copilot-routes --no-default-features --features accounts
	pnpm test

check:
	cargo fmt --all
	pnpm check:fix:all
	pnpm check:markdown:fix
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	cargo clippy -p copilot-routes --no-default-features --features accounts --all-targets -- -D warnings
	cargo clippy -p copilot-routes --no-default-features -- -D warnings
	bash scripts/lint-rust-imports.sh
	pnpm type-check
	$(MAKE) --no-print-directory test
	bash scripts/tests/plugin-kit.sh
	pnpm boundaries

# The Security workflow runs the same checks; `deny.toml` holds the rules.
audit:
	@command -v cargo-deny >/dev/null || (echo "Install cargo-deny first: cargo install --locked cargo-deny" && false)
	cargo deny --all-features check
	for crate in apps/dca apps/apk packages/native packages/plugin-kit; do cargo deny --manifest-path $$crate/Cargo.toml check || exit 1; done
	pnpm audit --prod

build:
	cargo build --release -p copilot-api -p copilot-database
	pnpm --filter @copilot/web build

clean:
	docker compose down -v
	cargo clean
	find . -name node_modules -type d -prune -exec rm -rf {} +
	find . \( -name dist -o -name out -o -name .run \) -type d -prune -exec rm -rf {} +

# Desktop and mobile apps.
include native.mk
