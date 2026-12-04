//! Provider and model persistence ports.

use async_trait::async_trait;

use crate::domains::access::Audience;
use crate::domains::provider::capabilities::Capabilities;
use crate::domains::provider::entities::{Model, Provider};
use crate::ports::llm_gateway::{Deployment, RemoteModel};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ModelId, ProviderId, UserId};

/// Connections. `list` and `get` return what a user may see: their own connections and the
/// shared ones they may use (shared with everyone, or with one of their models granted to
/// them). Writes name the owner (`Provider::user_id`), so a shared connection is changed through
/// its owner, after the service checked the caller's [`crate::Access`].
#[async_trait]
pub trait ProviderRepository: Send + Sync {
    /// The user's connections and the shared ones they may use, oldest first.
    async fn list(&self, user: UserId) -> DomainResult<Vec<Provider>>;
    /// One of [`ProviderRepository::list`].
    async fn get(&self, user: UserId, id: ProviderId) -> DomainResult<Option<Provider>>;
    /// Every shared connection, oldest first (administrators manage them all).
    async fn shared(&self) -> DomainResult<Vec<Provider>>;
    /// A shared connection, whoever may use it.
    async fn get_shared(&self, id: ProviderId) -> DomainResult<Option<Provider>>;
    async fn insert(&self, provider: &Provider) -> DomainResult<()>;
    async fn update(&self, provider: &Provider) -> DomainResult<()>;
    /// Writes a shared connection that `previous` owned with its new owner and secrets
    /// (`Provider::with_owner`); its models, deployments, and every reference follow. `false`,
    /// with nothing stored, when it is no longer shared or `previous`'s.
    async fn take(&self, provider: &Provider, previous: UserId) -> DomainResult<bool>;
    /// Shares the connection with `audience`, or stops sharing it (`None`): its grants are
    /// deleted, and every other user's chats, projects, schedules, and answers lose its models
    /// and the connection, as a delete would clear them, in one transaction.
    async fn share(&self, id: ProviderId, audience: Option<Audience>) -> DomainResult<()>;
    /// Deletes the connection and its models; references to those models become null, in every
    /// user's rows. `false` when `user` owns no such connection.
    async fn delete(&self, user: UserId, id: ProviderId) -> DomainResult<bool>;
    /// Chats, projects, and schedules that would lose their model, for the delete confirmation:
    /// every user's for a shared connection of `user`.
    async fn usage(&self, user: UserId, id: ProviderId) -> DomainResult<ProviderUsage>;
}

/// Models. `list` and `get` return what a user may use: the models of their own connections and
/// the shared models granted to them (every model of a connection shared with everyone).
#[async_trait]
pub trait ModelRepository: Send + Sync {
    /// Ordered by provider, then display name.
    async fn list(&self, user: UserId, query: ModelQuery) -> DomainResult<Vec<Model>>;
    async fn get(&self, user: UserId, id: ModelId) -> DomainResult<Option<Model>>;
    /// A model of a shared connection, whoever may use it.
    async fn get_shared(&self, id: ModelId) -> DomainResult<Option<Model>>;
    /// Applies a refresh of `provider`, in one transaction, keyed by `(provider_id, remote_id)`:
    ///
    /// - A listed model that is new is inserted with a v7 id, the remote display name and
    ///   limits, the detected capabilities, no overrides, and `enabled = auto_enable`.
    /// - A listed model that exists becomes available and gets the detected capabilities; a
    ///   reported context window or max output tokens replaces the stored value, an unreported
    ///   one keeps it. Its display name, `enabled`, and overrides are the user's and stay.
    /// - A stored model that is not listed becomes unavailable.
    /// - While the connection then holds more than `keep` models, models that are unavailable,
    ///   off, and named by no chat, message, project, or schedule are deleted, least recently
    ///   updated first. Nothing else is deleted.
    ///
    /// Rows it writes get `updated_at` (and `created_at` for inserts) from the repository's clock.
    async fn sync(
        &self,
        user: UserId,
        provider: ProviderId,
        remote: Vec<DetectedModel>,
        auto_enable: bool,
        keep: usize,
    ) -> DomainResult<SyncReport>;
    async fn update(&self, model: &Model) -> DomainResult<()>;
}

/// The deployments of a LiteLLM connection, as its proxy last listed them, so an answer's
/// `x-litellm-model-id` becomes a model name without asking the proxy each time.
#[async_trait]
pub trait DeploymentRepository: Send + Sync {
    /// The name of one deployment of the user's connection.
    async fn name(
        &self,
        user: UserId,
        provider: ProviderId,
        id: &str,
    ) -> DomainResult<Option<String>>;
    /// Makes `list` the connection's deployments, in one transaction: deployments the proxy no
    /// longer lists are deleted. Rows it writes get `updated_at` from the repository's clock.
    async fn replace(
        &self,
        user: UserId,
        provider: ProviderId,
        list: Vec<Deployment>,
    ) -> DomainResult<()>;
}

/// Counts for the delete confirmation of a provider.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProviderUsage {
    pub chats: u64,
    pub projects: u64,
    pub schedules: u64,
}

/// Which models to list.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ModelQuery {
    /// Only this connection's models.
    pub provider: Option<ProviderId>,
    /// Only models the picker offers: enabled, available, and on an enabled connection.
    pub usable: bool,
}

impl ModelQuery {
    /// The model picker.
    pub fn picker() -> Self {
        Self {
            provider: None,
            usable: true,
        }
    }

    /// Every known model of one connection.
    pub fn provider(id: ProviderId) -> Self {
        Self {
            provider: Some(id),
            usable: false,
        }
    }
}

/// A listed model with its detected capabilities (preset defaults and locks applied by core).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DetectedModel {
    pub remote: RemoteModel,
    pub capabilities: Capabilities,
}

/// What a refresh changed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SyncReport {
    /// New models.
    pub added: u32,
    /// Models that were already known and are still listed.
    pub updated: u32,
    /// Known models the provider no longer lists.
    pub unavailable: u32,
    /// New models that were enabled automatically.
    pub enabled: u32,
}
