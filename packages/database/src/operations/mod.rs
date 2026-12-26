//! Operational tasks for migrations, seed data and server key rotation.

pub mod describe;
pub mod migrate;
pub mod readonly;
pub mod server;

use copilot_core::{BoxError, DomainError, DomainResult, Environment, LogLevel};
use copilot_logger::LoggerOptions;
use sqlx::{Postgres, Transaction};

use crate::env::{Env, EnvParser};
use crate::types::DbPool;

/// Run with writers stopped. The rotation scanner sees final columns only. A pending
/// restore could otherwise move an old-key field into a final column after rotation.
pub async fn lock_empty_staging(pool: &DbPool) -> DomainResult<Transaction<'static, Postgres>> {
    let failed = |error| DomainError::internal("database.reseal.check.failed", error);
    let mut transaction = pool.begin().await.map_err(failed)?;
    // Keep INSERT, UPDATE and DELETE out until the scanner has finished. Fail promptly
    // if another operation is still staging rows or finalizing a restore.
    sqlx::query("LOCK TABLE public.opening_records IN SHARE ROW EXCLUSIVE MODE NOWAIT")
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
    let pending: bool = sqlx::query_scalar("SELECT EXISTS (SELECT FROM public.opening_records)")
        .fetch_one(&mut *transaction)
        .await
        .map_err(failed)?;
    if pending {
        return Err(DomainError::internal(
            "database.reseal.restore-pending",
            "Complete or cancel pending account restores before rotating keys.",
        ));
    }
    Ok(transaction)
}

/// The optional vector tables can be present even in a build without search. Check
/// the catalog directly so a role without schema access cannot mistake it for absence.
pub async fn vectors_for_rotation(pool: &DbPool) -> DomainResult<bool> {
    let failed = |error| DomainError::internal("database.reseal.vectors.failed", error);
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM pg_catalog.pg_namespace WHERE nspname = 'vectors')",
    )
    .fetch_one(pool)
    .await
    .map_err(failed)?;
    if present {
        // Require both layouts and read access before rewriting any other values.
        sqlx::query(
            "SELECT id, user_id, embedding_sealed FROM ONLY vectors.chunks WHERE false \
             UNION ALL SELECT note_id, user_id, embedding_sealed FROM ONLY vectors.notes WHERE false",
        )
        .execute(pool)
        .await
        .map_err(failed)?;
    }
    Ok(present)
}

/// Parses `ENVIRONMENT` and `LOG_LEVEL` and installs the logger for a one-shot binary.
pub fn start(env: &Env) -> Result<Environment, BoxError> {
    let mut parser = EnvParser::new(env);
    let environment = parser.parse::<Environment>("ENVIRONMENT");
    let level = parser.parse_or("LOG_LEVEL", LogLevel::Info);
    parser.finish("database.env.invalid")?;
    copilot_logger::init(LoggerOptions { environment, level })?;
    Ok(environment)
}
