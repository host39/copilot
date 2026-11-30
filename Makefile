.PHONY: help setup update dev dev-api api dev-web dev-deb dev-apk mockllm check test-db test-full migrate migrations seed build clean

.DEFAULT_GOAL := help

WITH_API_ENV := bash scripts/with-env.sh apps/api/.env.local

help:
	@echo "Targets:"
	@echo "  setup        Install dependencies, create env files (with a SECRET_KEY), start Postgres, migrate, seed"
	@echo "  update       Update every dependency to its newest stable version"
	@echo "  dev          Start Postgres, then run the API (:3000) and the web dev server (:4000)"
	@echo "  dev-api      Start Postgres, then run the API only"
	@echo "  dev-web      Run the web dev server only"
	@echo "  dev-deb      Linux app on the web dev server, with live reload (needs WebKitGTK; apps/deb/README.md)"
	@echo "  dev-apk      Android app on a device or emulator (needs the Android SDK and NDK; apps/apk/README.md)"
	@echo "  mockllm      The fake model and MCP server (:4010, key fake-key; scripts/tests/mockllm/README.md)"
	@echo "  check        Format, regenerate contracts, lint, type-check, test, boundaries, and the Tauri crates"
	@echo "  test-db      Tests that need Postgres (one throwaway database each)"
	@echo "  test-full    test-db, Bruno, the smoke test, the upgrade check, and the browser test (needs Postgres)"
	@echo "  migrate      Apply migrations and role grants"
	@echo "  migrations   Scaffold a migration pair (name=<name>)"
	@echo "  seed         Apply the local SQL seed"
	@echo "  build        Release API binaries and the production web bundle"
	@echo "  clean        Remove build output, dependencies, and the database volume"

setup:
	pnpm install
	pnpm --dir scripts/tests/bruno install
	cargo fetch
	bash scripts/env.dev.sh
	pnpm db:start
	$(MAKE) --no-print-directory migrate
	$(MAKE) --no-print-directory seed

update:
	pnpm up -r --latest
	pnpm --dir scripts/tests/bruno up --latest
	cargo update

dev:
	pnpm db:start
	$(MAKE) --no-print-directory -j 2 dev-web api

dev-api:
	pnpm db:start
	bash scripts/api.dev.sh

# The API without starting Postgres, for `dev` (which starts it once).
api:
	bash scripts/api.dev.sh

dev-web:
	pnpm --filter @copilot/web dev

dev-deb:
	pnpm --filter @copilot/deb tauri:dev

dev-apk:
	pnpm --filter @copilot/apk tauri:dev

mockllm:
	cargo run -q -p mockllm

# Writes: formats the code and regenerates the contract bindings and fixtures, so CI's
# `git diff --exit-code` catches anything not committed.
check:
	cargo fmt --all
	pnpm check:fix:all
	pnpm check:markdown:fix
	rm -rf packages/contracts/ts/generated
	cargo test -q -p copilot-contracts export_bindings
	cargo test -q -p copilot-contracts --test fixtures
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	bash scripts/lint.rust.dev.sh
	pnpm type-check
	cargo test --workspace
	pnpm test
	pnpm boundaries
	bash scripts/tests/native.sh

test-db:
	$(WITH_API_ENV) bash scripts/tests/test-db.sh

test-full: test-db
	bash scripts/tests/test-bruno.sh
	bash scripts/tests/smoke.sh
	bash scripts/tests/check-upgrade.sh
	bash scripts/tests/e2e.sh

migrate:
	$(WITH_API_ENV) cargo run -q -p copilot-database --bin migrate

migrations:
	bash packages/database/scripts/generate-migration.sh $(name)

seed:
	$(WITH_API_ENV) cargo run -q -p copilot-database --bin seed

build:
	cargo build --release -p copilot-api -p copilot-database
	pnpm --filter @copilot/web build

clean:
	docker compose down -v
	cargo clean
	find . -name node_modules -type d -prune -exec rm -rf {} +
	find . \( -name dist -o -name out -o -name .run \) -type d -prune -exec rm -rf {} +
