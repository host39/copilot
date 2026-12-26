//! `PluginRepository` on Postgres (`plugin_sources`, `plugins`, `persona_plugins`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    DomainError, DomainResult, PersonaId, PersonaPlugin, Plugin, PluginId, PluginRepository,
    PluginSource, PluginSourceId, ToolServer, Transport, UserId,
};
use copilot_records::ToolCacheRecord;
use copilot_records::rows::{PluginRow, SourceRow};
use sqlx::PgConnection;

use crate::repositories::store::{PgStore, failed};
use crate::repositories::tool_identity;
use crate::repositories::tools::update_settings;

type StoredSourceRow = SourceRow<Vec<u8>, Vec<u8>>;

fn open_plugin_source(store: &PgStore, row: StoredSourceRow) -> DomainResult<SourceRow> {
    let fields = store.content(UserId::new(row.user_id), "plugin_sources", row.id);
    Ok(SourceRow {
        url: fields.open("url", &row.url)?,
        revision: row
            .revision
            .map(|value| fields.open("revision", &value))
            .transpose()?,
        name: fields.open("name", &row.name)?,
        error: row
            .error
            .map(|value| fields.open("error", &value))
            .transpose()?,
        catalogs: fields.open_json("catalogs", &row.catalogs)?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        id: row.id,
        user_id: row.user_id,
        kind: row.kind,
    })
}

fn seal_plugin_source(store: &PgStore, row: SourceRow) -> DomainResult<StoredSourceRow> {
    let fields = store.content(UserId::new(row.user_id), "plugin_sources", row.id);
    Ok(SourceRow {
        url: fields.seal("url", &row.url)?,
        revision: row
            .revision
            .map(|value| fields.seal("revision", &value))
            .transpose()?,
        name: fields.seal("name", &row.name)?,
        error: row
            .error
            .map(|value| fields.seal("error", &value))
            .transpose()?,
        catalogs: fields.seal_json("catalogs", &row.catalogs)?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        id: row.id,
        user_id: row.user_id,
        kind: row.kind,
    })
}

type StoredPluginRow = PluginRow<Vec<u8>>;

fn open_plugin(store: &PgStore, row: StoredPluginRow) -> DomainResult<PluginRow> {
    let fields = store.content(UserId::new(row.user_id), "plugins", row.id);
    Ok(PluginRow {
        url: fields.open("url", &row.url)?,
        revision: row
            .revision
            .map(|value| fields.open("revision", &value))
            .transpose()?,
        key: fields.open("key", &row.key)?,
        name: fields.open("name", &row.name)?,
        description: fields.open("description", &row.description)?,
        version: row
            .version
            .map(|value| fields.open("version", &value))
            .transpose()?,
        location: fields.open("location", &row.location)?,
        content: fields.open("content", &row.content)?,
        module: row
            .module
            .map(|value| fields.open("module", &value))
            .transpose()?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        id: row.id,
        user_id: row.user_id,
        tool_server_id: row.tool_server_id,
        enabled: row.enabled,
        kind: row.kind,
        choice: row.choice,
    })
}

fn seal_plugin(store: &PgStore, row: PluginRow) -> DomainResult<StoredPluginRow> {
    let fields = store.content(UserId::new(row.user_id), "plugins", row.id);
    Ok(PluginRow {
        url: fields.seal("url", &row.url)?,
        revision: row
            .revision
            .map(|value| fields.seal("revision", &value))
            .transpose()?,
        key: fields.seal("key", &row.key)?,
        name: fields.seal("name", &row.name)?,
        description: fields.seal("description", &row.description)?,
        version: row
            .version
            .map(|value| fields.seal("version", &value))
            .transpose()?,
        location: fields.seal("location", &row.location)?,
        content: fields.seal("content", &row.content)?,
        module: row
            .module
            .map(|value| fields.seal("module", &value))
            .transpose()?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        id: row.id,
        user_id: row.user_id,
        tool_server_id: row.tool_server_id,
        enabled: row.enabled,
        kind: row.kind,
        choice: row.choice,
    })
}

