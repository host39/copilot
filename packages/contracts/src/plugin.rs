//! `/plugin-sources`, `/plugins`, and `/personas/{id}/plugins`: marketplaces, and the skills,
//! rules, workflows, and tool servers a user installs from them. Served while the server has the
//! `plugins` feature on (`GET /capabilities`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::tool::ServerTool;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum PluginType {
    /// Instructions for a kind of task, which the model reads when the task comes up.
    Skill,
    /// Instructions that always apply.
    Rule,
    /// Steps the model follows in order.
    Workflow,
    /// A remote tool server.
    Mcp,
    /// A tool server that runs on the user's devices.
    Wasm,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum PluginSourceKind {
    /// A JSON file that lists repositories.
    Marketplace,
    /// One repository, with `copilot-plugins.json` at its root.
    Repository,
}

/// Where a repository's files are.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct PluginRef {
    /// `https://github.com/<owner>/<name>`, or an HTTPS folder of any host.
    pub url: String,
    /// A branch, tag, or commit of a GitHub repository; its default branch without one.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// What a `wasm` plugin runs on the user's devices, and what it may do there.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginModule {
    /// The file's SHA-256 in lowercase hex. A device checks it each time it loads the file.
    pub sha256: String,
    /// The file's size in bytes.
    pub size: u32,
    /// The HTTPS origins it may call.
    pub hosts: Vec<String>,
    /// What to ask the user for when its app is self-hosted, such as "The address of your
    /// Taskies". The device keeps the answer and never sends it to the server.
    pub address: Option<String>,
    /// What else to ask the user for. The device keeps the answers and never sends them to the
    /// server.
    pub secrets: Vec<PluginSecret>,
    pub tools: Vec<ServerTool>,
}

/// A secret a `wasm` plugin asks the user for, such as an access token.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginSecret {
    /// The name the plugin reads it by.
    pub name: String,
    pub label: String,
    /// The plugin does without it, or uses it once and deletes it.
    pub optional: bool,
}

/// One plugin as its repository describes it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginListing {
    /// Names the plugin within its repository.
    pub key: String,
    #[serde(rename = "type")]
    pub kind: PluginType,
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    /// The path of its file in the repository, or the URL of an MCP server.
    pub location: String,
    /// Set for a `wasm` plugin, except in the catalogs of a source: review it to see this.
    pub module: Option<PluginModule>,
}

/// The plugins of one repository.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalog {
    pub repository: PluginRef,
    pub name: String,
    pub plugins: Vec<PluginListing>,
    /// Why the repository, or some of its plugins, cannot be used.
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginSourceResponse {
    pub id: Uuid,
    pub kind: PluginSourceKind,
    /// The link the user added.
    pub link: PluginRef,
    pub name: String,
    pub catalogs: Vec<PluginCatalog>,
    /// What was wrong with the link's own file at the last refresh.
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    /// The last refresh.
    pub updated_at: DateTime<Utc>,
}

/// `POST /plugin-sources`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct NewPluginSourceRequest {
    pub kind: PluginSourceKind,
    pub link: PluginRef,
    /// The name in the file without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `PATCH /plugin-sources/{id}`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UpdatePluginSourceRequest {
    pub name: String,
}

/// One plugin of a source: `POST /plugins/review`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ReviewPluginRequest {
    pub source_id: Uuid,
    pub repository: PluginRef,
    pub key: String,
}

/// What the user approves: everything of the plugin that reaches a model, and what it runs.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginReviewResponse {
    pub repository: PluginRef,
    pub plugin: PluginListing,
    /// The full text, or the URL of the MCP server. Empty for a `wasm` plugin, which
    /// `plugin.module` describes.
    pub content: String,
    /// Names exactly this content and module. Installing or upgrading needs it back.
    pub digest: String,
}

/// `POST /plugins`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct InstallPluginRequest {
    pub source_id: Uuid,
    pub repository: PluginRef,
    pub key: String,
    /// From the review. Anything else is refused (`PLUGIN_CHANGED`).
    pub digest: String,
}

/// An installed plugin, without its text.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginSummary {
    pub id: Uuid,
    pub repository: PluginRef,
    pub plugin: PluginListing,
    /// The tool server made from an `mcp` or a `wasm` plugin.
    pub tool_server_id: Option<Uuid>,
    /// Whether it applies where a persona does not choose. Always `true` for an `mcp`
    /// or a `wasm` plugin, which has a tool server's switches.
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// `GET /plugins/{id}`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PluginResponse {
    pub plugin: PluginSummary,
    pub content: String,
    /// An upgrade review with another digest has something new.
    pub digest: String,
}

/// `PATCH /plugins/{id}`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UpdatePluginRequest {
    pub enabled: bool,
}

/// `POST /plugins/{id}/upgrade`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UpgradePluginRequest {
    /// From `GET /plugins/{id}/upgrade`.
    pub digest: String,
}

/// An installed plugin in one persona.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PersonaPluginResponse {
    pub plugin: PluginSummary,
    /// The persona's own choice; `null` follows the plugin.
    pub choice: Option<bool>,
    /// Whether it applies to the persona's chats.
    pub enabled: bool,
}

/// `PUT /personas/{id}/plugins/{pluginId}`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PersonaPluginRequest {
    /// `null` follows the plugin again.
    pub choice: Option<bool>,
}
