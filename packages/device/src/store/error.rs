use copilot_core::DomainError;

use crate::error::place;

pub type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    File(#[from] std::io::Error),
    #[error("device.store.json.invalid {0}")]
    Json(String),
    /// A value that does not fit its column.
    #[error("device.store.value.invalid {0}")]
    Value(String),
    #[error(transparent)]
    Domain(#[from] DomainError),
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(place(&error))
    }
}

impl StoreError {
    /// What the services get: `key` names the operation that failed.
    pub(crate) fn domain(self, key: &'static str) -> DomainError {
        match self {
            Self::Domain(error) => error,
            error => DomainError::internal(key, error),
        }
    }
}
