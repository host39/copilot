//! Plugins and where they come from.

use chrono::{DateTime, Utc};
use copilot_core::{
    Catalog, DomainError, DomainResult, Listed, Module, Plugin, PluginId, PluginSource,
    PluginSourceId, ProjectPlugin, Repository, ToolServerId, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::values::text;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct SourceRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub kind: String,
    pub url: String,
    pub revision: Option<String>,
    pub name: String,
    pub error: Option<String>,
    pub catalogs: Value,
}

impl TryFrom<SourceRow> for PluginSource {
    type Error = DomainError;

    fn try_from(row: SourceRow) -> DomainResult<Self> {
        let catalogs = row.catalogs.as_array().into_iter().flatten();
        Ok(Self {
            id: PluginSourceId::new(row.id),
            user_id: UserId::new(row.user_id),
            kind: text(&row.kind, "database.plugin-sources.kind.invalid")?,
            repository: Repository {
                url: row.url,
                revision: row.revision,
            },
            name: row.name,
            catalogs: catalogs
                .map(Catalog::from_json)
                .collect::<DomainResult<_>>()?,
            error: row.error,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct PluginRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub tool_server_id: Option<Uuid>,
    pub enabled: bool,
    pub kind: String,
    pub url: String,
    pub revision: Option<String>,
    pub key: String,
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub location: String,
    pub content: String,
    pub module: Option<String>,
    pub choice: Option<bool>,
}

impl TryFrom<PluginRow> for ProjectPlugin {
    type Error = DomainError;

    fn try_from(row: PluginRow) -> DomainResult<Self> {
        Ok(Self {
            plugin: Plugin {
                id: PluginId::new(row.id),
                user_id: UserId::new(row.user_id),
                repository: Repository {
                    url: row.url,
                    revision: row.revision,
                },
                listed: Listed {
                    key: row.key,
                    kind: text(&row.kind, "database.plugins.kind.invalid")?,
                    name: row.name,
                    description: row.description,
                    version: row.version,
                    location: row.location,
                    module: row.module.as_deref().map(Module::from_text).transpose()?,
                },
                content: row.content,
                tool_server_id: row.tool_server_id.map(ToolServerId::new),
                enabled: row.enabled,
                created_at: row.created_at,
                updated_at: row.updated_at,
            },
            choice: row.choice,
        })
    }
}

impl From<&PluginSource> for SourceRow {
    fn from(source: &PluginSource) -> Self {
        Self {
            created_at: source.created_at,
            updated_at: source.updated_at,
            id: source.id.uuid(),
            user_id: source.user_id.uuid(),
            kind: source.kind.as_str().to_owned(),
            url: source.repository.url.clone(),
            revision: source.repository.revision.clone(),
            name: source.name.clone(),
            error: source.error.clone(),
            catalogs: Value::Array(source.catalogs.iter().map(Catalog::to_json).collect()),
        }
    }
}

impl From<&Plugin> for PluginRow {
    fn from(plugin: &Plugin) -> Self {
        let listed = plugin.listed.clone();
        Self {
            created_at: plugin.created_at,
            updated_at: plugin.updated_at,
            id: plugin.id.uuid(),
            user_id: plugin.user_id.uuid(),
            tool_server_id: plugin.tool_server_id.map(ToolServerId::uuid),
            enabled: plugin.enabled,
            kind: listed.kind.as_str().to_owned(),
            url: plugin.repository.url.clone(),
            revision: plugin.repository.revision.clone(),
            key: listed.key,
            name: listed.name,
            description: listed.description,
            version: listed.version,
            location: listed.location,
            content: plugin.content.clone(),
            module: listed.module.map(|module| module.to_json().to_string()),
            choice: None,
        }
    }
}
