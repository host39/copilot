//! `/retention`: what the caller wants removed after a time or above a size.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// `PUT /retention` and `POST /retention/preview`. `null` turns a rule off, and all are off until
/// the first change.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RetentionRules {
    /// Removes chats that were not used for this many days, with their files.
    #[schema(minimum = 30, maximum = 3650)]
    pub chat_days: Option<u32>,
    /// Removes messages this many days old that a summary covers.
    #[schema(minimum = 30, maximum = 3650)]
    pub message_days: Option<u32>,
    /// Removes the chats unused for longest until the rest takes no more than this.
    #[schema(minimum = 10, maximum = 1_000_000)]
    pub limit_mb: Option<u32>,
}

/// `GET` and `PUT /retention`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RetentionResponse {
    pub rules: RetentionRules,
    /// Nothing is removed before. `null` while every rule is off.
    pub starts_at: Option<DateTime<Utc>>,
    pub last_run: Option<RetentionRun>,
}

/// What a run removed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RetentionRun {
    pub at: DateTime<Utc>,
    pub chats: u32,
    /// Those of chats that stay.
    pub messages: u32,
}

/// `POST /retention/preview`: what the rules would remove now.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RetentionPreviewResponse {
    pub chats: u32,
    /// Those of chats that stay.
    pub messages: u32,
    /// The size of all chats with their files.
    #[cfg_attr(test, ts(type = "number"))]
    pub used_bytes: u64,
}
