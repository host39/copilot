//! `/providers`: model provider connections. API keys and custom header values go in and never
//! come out; responses say whether they are stored, and name the headers.

use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::access::{Access, ProviderSharing};
use crate::shared::{KeyState, redacted};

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

/// A provider connection (list items, and the base of [`ProviderDetailsResponse`]).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderResponse {
    pub id: Uuid,
    pub kind: ProviderKind,
    pub preset: Preset,
    /// `null` for `anthropic` connections.
    pub api: Option<ProviderApi>,
    pub name: String,
    pub base_url: String,
    pub enabled: bool,
    /// Lists report `set` or `missing` without opening the key; `GET /providers/{id}` reports
    /// `unreadable` when it was sealed with another `SECRET_KEY`.
    pub key: KeyState,
    /// The names of the custom headers sent with every request; their values never come out.
    /// Empty when there are none or they no longer open.
    pub header_names: Vec<String>,
    /// Whether custom headers are stored, like `key`.
    pub headers: KeyState,
    /// Default LiteLLM tags, sent as `x-litellm-tags` with every answer of a chat whose `tags`
    /// are `null`. Empty when there are none.
    pub tags: Vec<String>,
    /// How it is shared; `null` while it is the owner's personal connection.
    pub shared: Option<ProviderSharing>,
    /// The caller's own connection, or (for administrators) another administrator's shared one.
    pub access: Access,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What deleting a connection would affect: the chats, projects, and schedules that use one of
/// its models. Schedules among them are turned off ("Model removed").
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    pub chats: u64,
    pub projects: u64,
    pub schedules: u64,
}

/// `GET /providers/{id}`: the connection plus `usage`, for the delete confirmation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderDetailsResponse {
    #[serde(flatten)]
    pub provider: ProviderResponse,
    pub usage: ProviderUsage,
}

/// `POST /providers`.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct CreateProviderRequest {
    pub kind: ProviderKind,
    pub preset: Preset,
    /// `openai` connections only. Default: `responses` for the `openai` preset; for the `custom`
    /// preset, what the server has (`POST {base}/responses` with an empty body is asked first:
    /// `responses` when it validates the body, else `chat_completions`); `chat_completions` for
    /// the others. `responses` fits the `openai` and `custom` presets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<ProviderApi>,
    pub name: String,
    /// Default: the preset's base URL (`custom` needs one). `https`, or `http` for a private host
    /// the server allows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Sealed at rest and never returned. Blank or absent means no key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Custom headers sent with every request, sealed at rest; only their names come back. The
    /// headers Copilot sets itself (`Authorization`, `x-api-key`, `x-goog-api-key`,
    /// `anthropic-version`, `Content-Type`, `Accept`, `Host`, and the like) are refused. Absent
    /// or `{}` means none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<BTreeMap<String, String>>,
    /// Default LiteLLM tags (1 to 64 ASCII letters, digits, `-`, `_`, `.`, `:`, or `/` each,
    /// at most 16, repeats dropped). Absent or `[]` means none. A custom `x-litellm-tags` header
    /// is refused: tags are set here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

impl fmt::Debug for CreateProviderRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CreateProviderRequest")
            .field("kind", &self.kind)
            .field("preset", &self.preset)
            .field("api", &self.api)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &redacted(self.api_key.as_ref()))
            .field(
                "headers",
                &self
                    .headers
                    .as_ref()
                    .map(|headers| headers.keys().collect::<Vec<_>>()),
            )
            .field("tags", &self.tags)
            .finish()
    }
}

/// `PATCH /providers/{id}`: only the given fields change. A base URL with another origin
/// (scheme, host, or port) clears the stored key and custom headers unless `apiKey` or
/// `headers` comes with it.
#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct UpdateProviderRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Switches the API of an `openai` connection (`responses` on the `openai` and `custom`
    /// presets only). Stored answers rebuild from their parts on the other API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<ProviderApi>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// A new key; an empty string clears the stored one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Replaces every custom header (values are never shown, so the client sends them all);
    /// `{}` removes them, and an absent field keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<BTreeMap<String, String>>,
    /// Replaces the default LiteLLM tags; `[]` removes them, and an absent field keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl fmt::Debug for UpdateProviderRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UpdateProviderRequest")
            .field("name", &self.name)
            .field("api", &self.api)
            .field("base_url", &self.base_url)
            .field("api_key", &redacted(self.api_key.as_ref()))
            .field(
                "headers",
                &self
                    .headers
                    .as_ref()
                    .map(|headers| headers.keys().collect::<Vec<_>>()),
            )
            .field("tags", &self.tags)
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// `POST /providers/{id}/detect-api`: the connection on the API its server was found to have.
/// Only `openai` connections of the `custom` preset are asked.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DetectApiResponse {
    #[serde(flatten)]
    pub provider: ProviderResponse,
    /// `false` when the server's answer did not tell (unreachable, credentials rejected, an
    /// error): the connection then uses `chat_completions`.
    pub detected: bool,
}

