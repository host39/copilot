//! `/notes`: what mattered in older messages, written when they are folded into a chat's summary.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct NoteResponse {
    pub id: Uuid,
    pub chat_id: Uuid,
    pub chat_title: String,
    /// The persona of the chat.
    pub persona_id: Uuid,
    /// The chat was closed and is gone; only its notes are left, so there is nothing to open.
    pub chat_ended: bool,
    /// When the first and the last message it covers were written.
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub content: String,
    pub created_at: DateTime<Utc>,
    /// When the user last corrected it; `null` while it reads as the model wrote it.
    pub corrected_at: Option<DateTime<Utc>>,
}

/// Query of `GET /notes`, newest first, one [`crate::PageResponse`] at a time; the filters
/// combine.
#[derive(Clone, Debug, Default, Deserialize, Eq, IntoParams, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct NoteListQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<Uuid>,
    /// Text the note contains, in any case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// The `next` of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// `PATCH /notes/{id}`: the user's words instead of the model's.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UpdateNoteRequest {
    /// At most 8,000 characters.
    pub content: String,
}
