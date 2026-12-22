//! `PluginRepository` on Postgres (`plugin_sources`, `plugins`, `project_plugins`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    Catalog, DomainResult, Listed, Plugin, PluginId, PluginRepository, PluginSource,
    PluginSourceId, ProjectId, ProjectPlugin, Repository, ToolServerId, UserId,
};
use serde_json::Value;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed, text};

#[derive(sqlx::FromRow)]
struct SourceRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    id: Uuid,
    user_id: Uuid,
    kind: String,
    url: String,
    revision: Option<String>,
    name: String,
    error: Option<String>,
    catalogs: Value,
}

impl TryFrom<SourceRow> for PluginSource {
    type Error = copilot_core::DomainError;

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

#[derive(sqlx::FromRow)]
struct PluginRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    id: Uuid,
    user_id: Uuid,
    tool_server_id: Option<Uuid>,
    enabled: bool,
    kind: String,
    url: String,
    revision: Option<String>,
    key: String,
    name: String,
    description: String,
    version: Option<String>,
    location: String,
    content: String,
    choice: Option<bool>,
}

impl TryFrom<PluginRow> for ProjectPlugin {
    type Error = copilot_core::DomainError;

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

#[async_trait]
impl PluginRepository for PgStore {
    async fn sources(&self, user: UserId) -> DomainResult<Vec<PluginSource>> {
        let rows: Vec<SourceRow> = sqlx::query_as(
            "SELECT created_at, updated_at, id, user_id, kind, url, revision, name, error, \
             catalogs FROM plugin_sources WHERE user_id = $1 ORDER BY id",
        )
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.plugin-sources.list.failed"))?;
        rows.into_iter().map(PluginSource::try_from).collect()
    }

    async fn save_source(&self, source: &PluginSource) -> DomainResult<()> {
        let catalogs: Vec<Value> = source.catalogs.iter().map(Catalog::to_json).collect();
        sqlx::query(
            "INSERT INTO plugin_sources (created_at, updated_at, id, user_id, kind, url, \
             revision, name, error, catalogs) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             name = EXCLUDED.name, error = EXCLUDED.error, catalogs = EXCLUDED.catalogs \
             WHERE plugin_sources.user_id = EXCLUDED.user_id",
        )
        .bind(source.created_at)
        .bind(source.updated_at)
        .bind(source.id.uuid())
        .bind(source.user_id.uuid())
        .bind(source.kind.as_str())
        .bind(&source.repository.url)
        .bind(&source.repository.revision)
        .bind(&source.name)
        .bind(&source.error)
        .bind(Value::Array(catalogs))
        .execute(self.pool())
        .await
        .map_err(failed("database.plugin-sources.save.failed"))?;
        Ok(())
    }

    async fn delete_source(&self, user: UserId, id: PluginSourceId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM plugin_sources WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.plugin-sources.delete.failed"))?;
        Ok(deleted.rows_affected() > 0)
    }

    async fn plugins(
        &self,
        user: UserId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ProjectPlugin>> {
        let rows: Vec<PluginRow> = sqlx::query_as(
            "SELECT p.created_at, p.updated_at, p.id, p.user_id, p.tool_server_id, p.enabled, \
             p.kind, p.url, p.revision, p.key, p.name, p.description, p.version, p.location, \
             p.content, c.enabled AS choice FROM plugins p \
             LEFT JOIN project_plugins c ON c.plugin_id = p.id AND c.project_id = $2 \
             AND c.user_id = p.user_id \
             WHERE p.user_id = $1 ORDER BY p.id",
        )
        .bind(user.uuid())
        .bind(project.map(ProjectId::uuid))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.plugins.list.failed"))?;
        rows.into_iter().map(ProjectPlugin::try_from).collect()
    }

    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()> {
        let listed = &plugin.listed;
        sqlx::query(
            "INSERT INTO plugins (created_at, updated_at, id, user_id, tool_server_id, enabled, \
             kind, url, revision, key, name, description, version, location, content) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) \
             ON CONFLICT (id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             enabled = EXCLUDED.enabled, name = EXCLUDED.name, \
             description = EXCLUDED.description, version = EXCLUDED.version, \
             location = EXCLUDED.location, content = EXCLUDED.content \
             WHERE plugins.user_id = EXCLUDED.user_id",
        )
        .bind(plugin.created_at)
        .bind(plugin.updated_at)
        .bind(plugin.id.uuid())
        .bind(plugin.user_id.uuid())
        .bind(plugin.tool_server_id.map(ToolServerId::uuid))
        .bind(plugin.enabled)
        .bind(listed.kind.as_str())
        .bind(&plugin.repository.url)
        .bind(&plugin.repository.revision)
        .bind(&listed.key)
        .bind(&listed.name)
        .bind(&listed.description)
        .bind(&listed.version)
        .bind(&listed.location)
        .bind(&plugin.content)
        .execute(self.pool())
        .await
        .map_err(failed("database.plugins.save.failed"))?;
        Ok(())
    }

    async fn delete_plugin(&self, user: UserId, id: PluginId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM plugins WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.plugins.delete.failed"))?;
        Ok(deleted.rows_affected() > 0)
    }

    async fn choose(
        &self,
        user: UserId,
        project: ProjectId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()> {
        let statement = match choice {
            Some(_) => {
                "INSERT INTO project_plugins (project_id, plugin_id, user_id, enabled) \
                 VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (project_id, plugin_id) DO UPDATE SET enabled = EXCLUDED.enabled \
                 WHERE project_plugins.user_id = EXCLUDED.user_id"
            }
            None => {
                "DELETE FROM project_plugins WHERE project_id = $1 AND plugin_id = $2 \
                 AND user_id = $3 AND $4::boolean IS NULL"
            }
        };
        sqlx::query(statement)
            .bind(project.uuid())
            .bind(plugin.uuid())
            .bind(user.uuid())
            .bind(choice)
            .execute(self.pool())
            .await
            .map_err(failed("database.plugins.choose.failed"))?;
        Ok(())
    }
}
