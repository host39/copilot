//! Tests of the schema as a whole (needs Postgres): migrations up, down, and up again with
//! rsauth's `auth` schema intact, column alignment, tenant isolation keys, `CHECK`
//! constraints, the readonly and server roles, and what deleting rows cascades or clears.
//! Also the way of an account to sealed records and back, which every table is part of.
//!
//! Every test gets a throwaway database (`#[sqlx::test(migrations = false)]`) and starts with
//! [`fixtures::migrated`], which runs the same `migrate::run` as a real install.

mod constraints;
mod deletes;
mod encryption;
mod fixtures;
mod migrations;
mod readonly;
mod server_role;
