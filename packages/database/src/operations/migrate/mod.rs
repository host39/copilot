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
    #[error(
        "database.migrate.incompatible This build requires a fresh database. Preserve the old installation and keys. See docs/SELF-HOSTING.md."
    )]
    Incompatible,
    #[error("database.migrate.pending Run the migrations before starting the server.")]
    Pending,
    #[error("database.migrate.check.failed")]
    Check(#[from] sqlx::Error),
    /// rsauth's migrations failed; the source says why.
    #[error("database.migrate.auth.failed")]
    Auth(#[source] rsauth::AuthError),
    #[error("database.migrate.copilot.failed")]
    Copilot(#[from] MigrateError),
    #[cfg(feature = "rag")]
    #[error("database.migrate.vectors.failed")]
    Vectors(#[source] MigrateError),
}

// These migrations create the tables we use to detect a restore without history.
// Later migrations can be pending even when these tables already exist.
const AUTH_BASELINE: i64 = 20_261_126_170_000;
const TOOLS_BASELINE: i64 = 20_261_126_200_451;
const PROTECTED: [(&str, i64); 6] = [
    ("public.user_settings", 20_261_126_200_447),
    ("public.tool_servers", TOOLS_BASELINE),
    ("public.tool_server_credentials", TOOLS_BASELINE),
    ("public.oauth_flows", TOOLS_BASELINE),
    ("public.personas", 20_261_126_200_452),
    ("public.opening_records", 20_261_222_180_000),
];

/// Refuse an incompatible restore before either migrator writes or the service reads a
/// credential. The server role has read-only access to both history tables. An empty
/// installation can be initialized by the migrator, never by the service.
async fn current(pool: &DbPool) -> Result<bool, MigrationError> {
    let auth = rsauth::schema_status(pool)
        .await
        .map_err(MigrationError::Auth)?;
    let (users, history, present): (bool, bool, Vec<String>) = sqlx::query_as(
        "SELECT to_regclass('auth.users') IS NOT NULL,
                to_regclass('public._sqlx_migrations') IS NOT NULL,
                ARRAY(SELECT tbl FROM unnest($1::text[]) AS tracked(tbl)
                      WHERE to_regclass(tbl) IS NOT NULL)",
    )
    .bind(PROTECTED.map(|(table, _)| table))
    .fetch_one(pool)
    .await?;
    let auth_applied = !auth.pending.contains(&AUTH_BASELINE);
    if !auth.changed.is_empty() || !auth.unknown.is_empty() || users != auth_applied {
        return Err(MigrationError::Incompatible);
    }

    let applied: Vec<(i64, bool, Vec<u8>)> = if history {
        sqlx::query_as(
            "SELECT version, success, checksum FROM public._sqlx_migrations ORDER BY version",
        )
        .fetch_all(pool)
        .await?
    } else {
        Vec::new()
    };
    let mut embedded = MIGRATOR
        .iter()
        .filter(|m| m.migration_type.is_up_migration());
    for (version, success, checksum) in &applied {
        if !success
            || embedded
                .next()
                .is_none_or(|m| m.version != *version || m.checksum.as_ref() != checksum)
        {
            return Err(MigrationError::Incompatible);
        }
    }
    // A restore without a matching history is not a fresh database.
    if (!users && !applied.is_empty())
        || PROTECTED.iter().any(|(table, baseline)| {
            present.iter().any(|name| name == table)
                != applied.iter().any(|(version, _, _)| version == baseline)
        })
    {
        return Err(MigrationError::Incompatible);
    }
    Ok(auth.is_current() && embedded.next().is_none())
}

/// Mandatory for both normal startup and key replacement.
pub async fn require_current(pool: &DbPool) -> Result<(), MigrationError> {
    if !current(pool).await? {
        return Err(MigrationError::Pending);
    }
    Ok(())
}

/// Applies rsauth's pending `auth` migrations (history in `auth._sqlx_migrations`), then
/// Copilot's ([`MIGRATOR`], history in `_sqlx_migrations`), and returns how many Copilot
/// migrations the binary embeds. Both steps skip applied migrations, so running it again is a
/// no-op.
pub async fn run(pool: &DbPool) -> Result<usize, MigrationError> {
    current(pool).await?;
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

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn only_migrate_can_resume_a_matching_prefix(pool: DbPool) {
        rsauth::migrate(&pool).await.unwrap();
        assert_pending(&pool).await;
        run(&pool).await.expect("resume after auth");
        MIGRATOR.undo(&pool, TOOLS_BASELINE).await.unwrap();
        assert_pending(&pool).await;
        run(&pool).await.expect("resume after tools");
        require_current(&pool).await.expect("ready");
    }

    async fn assert_pending(pool: &DbPool) {
        assert!(matches!(
            require_current(pool).await,
            Err(MigrationError::Pending)
        ));
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn changed_tool_history_stops_migration_and_startup(pool: DbPool) {
        assert_pending(&pool).await;
        run(&pool).await.expect("fresh database");
        sqlx::query("UPDATE public._sqlx_migrations SET checksum = 'old' WHERE version = $1")
            .bind(TOOLS_BASELINE)
            .execute(&pool)
            .await
            .unwrap();
        assert_incompatible(&pool).await;
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn changed_auth_history_stops_migration_and_startup(pool: DbPool) {
        run(&pool).await.expect("fresh database");
        sqlx::query("UPDATE auth._sqlx_migrations SET checksum = 'old'")
            .execute(&pool)
            .await
            .unwrap();
        assert_incompatible(&pool).await;
    }

    async fn assert_incompatible(pool: &DbPool) {
        assert!(matches!(
            require_current(pool).await,
            Err(MigrationError::Incompatible)
        ));
        assert!(matches!(run(pool).await, Err(MigrationError::Incompatible)));
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn missing_history_does_not_make_an_existing_table_fresh(pool: DbPool) {
        sqlx::query("CREATE TABLE public.user_settings (user_id uuid, instructions text)")
            .execute(&pool)
            .await
            .unwrap();
        assert_incompatible(&pool).await;
        let untouched: bool = sqlx::query_scalar("SELECT to_regclass('auth.users') IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(untouched);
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
