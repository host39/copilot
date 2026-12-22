//! In-memory `PluginRepository`, and a `PluginFetcher` of canned files.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use url::Url;

use crate::domains::plugin::{
    Plugin, PluginFetcher, PluginRepository, PluginSource, ProjectPlugin,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{PluginId, PluginSourceId, ProjectId, UserId};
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
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ProjectPlugin>> {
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
            .map(|plugin| ProjectPlugin {
                plugin: plugin.clone(),
                choice: project
                    .and_then(|project| tables.project_plugins.get(&(project, plugin.id)))
                    .copied(),
            })
            .collect())
    }

    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()> {
        self.tables().plugins.insert(plugin.id, plugin.clone());
        Ok(())
    }

    async fn delete_plugin(&self, user: UserId, id: PluginId) -> DomainResult<bool> {
        let plugins = &mut self.tables().plugins;
        let own = plugins.get(&id).is_some_and(|row| row.user_id == user);
        Ok(own && plugins.remove(&id).is_some())
    }

    async fn choose(
        &self,
        _user: UserId,
        project: ProjectId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()> {
        let choices = &mut self.tables().project_plugins;
        match choice {
            Some(choice) => choices.insert((project, plugin), choice),
            None => choices.remove(&(project, plugin)),
        };
        Ok(())
    }
}

/// Serves the files a test puts in, and records what was asked for.
#[derive(Debug, Default)]
pub struct FakeFiles {
    files: Mutex<HashMap<String, String>>,
    asked: Mutex<Vec<(String, NetworkScope)>>,
}

impl FakeFiles {
    pub fn put(&self, url: &str, text: impl Into<String>) {
        let mut files = self.files.lock().expect("the lock is not poisoned");
        files.insert(url.to_owned(), text.into());
    }

    pub fn asked(&self) -> Vec<(String, NetworkScope)> {
        self.asked.lock().expect("the lock is not poisoned").clone()
    }
}

#[async_trait]
impl PluginFetcher for FakeFiles {
    async fn get(&self, url: &Url, scope: NetworkScope, _limit: usize) -> DomainResult<String> {
        let mut asked = self.asked.lock().expect("the lock is not poisoned");
        asked.push((url.to_string(), scope));
        let files = self.files.lock().expect("the lock is not poisoned");
        files
            .get(url.as_str())
            .cloned()
            .ok_or_else(|| DomainError::validation(format!("{url} answered 404.")))
    }
}
