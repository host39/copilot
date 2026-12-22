use copilot_core::DomainError;

pub type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A value that does not fit its column.
    #[error("device.store.value.invalid {0}")]
    Value(String),
    #[error(transparent)]
    Domain(#[from] DomainError),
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