async fn save_module(
    store: &PgStore,
    connection: &mut PgConnection,
    user: UserId,
    id: PluginId,
    file: &[u8],
) -> DomainResult<()> {
    // Nothing is stored for a plugin that went away meanwhile.
    sqlx::query(
        "INSERT INTO plugin_modules (plugin_id, user_id, file) \
             SELECT id, user_id, $3 FROM plugins WHERE id = $1 AND user_id = $2 \
             ON CONFLICT (plugin_id) DO UPDATE SET file = EXCLUDED.file",
    )
    .bind(id.uuid())
    .bind(user.uuid())
    .bind(
        store
            .content(user, "plugin_modules", id.uuid())
            .seal_bytes("file", file)?,
    )
    .execute(connection)
    .await
    .map_err(failed("database.plugin-modules.save.failed"))?;
    Ok(())
}

/// The manifest review covers this exact list. Install it and clear its review flag
/// together, without changing settings the user may have edited in the meantime.
async fn replace_listing(
    store: &PgStore,
    connection: &mut PgConnection,
    server: &ToolServer,
) -> DomainResult<bool> {
    let Some(cache) = server.cache() else {
        return Ok(false);
    };
    let fields = store.content(server.user_id(), "tool_servers", server.id().uuid());
    let result = sqlx::query(
        "UPDATE tool_servers SET tools_cached = $3, tools_fetched_at = $4, \
         protocol_version = $5, tools_review_required = false, updated_at = $6 \
         WHERE id = $1 AND user_id = $2 AND transport = 'plugin' AND shared = $7",
    )
    .bind(server.id().uuid())
    .bind(server.user_id().uuid())
    .bind(fields.seal_json("tools_cached", &ToolCacheRecord::from(cache))?)
    .bind(cache.fetched_at)
    .bind(
        server
            .protocol_version()
            .map(|value| fields.seal("protocol_version", value))
            .transpose()?,
    )
    .bind(server.updated_at())
    .bind(server.shared())
    .execute(connection)
    .await
    .map_err(failed("database.plugins.listing.failed"))?;
    Ok(result.rows_affected() > 0)
}

#[async_trait]
impl PluginRepository for PgStore {
    async fn sources(&self, user: UserId) -> DomainResult<Vec<PluginSource>> {
        let rows: Vec<StoredSourceRow> = sqlx::query_as(
            "SELECT created_at, updated_at, id, user_id, kind, url, revision, name, error, \
             catalogs FROM plugin_sources WHERE user_id = $1 ORDER BY id",
        )
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.plugin-sources.list.failed"))?;
        rows.into_iter()
            .map(|row| PluginSource::try_from(open_plugin_source(self, row)?))
            .collect()
    }

