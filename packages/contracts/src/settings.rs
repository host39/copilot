//! `/settings`: the caller's own settings. Account, password, and devices are rsauth's
//! `/auth/*` routes.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// `GET` and `PATCH /settings`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SettingsResponse {
    /// Personal instructions, sent with every chat. Empty until the first change.
    pub instructions: String,
    /// The most of a chat's messages that a request carries, in estimated tokens, without
    /// attached files. Earlier messages are summarized. 50,000 until the first change.
    pub message_tokens: u32,
    /// Whether chats use the user's memories. On until the first change.
    pub memories: bool,
    /// Whether models may propose memories, which wait for the user. Off until the first change.
    pub propose_memories: bool,
    /// Whether models may search the chat's files and the chats it may read. Off until the
    /// first change.
    pub search: bool,
    /// Whether Copilot reads the text of the user's PDFs, for search and for models that take
    /// none. Off until the first change.
    pub documents: bool,
    /// Whether models may hand work to the user's specialists. Off until the first change.
    pub specialists: bool,
    /// Whether installed plugins apply.
    pub plugins: bool,
    /// Whether models may read the numbers of `GET /statistics`. Off until the first change.
    pub statistics: bool,
}

/// `PATCH /settings`: only the given fields change.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsRequest {
    /// Surrounding whitespace is trimmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// 10,000 to 1,000,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memories: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propose_memories: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specialists: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statistics: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_patch_changes_nothing() {
        let request: UpdateSettingsRequest =
            serde_json::from_value(serde_json::json!({})).expect("valid body");
        assert_eq!(request, UpdateSettingsRequest::default());
    }
}
