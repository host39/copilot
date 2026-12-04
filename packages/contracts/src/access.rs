//! Sharing: administrators share provider connections and tool servers with everyone or with
//! selected users (`/providers/{id}/access`, `/tool-servers/{id}/access`, `/users/{id}/access`),
//! and what users see of the items shared with them (`/shared/*`). A shared item's secrets and
//! addresses never reach the users it is shared with.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::provider::{Preset, ProviderKind};
use crate::shared::KeyState;
use crate::tool::{AuthMode, SignInState, ToolMode, Transport};

/// Who may use a shared item: every account, now and later, or the users granted it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    Everyone,
    Selected,
}

/// How the caller relates to an item whose settings they see: their own, or another
/// administrator's shared item (every administrator manages every shared item).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Owner,
    Admin,
}

/// Where the bearer token and headers of a shared tool server come from: each user enters their
/// own (the default), or the server's own are sent for every user. OAuth sign-ins of a shared
/// server are always each user's own.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum CredentialMode {
    PerUser,
    Shared,
}

/// How a connection is shared (`ProviderResponse.shared`).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderSharing {
    pub audience: Audience,
}

/// How a tool server is shared (`ToolServerResponse.shared`).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ToolServerSharing {
    pub audience: Audience,
    pub credentials: CredentialMode,
}

/// A model of a connection shared with the caller.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SharedModel {
    pub id: Uuid,
    pub display_name: String,
}

/// `GET /shared/providers`: a connection another user shared with the caller, as they see it:
/// its name, type, and the enabled models granted to them. Never its address, key, headers, or
/// tags.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SharedProviderResponse {
    pub id: Uuid,
    pub name: String,
    pub kind: ProviderKind,
    pub preset: Preset,
    pub models: Vec<SharedModel>,
}

/// A tool of a tool server shared with the caller, with the mode its administrators chose.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SharedTool {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub mode: ToolMode,
}

/// `GET /shared/tool-servers`: a tool server another user shared with the caller, as they see
/// it: its name, tools, and the caller's own credentials and sign-in. Never its address,
/// program, headers, or anyone else's credentials.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SharedToolServerResponse {
    pub id: Uuid,
    pub name: String,
    /// The prefix of the server's tool names sent to models (`{slug}__{tool}`).
    pub slug: String,
    pub transport: Transport,
    pub auth_mode: AuthMode,
    pub credentials: CredentialMode,
    pub enabled: bool,
    /// The tools of the server's last listing; empty until an administrator tests it.
    pub tools: Vec<SharedTool>,
    /// The caller's own bearer token and headers (`PUT /shared/tool-servers/{id}/credentials`)
    /// when they enter their own (`authMode` `headers` with `credentials` `per_user`); `null`
    /// otherwise.
    pub own_credentials: Option<KeyState>,
    /// The caller's own sign-in of an `oauth` server; `null` in the other modes.
    pub sign_in: Option<SignInState>,
    /// When the caller's own access token expires, when known.
    pub sign_in_expires_at: Option<DateTime<Utc>>,
}

/// The models of a connection one user is granted.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ModelGrant {
    pub user_id: Uuid,
    pub model_ids: Vec<Uuid>,
}

/// `GET /providers/{id}/access` (administrators): who may use the connection.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderAccessResponse {
    /// `null` while the connection is not shared.
    pub audience: Option<Audience>,
    /// With `selected`: who may use which of its models. Kept, but unused, with `everyone`.
    pub grants: Vec<ModelGrant>,
}

/// `PUT /providers/{id}/access` (administrators): shares the connection, changes its grants, or
/// stops sharing it (`audience` `null`, which removes its models from every other user's chats,
/// projects, and schedules, as deleting it would).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ProviderAccessRequest {
    pub audience: Option<Audience>,
    /// Replaces every grant of the connection's models; only with `selected`.
    #[serde(default)]
    pub grants: Vec<ModelGrant>,
}

/// `GET /tool-servers/{id}/access` (administrators): who may use the tool server.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ToolServerAccessResponse {
    /// `null` while the server is not shared.
    pub audience: Option<Audience>,
    pub credentials: CredentialMode,
    /// With `selected`: the users granted it.
    pub user_ids: Vec<Uuid>,
}

/// `PUT /tool-servers/{id}/access` (administrators): shares the server, changes its grants or
/// where its bearer token and headers come from, or stops sharing it (`audience` `null`). Sharing
/// ends the server's own OAuth sign-in (each user signs in), and `per_user` clears its own bearer
/// token and headers.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ToolServerAccessRequest {
    pub audience: Option<Audience>,
    pub credentials: CredentialMode,
    /// The users granted it; only with `selected`.
    #[serde(default)]
    pub user_ids: Vec<Uuid>,
}

/// `GET /users/{id}/access` (administrators): what one user is granted of the items shared with
/// selected users.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UserAccessResponse {
    pub model_ids: Vec<Uuid>,
    pub tool_server_ids: Vec<Uuid>,
}

/// `PUT /users/{id}/access` (administrators): replaces what the user is granted. Only models of
/// shared connections and shared tool servers.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct UserAccessRequest {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_ids: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_server_ids: Vec<Uuid>,
}