    async fn save_source(&self, source: &PluginSource) -> DomainResult<()> {
        let fail = || failed("database.plugin-sources.save.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        tool_identity::lock(&mut tx, source.user_id).await?;
        let row = seal_plugin_source(self, SourceRow::from(source))?;
        sqlx::query(
            "INSERT INTO plugin_sources (created_at, updated_at, id, user_id, kind, url, \
             revision, name, error, catalogs) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             name = EXCLUDED.name, error = EXCLUDED.error, catalogs = EXCLUDED.catalogs \
             WHERE plugin_sources.user_id = EXCLUDED.user_id",
        )
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(row.id)
        .bind(row.user_id)
        .bind(row.kind)
        .bind(row.url)
        .bind(row.revision)
        .bind(row.name)
        .bind(row.error)
        .bind(row.catalogs)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        if !tool_identity::repositories(self, &mut tx, source.user_id).await? {
            return Err(DomainError::validation("You already added this link.").with_field("url"));
        }
        tx.commit().await.map_err(fail())?;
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
        persona: Option<PersonaId>,
    ) -> DomainResult<Vec<PersonaPlugin>> {
        let rows: Vec<StoredPluginRow> = sqlx::query_as(
            "SELECT p.created_at, p.updated_at, p.id, p.user_id, p.tool_server_id, p.enabled, \
             p.kind, p.url, p.revision, p.key, p.name, p.description, p.version, p.location, \
             p.content, p.module, c.enabled AS choice FROM plugins p \
             LEFT JOIN persona_plugins c ON c.plugin_id = p.id AND c.persona_id = $2 \
             AND c.user_id = p.user_id \
             WHERE p.user_id = $1 ORDER BY p.id",
        )
        .bind(user.uuid())
        .bind(persona.map(PersonaId::uuid))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.plugins.list.failed"))?;
        rows.into_iter()
            .map(|row| PersonaPlugin::try_from(open_plugin(self, row)?))
            .collect()
    }

    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()> {
        let fail = || failed("database.plugins.save.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        tool_identity::lock(&mut tx, plugin.user_id).await?;
        let row = seal_plugin(self, PluginRow::from(plugin))?;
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
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(row.id)
        .bind(row.user_id)
        .bind(row.tool_server_id)
        .bind(row.enabled)
        .bind(row.kind)
        .bind(row.url)
        .bind(row.revision)
        .bind(row.key)
        .bind(row.name)
        .bind(row.description)
        .bind(row.version)
        .bind(row.location)
        .bind(row.content)
        .bind(row.module)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        if !tool_identity::repositories(self, &mut tx, plugin.user_id).await? {
            return Err(DomainError::business_rule(
                "This plugin is already installed.",
                "PLUGIN_INSTALLED",
            ));
        }
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn update_plugin(
        &self,
        plugin: &Plugin,
        previous: DateTime<Utc>,
        server: Option<&ToolServer>,
        module: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let fail = || failed("database.plugins.update.failed");
        let mut transaction = self.pool().begin().await.map_err(fail())?;
        if let Some(server) = server {
            if Some(server.id()) != plugin.tool_server_id || server.user_id() != plugin.user_id {
                return Ok(false);
            }
            let saved = match server.transport() {
                Transport::Plugin => replace_listing(self, &mut transaction, server).await?,
                Transport::Http => update_settings(self, &mut transaction, server).await?,
                _ => false,
            };
            if !saved {
                return Ok(false);
            }
        }
        let row = seal_plugin(self, PluginRow::from(plugin))?;
        let result = sqlx::query(
            "UPDATE plugins SET updated_at = $4, name = $5, description = $6, version = $7, \
             location = $8, content = $9, module = $10 \
             WHERE id = $1 AND user_id = $2 AND updated_at = $3 \
               AND tool_server_id IS NOT DISTINCT FROM $11",
        )
        .bind(plugin.id.uuid())
        .bind(plugin.user_id.uuid())
        .bind(previous)
        .bind(plugin.updated_at)
        .bind(row.name)
        .bind(row.description)
        .bind(row.version)
        .bind(row.location)
        .bind(row.content)
        .bind(row.module)
        .bind(row.tool_server_id)
        .execute(&mut *transaction)
        .await
        .map_err(fail())?;
        if result.rows_affected() == 0 {
            return Ok(false);
        }
        if let Some(file) = module {
            save_module(self, &mut transaction, plugin.user_id, plugin.id, file).await?;
        }
        transaction.commit().await.map_err(fail())?;
        Ok(true)
    }

    async fn save_module(&self, user: UserId, id: PluginId, file: &[u8]) -> DomainResult<()> {
        let mut connection = self
            .pool()
            .acquire()
            .await
            .map_err(failed("database.plugin-modules.save.failed"))?;
        save_module(self, &mut connection, user, id, file).await
    }

    async fn module(&self, user: UserId, id: PluginId) -> DomainResult<Option<Vec<u8>>> {
        let sealed: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT file FROM plugin_modules WHERE plugin_id = $1 AND user_id = $2",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.plugin-modules.get.failed"))?;
        let content = self.content(user, "plugin_modules", id.uuid());
        sealed
            .map(|bytes| content.open_bytes("file", &bytes))
            .transpose()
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
        persona: PersonaId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()> {
        let statement = match choice {
            Some(_) => {
                "INSERT INTO persona_plugins (persona_id, plugin_id, user_id, enabled) \
                 VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (persona_id, plugin_id) DO UPDATE SET enabled = EXCLUDED.enabled \
                 WHERE persona_plugins.user_id = EXCLUDED.user_id"
            }
            None => {
                "DELETE FROM persona_plugins WHERE persona_id = $1 AND plugin_id = $2 \
                 AND user_id = $3 AND $4::boolean IS NULL"
            }
        };
        sqlx::query(statement)
            .bind(persona.uuid())
            .bind(plugin.uuid())
            .bind(user.uuid())
            .bind(choice)
            .execute(self.pool())
            .await
            .map_err(failed("database.plugins.choose.failed"))?;
        Ok(())
    }
}
