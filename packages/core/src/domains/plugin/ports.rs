//! Plugin ports: the user's rows, and the files of a source.

use async_trait::async_trait;
use url::Url;

use crate::domains::plugin::entities::{Plugin, PluginSource};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{PluginId, PluginSourceId, ProjectId, UserId};
use crate::shared::net::NetworkScope;

/// An installed plugin in one project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectPlugin {
    pub plugin: Plugin,
    /// The project's own choice; `None` follows the plugin.
    pub choice: Option<bool>,
}

impl ProjectPlugin {
    pub fn enabled(&self) -> bool {
        self.choice.unwrap_or(self.plugin.enabled)
    }
}

/// Every method reads and writes the given user's rows only.
#[async_trait]
pub trait PluginRepository: Send + Sync {
    /// Oldest first.
    async fn sources(&self, user: UserId) -> DomainResult<Vec<PluginSource>>;
    /// Adds the source, or replaces its name, catalogs, and error.
    async fn save_source(&self, source: &PluginSource) -> DomainResult<()>;
    async fn delete_source(&self, user: UserId, id: PluginSourceId) -> DomainResult<bool>;
    /// Oldest first, with the choices of `project`.
    async fn plugins(
        &self,
        user: UserId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ProjectPlugin>>;
    /// Adds the plugin, or replaces what an update or the user changes of it.
    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()>;
    async fn delete_plugin(&self, user: UserId, id: PluginId) -> DomainResult<bool>;
    /// Stores a project's choice, or takes it back with `None`.
    async fn choose(
        &self,
        user: UserId,
        project: ProjectId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()>;
}

/// Reads one text file over HTTP, without credentials, redirects, or cookies.
#[async_trait]
pub trait PluginFetcher: Send + Sync {
    /// Fails with a message for the user when the file is missing, not UTF-8, over `limit`
    /// bytes, slow, or at an address `scope` does not allow.
    async fn get(&self, url: &Url, scope: NetworkScope, limit: usize) -> DomainResult<String>;
}
