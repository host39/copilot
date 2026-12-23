//! `PluginRepository` on Postgres (`plugin_sources`, `plugins`, `project_plugins`).

use async_trait::async_trait;
use copilot_core::{
    Catalog, DomainResult, Plugin, PluginId, PluginRepository, PluginSource, PluginSourceId,
    ProjectId, ProjectPlugin, ToolServerId, UserId,
};
use copilot_records::rows::{PluginRow, SourceRow};
use serde_json::Value;

use crate::repositories::store::{PgStore, failed};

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
             p.content, p.module, c.enabled AS choice FROM plugins p \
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
             kind, url, revision, key, name, description, version, location, content, \
             module) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, \
             $16) \
             ON CONFLICT (id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             enabled = EXCLUDED.enabled, name = EXCLUDED.name, \
             description = EXCLUDED.description, version = EXCLUDED.version, \
             location = EXCLUDED.location, content = EXCLUDED.content, \
             module = EXCLUDED.module \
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
        .bind(
            listed
                .module
                .as_ref()
                .map(|module| module.to_json().to_string()),
        )
        .execute(self.pool())
        .await
        .map_err(failed("database.plugins.save.failed"))?;
        Ok(())
    }

    async fn save_module(&self, user: UserId, id: PluginId, file: &[u8]) -> DomainResult<()> {
        // Nothing is stored for a plugin that went away meanwhile.
        sqlx::query(
            "INSERT INTO plugin_modules (plugin_id, user_id, file) \
             SELECT id, user_id, $3 FROM plugins WHERE id = $1 AND user_id = $2 \
             ON CONFLICT (plugin_id) DO UPDATE SET file = EXCLUDED.file",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(file)
        .execute(self.pool())
        .await
        .map_err(failed("database.plugin-modules.save.failed"))?;
        Ok(())
    }

    async fn module(&self, user: UserId, id: PluginId) -> DomainResult<Option<Vec<u8>>> {
        sqlx::query_scalar("SELECT file FROM plugin_modules WHERE plugin_id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.plugin-modules.get.failed"))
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
