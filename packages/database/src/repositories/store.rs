//! The database adapter's store and the helpers every repository module shares (error keys and
//! `jsonb` records).

use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use copilot_core::{Clock, DomainError, SecretCipher};
use serde::Serialize;
use sqlx::types::Json;

use crate::types::DbPool;

/// Every repository port of `copilot-core` on one Postgres pool. Cheap to clone (the pool is a
/// handle). Timestamps a repository sets itself (`created_at`, `updated_at` of rows no entity
/// carries) come from `clock`, the same `Clock` the services use.
#[derive(Clone)]
pub struct PgStore {
    pool: DbPool,
    clock: Arc<dyn Clock>,
    pub(super) cipher: Arc<dyn SecretCipher>,
}

impl PgStore {
    pub fn new(pool: DbPool, clock: Arc<dyn Clock>, cipher: Arc<dyn SecretCipher>) -> Self {
        Self {
            pool,
            clock,
            cipher,
        }
    }

    pub fn pool(&self) -> &DbPool {
        &self.pool
    }

    /// The current time from the injected `Clock`.
    pub(crate) fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }
}

impl fmt::Debug for PgStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PgStore")
            .field("pool", &self.pool)
            .finish_non_exhaustive()
    }
}

/// Maps a driver error to an internal error with the dotted key of the failed operation
/// (`database.<table>.<operation>.failed`).
pub(crate) fn failed(key: &'static str) -> impl FnOnce(sqlx::Error) -> DomainError {
    move |error| DomainError::internal(key, error)
}

/// A `jsonb` value for a record.
pub(crate) fn json<T: Serialize>(record: T) -> Json<T> {
    Json(record)
}
