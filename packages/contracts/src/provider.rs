//! `/providers`: the connections of the providers file, as administrators see them. API keys and
//! custom header values never come out; responses say whether there is a key and name the headers.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::access::Audience;

/// The wire protocol of a connection.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// OpenAI-compatible: Chat Completions or the Responses API ([`ProviderApi`]).
    OpenAi,
    /// Messages API, `POST {base}/v1/messages`.
    Anthropic,
}

/// Defaults for a connection: base URL, dialect, and capability rules. `anthropic` and `custom`
/// fit the `anthropic` kind; every preset except `anthropic` fits the `openai` kind.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    OpenAi,
    Anthropic,
    Gemini,
    OpenRouter,
    Ollama,
    /// Any other compatible server or gateway.
    Custom,
}

/// Which OpenAI API the answers of an `openai` connection use. The model list is
/// `GET {base}/models` with either.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum ProviderApi {
    /// `POST {base}/chat/completions`.
    ChatCompletions,
    /// `POST {base}/responses` with `store: false`. Only the `openai` and `custom` presets.
    Responses,
}

/// How the last read of a provider's model list went.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub checked_at: DateTime<Utc>,
    /// What went wrong; `null` when it worked.
    pub error: Option<String>,
}

/// A model of a connection, whether or not the caller may use it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderModel {
    pub id: Uuid,
    /// The provider's model id.
    pub remote_id: String,
    pub display_name: String,
    /// `false` once the connection no longer offers it.
    pub available: bool,
}

/// `GET /providers` (administrators): a connection of the providers file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderResponse {
    pub id: Uuid,
    /// Its `id` in the file.
    pub key: String,
    pub name: String,
    pub kind: ProviderKind,
    pub preset: Preset,
    /// `null` for `anthropic` connections.
    pub api: Option<ProviderApi>,
    pub base_url: String,
    pub has_api_key: bool,
    /// The names of the custom headers sent with every request.
    pub header_names: Vec<String>,
    /// Default LiteLLM tags, sent as `x-litellm-tags` with every answer of a chat whose `tags`
    /// are `null`.
    pub tags: Vec<String>,
    /// `selected`: only the users granted its models (`/providers/{id}/access`), administrators
    /// included.
    pub audience: Audience,
    /// `null` until its model list was read once since the server started.
    pub status: Option<ProviderStatus>,
    /// By display name.
    pub models: Vec<ProviderModel>,
}
