//! Marketplaces, plugins and what each project chose.

use async_trait::async_trait;
use copilot_core::{
    DomainResult, Plugin, PluginId, PluginRepository, PluginSource, PluginSourceId, ProjectId,
    ProjectPlugin, UserId,
};
use copilot_records::rows::{PluginRow, SourceRow};
use rusqlite::params;

use crate::store::Store;
use crate::store::db::fields;

#[async_trait]
impl PluginRepository for Store {
    async fn sources(&self, _user: UserId) -> DomainResult<Vec<PluginSource>> {
        let rows: Vec<SourceRow> = self
            .read("device.plugin-sources.list.failed", |db| {
                db.all("SELECT * FROM plugin_sources ORDER BY id", [])
            })
            .await?;
        rows.into_iter().map(PluginSource::try_from).collect()
    }

    async fn save_source(&self, source: &PluginSource) -> DomainResult<()> {
        let row = SourceRow::from(source);
        self.write("device.plugin-sources.save.failed", move |db| {
            let columns = ["updated_at", "name", "error", "catalogs"];
            db.upsert("plugin_sources", "id", &fields(row)?, &columns)
        })
        .await
    }

    async fn delete_source(&self, _user: UserId, id: PluginSourceId) -> DomainResult<bool> {
        self.write("device.plugin-sources.delete.failed", move |db| {
            let sql = "DELETE FROM plugin_sources WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn plugins(
        &self,
        _user: UserId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ProjectPlugin>> {
        let rows: Vec<PluginRow> = self
            .read("device.plugins.list.failed", move |db| {
                db.all(
                    "SELECT p.*, c.enabled AS choice FROM plugins p LEFT JOIN project_plugins c \
                     ON c.plugin_id = p.id AND c.project_id = ?1 ORDER BY p.id",
                    [project.map(|id| id.to_string())],
                )
            })
            .await?;
        rows.into_iter().map(ProjectPlugin::try_from).collect()
    }

    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()> {
        let row = PluginRow::from(plugin);
        self.write("device.plugins.save.failed", move |db| {
            let columns = [
                "updated_at",
                "enabled",
                "name",
                "description",
                "version",
                "location",
                "content",
                "module",
            ];
            db.upsert("plugins", "id", &fields(row)?, &columns)
        })
        .await
    }

    async fn save_module(&self, _user: UserId, id: PluginId, file: &[u8]) -> DomainResult<()> {
        let file = file.to_vec();
        self.write("device.plugin-modules.save.failed", move |db| {
            db.execute(
                "INSERT INTO plugin_modules (plugin_id, file) \
                 SELECT id, ?2 FROM plugins WHERE id = ?1 \
                 ON CONFLICT (plugin_id) DO UPDATE SET file = excluded.file",
                params![id.to_string(), file],
            )?;
            Ok(())
        })
        .await
    }

    async fn module(&self, _user: UserId, id: PluginId) -> DomainResult<Option<Vec<u8>>> {
        self.read("device.plugin-modules.get.failed", move |db| {
            let sql = "SELECT file FROM plugin_modules WHERE plugin_id = ?1";
            db.value(sql, [id.to_string()])
        })
        .await
    }

    async fn delete_plugin(&self, _user: UserId, id: PluginId) -> DomainResult<bool> {
        self.write("device.plugins.delete.failed", move |db| {
            let sql = "DELETE FROM plugins WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn choose(
        &self,
        _user: UserId,
        project: ProjectId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()> {
        self.write("device.plugins.choose.failed", move |db| {
            let (project, plugin) = (project.to_string(), plugin.to_string());
            match choice {
                Some(enabled) => db.execute(
                    "INSERT INTO project_plugins (project_id, plugin_id, enabled) \
                     VALUES (?1, ?2, ?3) ON CONFLICT (project_id, plugin_id) \
                     DO UPDATE SET enabled = excluded.enabled",
                    params![project, plugin, enabled],
                )?,
                None => db.execute(
                    "DELETE FROM project_plugins WHERE project_id = ?1 AND plugin_id = ?2",
                    [project, plugin],
                )?,
            };
            Ok(())
        })
        .await
    }
}