/// `POST /providers/{id}/refresh`: what listing the provider's models changed. A refresh never
/// deletes a model; one the provider stopped listing becomes unavailable.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RefreshResponse {
    /// New models.
    pub added: u32,
    /// Known models the provider still lists.
    pub updated: u32,
    /// Known models the provider no longer lists.
    pub unavailable: u32,
    /// New models enabled automatically (when the provider lists 20 or fewer).
    pub enabled: u32,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn provider() -> ProviderResponse {
        let at = Utc.with_ymd_and_hms(2026, 11, 26, 12, 0, 0).unwrap();
        ProviderResponse {
            id: Uuid::nil(),
            kind: ProviderKind::OpenAi,
            preset: Preset::OpenRouter,
            api: Some(ProviderApi::ChatCompletions),
            name: "OpenRouter".to_owned(),
            base_url: "https://openrouter.ai/api/v1".to_owned(),
            enabled: true,
            key: KeyState::Set,
            header_names: vec!["CF-Access-Client-Id".to_owned()],
            headers: KeyState::Set,
            tags: vec!["team".to_owned()],
            shared: None,
            access: Access::Owner,
            created_at: at,
            updated_at: at,
        }
    }

    #[test]
    fn details_flatten_the_provider_beside_usage() {
        let details = ProviderDetailsResponse {
            provider: provider(),
            usage: ProviderUsage {
                chats: 3,
                projects: 1,
                schedules: 0,
            },
        };
        assert_eq!(
            serde_json::to_value(&details).expect("serializes"),
            serde_json::json!({
                "id": "00000000-0000-0000-0000-000000000000",
                "kind": "openai",
                "preset": "openrouter",
                "api": "chat_completions",
                "name": "OpenRouter",
                "baseUrl": "https://openrouter.ai/api/v1",
                "enabled": true,
                "key": "set",
                "headerNames": ["CF-Access-Client-Id"],
                "headers": "set",
                "tags": ["team"],
                "shared": null,
                "access": "owner",
                "createdAt": "2026-11-26T12:00:00Z",
                "updatedAt": "2026-11-26T12:00:00Z",
                "usage": { "chats": 3, "projects": 1, "schedules": 0 },
            })
        );
        let read: ProviderDetailsResponse =
            serde_json::from_value(serde_json::to_value(&details).expect("serializes"))
                .expect("round trip");
        assert_eq!(read, details);
    }

    #[test]
    fn create_reads_camel_case_and_optional_fields() {
        let request: CreateProviderRequest = serde_json::from_value(serde_json::json!({
            "kind": "anthropic",
            "preset": "anthropic",
            "name": "Claude",
            "apiKey": "sk-ant-secret",
        }))
        .expect("valid body");
        assert_eq!(request.kind, ProviderKind::Anthropic);
        assert_eq!(request.api, None);
        assert_eq!(request.base_url, None);
        assert_eq!(request.api_key.as_deref(), Some("sk-ant-secret"));
        assert_eq!(request.headers, None);
    }

    #[test]
    fn patch_headers_keep_replace_or_clear() {
        let keep: UpdateProviderRequest =
            serde_json::from_value(serde_json::json!({ "name": "Gateway" })).expect("valid body");
        assert_eq!(keep.headers, None);
        let clear: UpdateProviderRequest =
            serde_json::from_value(serde_json::json!({ "headers": {} })).expect("valid body");
        assert_eq!(clear.headers, Some(BTreeMap::new()));
        let replace: UpdateProviderRequest = serde_json::from_value(serde_json::json!({
            "headers": { "CF-Access-Client-Id": "id" },
        }))
        .expect("valid body");
        assert_eq!(
            replace.headers.expect("headers")["CF-Access-Client-Id"],
            "id"
        );
    }

    #[test]
    fn names_the_openai_apis_in_snake_case() {
        let request: CreateProviderRequest = serde_json::from_value(serde_json::json!({
            "kind": "openai",
            "preset": "custom",
            "api": "responses",
            "name": "Gateway",
        }))
        .expect("valid body");
        assert_eq!(request.api, Some(ProviderApi::Responses));
        assert_eq!(
            serde_json::to_value(ProviderApi::ChatCompletions).expect("serializes"),
            "chat_completions"
        );
        let claude = ProviderResponse {
            kind: ProviderKind::Anthropic,
            api: None,
            ..provider()
        };
        assert_eq!(
            serde_json::to_value(&claude).expect("serializes")["api"],
            serde_json::Value::Null,
            "anthropic connections report no API"
        );
    }

    #[test]
    fn debug_hides_api_keys() {
        let create = CreateProviderRequest {
            kind: ProviderKind::OpenAi,
            preset: Preset::OpenAi,
            api: None,
            name: "OpenAI".to_owned(),
            base_url: None,
            api_key: Some("sk-secret".to_owned()),
            headers: Some(BTreeMap::from([(
                "X-Access".to_owned(),
                "header-secret".to_owned(),
            )])),
            tags: None,
        };
        let update = UpdateProviderRequest {
            api_key: Some("sk-secret".to_owned()),
            headers: Some(BTreeMap::from([(
                "X-Access".to_owned(),
                "header-secret".to_owned(),
            )])),
            ..UpdateProviderRequest::default()
        };
        let printed = format!("{create:?} {update:?}");
        assert!(!printed.contains("sk-secret"), "{printed}");
        assert!(!printed.contains("header-secret"), "{printed}");
        assert!(printed.contains("***"), "{printed}");
        assert!(printed.contains("X-Access"), "{printed}");
    }

    #[test]
    fn empty_patch_serializes_empty() {
        assert_eq!(
            serde_json::to_value(UpdateProviderRequest::default()).expect("serializes"),
            serde_json::json!({})
        );
    }
}
