//! Marketplaces, plugins and what each persona chose.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    DomainResult, PersonaId, PersonaPlugin, Plugin, PluginId, PluginRepository, PluginSource,
    PluginSourceId, ToolServer, Transport, UserId,
};
use copilot_records::rows::{PluginRow, ServerRow, SourceRow};
use rusqlite::params;

use crate::store::Store;
use crate::store::db::{Db, fields, time};
use crate::store::error::StoreResult;
use crate::store::tools::update_settings;

fn save_module(db: &Db<'_>, id: PluginId, file: &[u8]) -> StoreResult<()> {
    db.execute(
        "INSERT INTO plugin_modules (plugin_id, file) \
                 SELECT id, ?2 FROM plugins WHERE id = ?1 \
                 ON CONFLICT (plugin_id) DO UPDATE SET file = excluded.file",
        params![id.to_string(), file],
    )?;
    Ok(())
}

fn replace_listing(db: &Db<'_>, row: ServerRow) -> StoreResult<bool> {
    let present: Option<bool> = db.value(
        "SELECT transport = 'plugin' FROM tool_servers WHERE id = ?1",
        [row.id.to_string()],
    )?;
    if present != Some(true) || row.tools_cached.is_none() {
        return Ok(false);
    }
    let columns = [
        "updated_at",
        "tools_cached",
        "tools_fetched_at",
        "protocol_version",
        "tools_review_required",
    ];
    db.update("tool_servers", "id", &fields(row)?, &columns)
}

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
        persona: Option<PersonaId>,
    ) -> DomainResult<Vec<PersonaPlugin>> {
        let rows: Vec<PluginRow> = self
            .read("device.plugins.list.failed", move |db| {
                db.all(
                    "SELECT p.*, c.enabled AS choice FROM plugins p LEFT JOIN persona_plugins c \
                     ON c.plugin_id = p.id AND c.persona_id = ?1 ORDER BY p.id",
                    [persona.map(|id| id.to_string())],
                )
            })
            .await?;
        rows.into_iter().map(PersonaPlugin::try_from).collect()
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

    async fn update_plugin(
        &self,
        plugin: &Plugin,
        previous: DateTime<Utc>,
        server: Option<&ToolServer>,
        module: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let row = PluginRow::from(plugin);
        let id = plugin.id;
        let server = server.map(ServerRow::from);
        let file = module.map(<[u8]>::to_vec);
        self.write("device.plugins.update.failed", move |db| {
            let current: Option<bool> = db.value(
                "SELECT updated_at = ?2 AND tool_server_id IS ?3 FROM plugins WHERE id = ?1",
                params![
                    id.to_string(),
                    time(previous),
                    row.tool_server_id.map(|id| id.to_string())
                ],
            )?;
            if current != Some(true) {
                return Ok(false);
            }
            if let Some(server) = server {
                if Some(server.id) != row.tool_server_id || server.user_id != row.user_id {
                    return Ok(false);
                }
                let saved = if server.transport == Transport::Plugin.as_str() {
                    replace_listing(db, server)?
                } else {
                    update_settings(db, server)?
                };
                if !saved {
                    return Ok(false);
                }
            }
            let columns = [
                "updated_at",
                "name",
                "description",
                "version",
                "location",
                "content",
                "module",
            ];
            db.update("plugins", "id", &fields(row)?, &columns)?;
            if let Some(file) = file {
                save_module(db, id, &file)?;
            }
            Ok(true)
        })
        .await
    }

    async fn save_module(&self, _user: UserId, id: PluginId, file: &[u8]) -> DomainResult<()> {
        let file = file.to_vec();
        self.write("device.plugin-modules.save.failed", move |db| {
            save_module(db, id, &file)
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
        persona: PersonaId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()> {
        self.write("device.plugins.choose.failed", move |db| {
            let (persona, plugin) = (persona.to_string(), plugin.to_string());
            match choice {
                Some(enabled) => db.execute(
                    "INSERT INTO persona_plugins (persona_id, plugin_id, enabled) \
                     VALUES (?1, ?2, ?3) ON CONFLICT (persona_id, plugin_id) \
                     DO UPDATE SET enabled = excluded.enabled",
                    params![persona, plugin, enabled],
                )?,
                None => db.execute(
                    "DELETE FROM persona_plugins WHERE persona_id = ?1 AND plugin_id = ?2",
                    [persona, plugin],
                )?,
            };
            Ok(())
        })
        .await
    }
}
