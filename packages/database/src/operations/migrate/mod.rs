//! Schema migrations, embedded at compile time from `packages/database/migrations/`.
//!
//! A migration is immutable once it is part of a release or applied to a deployed database: `sqlx`
//! stores a checksum per applied migration and refuses to run when an applied file changes. See
//! `docs/adr/002-database-migrations-and-seed.md`.
//!
//! [`run`] is the one entry point for the `migrate` binary and for database tests. Tests use
//! `#[sqlx::test(migrations = false)]` and call [`run`] first, so they get the same schema as a
//! real install: rsauth's `auth` migrations, then [`MIGRATOR`].

pub mod seed;
#[cfg(feature = "rag")]
mod vectors;

use sqlx::migrate::{MigrateError, Migrator};

#[cfg(feature = "rag")]
pub use crate::operations::migrate::vectors::{
    VECTORS_MIGRATOR, VECTORS_SCHEMA, vectors, vectors_ready,
};
use crate::types::DbPool;

/// Copilot's own migrations, tracked in `public._sqlx_migrations`. They reference `auth.users`,
/// so they only run after rsauth's (see [`run`]).
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// The Postgres schema rsauth owns. Copilot never writes to it, and the readonly role gets
/// no grant on it.
pub const AUTH_SCHEMA: &str = "auth";

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// rsauth's migrations failed; the source says why.
    #[error("database.migrate.auth.failed")]
    Auth(#[source] rsauth::AuthError),
    #[error("database.migrate.copilot.failed")]
    Copilot(#[from] MigrateError),
    #[cfg(feature = "rag")]
    #[error("database.migrate.vectors.failed")]
    Vectors(#[source] MigrateError),
}

/// Applies rsauth's pending `auth` migrations (history in `auth._sqlx_migrations`), then
/// Copilot's ([`MIGRATOR`], history in `_sqlx_migrations`), and returns how many Copilot
/// migrations the binary embeds. Both steps skip applied migrations, so running it again is a
/// no-op.
pub async fn run(pool: &DbPool) -> Result<usize, MigrationError> {
    rsauth::migrate(pool).await.map_err(MigrationError::Auth)?;
    MIGRATOR.run(pool).await?;
    Ok(count())
}

/// How many Copilot migrations the binary embeds (each reversible pair counts once).
pub fn count() -> usize {
    MIGRATOR
        .iter()
        .filter(|migration| migration.migration_type.is_up_migration())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn applies_every_migration_once(pool: DbPool) {
        let embedded = run(&pool).await.expect("first run applies the migrations");
        let again = run(&pool).await.expect("second run is a no-op");
        assert_eq!(again, embedded);

        let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
            .fetch_one(&pool)
            .await
            .expect("the history table exists");
        assert_eq!(usize::try_from(applied).expect("non-negative"), embedded);

        let auth: i64 = sqlx::query_scalar("SELECT count(*) FROM auth._sqlx_migrations")
            .fetch_one(&pool)
            .await
            .expect("rsauth keeps its own history in the auth schema");
        assert!(auth > 0, "rsauth's migrations run first");
    }

    #[test]
    fn every_migration_can_be_reverted() {
        let downs = MIGRATOR
            .iter()
            .filter(|migration| migration.migration_type.is_down_migration())
            .count();
        assert!(count() > 0);
        assert_eq!(downs, count(), "every .up.sql has a .down.sql");
    }
}
