//! Grant persistence port.

use async_trait::async_trait;

use crate::shared::errors::DomainResult;
use crate::shared::ids::{ModelId, ProviderId, ToolServerId, UserId};

/// What one user is granted of the models and tool servers for selected users.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UserGrants {
    pub models: Vec<ModelId>,
    pub servers: Vec<ToolServerId>,
}

/// Grants of models and shared tool servers (`model_grants`, `tool_server_grants`). Only a shared
/// server can be granted (the database refuses others), and unsharing it deletes its grants.
#[async_trait]
pub trait GrantRepository: Send + Sync {
    /// The user's grants, sorted by id.
    async fn user(&self, user: UserId) -> DomainResult<UserGrants>;
    /// Makes `grants` the user's grants, in one transaction.
    async fn set_user(&self, user: UserId, grants: &UserGrants) -> DomainResult<()>;
    /// Who is granted which model of a connection, sorted by user, then model.
    async fn provider(&self, provider: ProviderId) -> DomainResult<Vec<(UserId, ModelId)>>;
    /// Makes `grants` the grants of the connection's models, in one transaction.
    async fn set_provider(
        &self,
        provider: ProviderId,
        grants: &[(UserId, ModelId)],
    ) -> DomainResult<()>;
    /// Who is granted the tool server, sorted.
    async fn server(&self, server: ToolServerId) -> DomainResult<Vec<UserId>>;
    /// Makes `users` the server's grants, in one transaction.
    async fn set_server(&self, server: ToolServerId, users: &[UserId]) -> DomainResult<()>;
}
