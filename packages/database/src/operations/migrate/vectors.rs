//! The tables of the search by meaning. They need the `pgvector` extension, so they have a schema
//! and a history of their own, and an install without it goes without them.

use std::sync::LazyLock;

use sqlx::migrate::Migrator;

use crate::operations::migrate::MigrationError;
use crate::types::DbPool;

pub const VECTORS_SCHEMA: &str = "vectors";

/// Tracked in `vectors._sqlx_migrations`. They reference Copilot's own tables.
pub static VECTORS_MIGRATOR: LazyLock<Migrator> = LazyLock::new(|| {
    let mut migrator = sqlx::migrate!("./vectors");
    migrator.dangerous_set_table_name("vectors._sqlx_migrations");
    migrator.create_schema(VECTORS_SCHEMA);
    migrator
});

/// Applies the pending migrations when this Postgres has pgvector 0.7 (the first with
/// `halfvec`) or newer; `false` when it has not.
pub async fn vectors(pool: &DbPool) -> Result<bool, MigrationError> {
    let offered: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_available_extension_versions WHERE name = 'vector' \
         AND string_to_array(version, '.')::integer[] >= ARRAY[0, 7])",
    )
    .fetch_one(pool)
    .await
    .map_err(|error| MigrationError::Vectors(error.into()))?;
    if offered {
        VECTORS_MIGRATOR
            .run(pool)
            .await
            .map_err(MigrationError::Vectors)?;
    }
    Ok(offered)
}

/// Whether [`vectors`] made the tables. Reads the catalog, which every role may.
pub async fn vectors_ready(pool: &DbPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_tables \
         WHERE schemaname = 'vectors' AND tablename = 'chunks')",
    )
    .fetch_one(pool)
    .await
}
