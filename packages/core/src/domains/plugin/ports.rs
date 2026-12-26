//! Plugin ports: the user's rows, and the files of a source.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use url::Url;

use crate::domains::plugin::entities::{Plugin, PluginSource};
use crate::domains::tool::ToolServer;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{PersonaId, PluginId, PluginSourceId, UserId};
use crate::shared::net::NetworkScope;

/// An installed plugin in one persona.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersonaPlugin {
    pub plugin: Plugin,
    /// The persona's own choice; `None` follows the plugin.
    pub choice: Option<bool>,
}

impl PersonaPlugin {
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
    /// Oldest first, with the choices of `persona`.
    async fn plugins(
        &self,
        user: UserId,
        persona: Option<PersonaId>,
    ) -> DomainResult<Vec<PersonaPlugin>>;
    /// Adds the plugin, or replaces what an update or the user changes of it.
    async fn save_plugin(&self, plugin: &Plugin) -> DomainResult<()>;
    /// Replaces the reviewed version, any server change and the module together. A module
    /// replaces and accepts its listing, while an HTTP server follows the settings rules.
    /// Returns false without writing if the installed version or its server changed.
    async fn update_plugin(
        &self,
        plugin: &Plugin,
        previous: DateTime<Utc>,
        server: Option<&ToolServer>,
        module: Option<&[u8]>,
    ) -> DomainResult<bool>;
    /// Stores the module of a `Wasm` plugin, in place of the one before.
    async fn save_module(&self, user: UserId, id: PluginId, file: &[u8]) -> DomainResult<()>;
    async fn module(&self, user: UserId, id: PluginId) -> DomainResult<Option<Vec<u8>>>;
    async fn delete_plugin(&self, user: UserId, id: PluginId) -> DomainResult<bool>;
    /// Stores a persona's choice, or takes it back with `None`.
    async fn choose(
        &self,
        user: UserId,
        persona: PersonaId,
        plugin: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<()>;
}

/// Reads one file over HTTP, without credentials, redirects, or cookies.
#[async_trait]
pub trait PluginFetcher: Send + Sync {
    /// Fails with a message for the user when the file is missing, over `limit` bytes,
    /// slow, or at an address `scope` does not allow.
    async fn get(&self, url: &Url, scope: NetworkScope, limit: usize) -> DomainResult<Vec<u8>>;
}
