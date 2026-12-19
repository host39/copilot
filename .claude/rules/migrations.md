---
paths:
  - "packages/database/migrations/**"
  - "packages/database/src/repositories/**"
---

# Migrations

Migrations in `packages/database/migrations/` are plain SQL applied by sqlx.

## Before 1.0

No database exists that must be upgraded (see [DotMCP compatibility](https://github.com/atb00ker/dotmcp/blob/main/development/rules/COMPATIBILITY.md)).

1. Migrations may be edited, squashed, or deleted until the `1.0.0` release. Prefer one baseline migration and change the schema by editing it (and its `.down.sql`). Never write data migrations, backfills, or upgrade paths for old rows.
2. Scaffold a first migration with `make migrations name=<snake_case_name>`; keep `.down.sql` an exact revert of `.up.sql`.
3. Follow the `postgres-column-alignment` rule.
4. Implement repository changes in `packages/database/src/repositories/` and register new tables in `packages/database/src/operations/describe/mod.rs` so readonly grants stay in sync (only when the readonly role may read the table, omitting sealed columns).
5. Apply it with `make migrate` (Postgres must be running) and run `make check` with Postgres up; `packages/database/tests/schema` checks alignment, keys, and readonly grants. After editing a migration that was already applied locally, recreate the local database.

## From 1.0

Committed migrations are immutable: sqlx checksums every applied migration, so add a new migration for every change, and `scripts/tests/check-upgrade.sh` proves each release upgrades the previous one.
