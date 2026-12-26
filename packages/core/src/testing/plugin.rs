//! In-memory `PluginRepository`, and a `PluginFetcher` of canned files.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use url::Url;

use crate::domains::plugin::{
    PersonaPlugin, Plugin, PluginFetcher, PluginRepository, PluginSource,
};
use crate::domains::tool::{ToolServer, Transport};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{PersonaId, PluginId, PluginSourceId, UserId};
use crate::shared::net::NetworkScope;
use crate::testing::store::MemoryStore;

#[async_trait]
impl PluginRepository for MemoryStore {
    async fn sources(&self, user: UserId) -> DomainResult<Vec<PluginSource>> {
        let tables = self.tables();
        let own = |source: &&PluginSource| source.user_id == user;
        Ok(tables
            .plugin_sources
            .values()
            .filter(own)
            .cloned()
            .collect())
    }

    async fn save_source(&self, source: &PluginSource) -> DomainResult<()> {
        self.tables()
            .plugin_sources
            .insert(source.id, source.clone());
        Ok(())
    }

    async fn delete_source(&self, user: UserId, id: PluginSourceId) -> DomainResult<bool> {
        let sources = &mut self.tables().plugin_sources;
        let own = sources.get(&id).is_some_and(|row| row.user_id == user);
        Ok(own && sources.remove(&id).is_some())
    }

    async fn plugins(
        &self,
        user: UserId,
        persona: Option<PersonaId>,
    ) -> DomainResult<Vec<PersonaPlugin>> {
        let tables = self.tables();
        let own = |plugin: &&Plugin| {
            plugin.user_id == user
                && plugin
                    .tool_server_id
                    .is_none_or(|id| tables.tool_servers.contains_key(&id))
        };
        Ok(tables
            .plugins
            .values()
            .filter(own)
            .map(|plugin| PersonaPlugin {
                plugin: plugin.clone(),
                choice: persona
                    .and_then(|persona| tables.persona_plugins.get(&(persona, plugin.id)))
                    .copied(),
            })
            .collect())
    }

    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()> {
        self.tables().plugins.insert(plugin.id, plugin.clone());
        Ok(())
    }

    async fn update_plugin(
        &self,
        plugin: &Plugin,
        previous: DateTime<Utc>,
        server: Option<&ToolServer>,
        module: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let mut tables = self.tables();
        let current = tables.plugins.get(&plugin.id);
        if !current.is_some_and(|row| {
            row.user_id == plugin.user_id
                && row.updated_at == previous
                && row.tool_server_id == plugin.tool_server_id
        }) {
            return Ok(false);
        }
        if let Some(server) = server {
            let stored = tables.tool_servers.get_mut(&server.id());
            let Some(stored) = stored.filter(|row| {
                server.user_id() == plugin.user_id
                    && Some(row.id()) == plugin.tool_server_id
                    && row.user_id() == server.user_id()
                    && row.transport() == server.transport()
            }) else {
                return Ok(false);
            };
            if server.transport() == Transport::Plugin {
                *stored = server.clone();
            } else {
                tables.update_settings(server);
            }
        }
        tables.plugins.insert(plugin.id, plugin.clone());
        if let Some(file) = module {
            tables.plugin_modules.insert(plugin.id, file.to_vec());
        }
        Ok(true)
    }

    async fn save_module(&self, _user: UserId, id: PluginId, file: &[u8]) -> DomainResult<()> {
        self.tables().plugin_modules.insert(id, file.to_vec());
        Ok(())
    }

    async fn module(&self, _user: UserId, id: PluginId) -> DomainResult<Option<Vec<u8>>> {
        Ok(self.tables().plugin_modules.get(&id).cloned())
    }

    async fn delete_plugin(&self, user: UserId, id: PluginId) -> DomainResult<bool> {
        let plugins = &mut self.tables().plugins;
        let own = plugins.get(&id).is_some_and(|row| row.user_id == user);
        Ok(own && plugins.remove(&id).is_some())
    }

    async fn choose(
        &self,
        _user: UserId,
        persona: PersonaId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()> {
        let choices = &mut self.tables().persona_plugins;
        match choice {
            Some(choice) => choices.insert((persona, plugin), choice),
            None => choices.remove(&(persona, plugin)),
        };
        Ok(())
    }
}

impl MemoryStore {
    /// As on another device, which does not have the file.
    pub fn forget_module(&self, id: PluginId) {
        self.tables().plugin_modules.remove(&id);
    }
}

/// Serves the files a test puts in, and records what was asked for.
#[derive(Debug, Default)]
pub struct FakeFiles {
    files: Mutex<HashMap<String, Vec<u8>>>,
    asked: Mutex<Vec<(String, NetworkScope)>>,
}

impl FakeFiles {
    pub fn put(&self, url: &str, file: impl Into<Vec<u8>>) {
        let mut files = self.files.lock().expect("the lock is not poisoned");
        files.insert(url.to_owned(), file.into());
    }

    pub fn asked(&self) -> Vec<(String, NetworkScope)> {
        self.asked.lock().expect("the lock is not poisoned").clone()
    }
}

#[async_trait]
impl PluginFetcher for FakeFiles {
    async fn get(&self, url: &Url, scope: NetworkScope, _limit: usize) -> DomainResult<Vec<u8>> {
        let mut asked = self.asked.lock().expect("the lock is not poisoned");
        asked.push((url.to_string(), scope));
        let files = self.files.lock().expect("the lock is not poisoned");
        files
            .get(url.as_str())
            .cloned()
            .ok_or_else(|| DomainError::validation(format!("{url} answered 404.")))
    }
}
