//! Stored values, and the errors for those this version cannot read.

use copilot_core::{DomainError, DomainResult};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::RecordError;

/// Maps a stored record this version cannot read to an internal error naming the column
/// (`database.<table>.<column>.invalid`).
pub fn invalid(key: &'static str) -> impl FnOnce(RecordError) -> DomainError {
    move |error| DomainError::internal(key, error)
}

/// Reads a JSON column into a record, or the internal error `key`.
pub fn record<T: DeserializeOwned>(value: Value, key: &'static str) -> DomainResult<T> {
    serde_json::from_value(value).map_err(|error| DomainError::internal(key, error))
}

/// A record as JSON. Records have string keys only, so this cannot fail.
pub(crate) fn json(record: impl Serialize) -> Value {
    serde_json::to_value(record).unwrap_or_default()
}

/// A stored text enum (`text_enum` spelling), or the internal error `key`.
pub fn text<T: std::str::FromStr>(value: &str, key: &'static str) -> DomainResult<T> {
    value
        .parse()
        .map_err(|_| DomainError::internal(key, RecordError::Value(value.to_owned())))
}

/// An `integer` column value. Core keeps token limits at most `i32::MAX`.
pub fn int(value: Option<u32>) -> Option<i32> {
    value.map(|value| i32::try_from(value).unwrap_or(i32::MAX))
}

/// A stored `integer` that core reads as unsigned (`CHECK (... >= 0)` holds it).
pub fn uint(value: Option<i32>) -> Option<u32> {
    value.and_then(|value| u32::try_from(value).ok())
}

/// A `bigint` column value.
pub fn long(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    #[test]
    fn unreadable_values_name_the_column_and_the_value() {
        let error = text::<copilot_core::Role>("robot", "database.messages.role.invalid")
            .expect_err("unknown role");
        assert_eq!(error.to_string(), "database.messages.role.invalid");
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("database.records.value.invalid robot")
        );
    }

    #[test]
    fn integer_columns_stay_in_range() {
        assert_eq!(int(Some(u32::MAX)), Some(i32::MAX));
        assert_eq!(int(Some(8_000)), Some(8_000));
        assert_eq!(uint(Some(-1)), None);
        assert_eq!(uint(Some(128_000)), Some(128_000));
    }
}
