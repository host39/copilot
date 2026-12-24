//! Provider and model persistence ports.

use async_trait::async_trait;

use crate::domains::provider::capabilities::Capabilities;
use crate::domains::provider::entities::{Model, Provider};
use crate::ports::llm_gateway::Deployment;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ModelId, ProviderId, UserId};

/// The rows other tables name connections by. They hold a connection's id, key, and audience, and
/// never its address or secrets.
#[async_trait]
pub trait ProviderRepository: Send + Sync {
    /// Makes `connections` the ones in use. A row whose connection left the providers file
    /// stays, with its models unavailable, so what names them works again once it returns.
    async fn register(&self, connections: &[Provider]) -> DomainResult<()>;
}

/// Models. A user may use the models of a connection for everyone, and the ones granted to them
/// of a connection for selected users.
#[async_trait]
pub trait ModelRepository: Send + Sync {
    /// The available models a user may use, by display name.
    async fn list(&self, user: UserId) -> DomainResult<Vec<Model>>;
    /// A model a user may use, available or not.
    async fn get(&self, user: UserId, id: ModelId) -> DomainResult<Option<Model>>;
    /// Every model, available or not, whoever may use it, by display name.
    async fn all(&self) -> DomainResult<Vec<Model>>;
    /// Makes `offered` the models `provider` offers, in one transaction, keyed by
    /// `(provider_id, remote_id)`. A model that is not among them becomes unavailable, or is
    /// deleted when no chat, message, persona, schedule, or grant names it.
    async fn sync(&self, provider: ProviderId, offered: Vec<OfferedModel>) -> DomainResult<()>;
}

/// The deployments of a LiteLLM connection, as its proxy last listed them, so an answer's
/// `x-litellm-model-id` becomes a model name without asking the proxy each time.
#[async_trait]
pub trait DeploymentRepository: Send + Sync {
    async fn name(&self, provider: ProviderId, id: &str) -> DomainResult<Option<String>>;
    /// Makes `list` the connection's deployments, in one transaction: deployments the proxy no
    /// longer lists are deleted. Rows it writes get `updated_at` from the repository's clock.
    async fn replace(&self, provider: ProviderId, list: Vec<Deployment>) -> DomainResult<()>;
}

/// A model a connection offers: what the provider listed, with the providers file's name and
/// limits on top.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferedModel {
    pub remote_id: String,
    pub display_name: String,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    /// Detected, before the file's overrides and the locks.
    pub capabilities: Capabilities,
}
