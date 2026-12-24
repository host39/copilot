//! Sharing and grant use cases. Every one of them is for administrators only.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::domains::access::owners::Owners;
use crate::domains::access::ports::{GrantRepository, UserGrants};
use crate::domains::access::values::{Audience, CredentialMode, admin_only};
use crate::domains::provider::{Connections, Model, ModelRepository, Provider};
use crate::domains::tool::{AuthMode, ToolServer, ToolServerRepository, Transport};
use crate::shared::actor::Actor;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ModelId, ProviderId, ToolServerId, UserId};

/// Who may use a connection: its audience, which the providers file sets, and for `Selected`
/// which user may use which of its models.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderAccess {
    pub audience: Audience,
    pub grants: Vec<(UserId, ModelId)>,
}

/// Who may use a tool server: its audience (`None`: not shared), where its bearer token and
/// headers come from, and, for `Selected`, the users granted it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ServerAccess {
    pub audience: Option<Audience>,
    pub credentials: CredentialMode,
    pub users: Vec<UserId>,
}

#[derive(Clone)]
pub struct AccessService {
    connections: Connections,
    models: Arc<dyn ModelRepository>,
    servers: Arc<dyn ToolServerRepository>,
    grants: Arc<dyn GrantRepository>,
    owners: Owners,
}

impl AccessService {
    pub fn new(
        connections: Connections,
        models: Arc<dyn ModelRepository>,
        servers: Arc<dyn ToolServerRepository>,
        grants: Arc<dyn GrantRepository>,
        owners: Owners,
    ) -> Self {
        Self {
            connections,
            models,
            servers,
            grants,
            owners,
        }
    }

    /// What `user` is granted of the items shared with selected users.
    pub async fn user(&self, actor: &Actor, user: UserId) -> DomainResult<UserGrants> {
        admin(actor, "who can use shared items")?;
        self.account(user).await?;
        self.grants.user(user).await
    }

    /// Replaces what `user` is granted: shared models and shared tool servers only.
    pub async fn set_user(
        &self,
        actor: &Actor,
        user: UserId,
        grants: UserGrants,
    ) -> DomainResult<UserGrants> {
        admin(actor, "who can use shared items")?;
        self.account(user).await?;
        let models: BTreeSet<ModelId> = grants.models.into_iter().collect();
        let servers: BTreeSet<ToolServerId> = grants.servers.into_iter().collect();
        if !models.is_empty() {
            let known: BTreeSet<ModelId> = self.models.all().await?.iter().map(Model::id).collect();
            if let Some(id) = models.difference(&known).next() {
                return Err(DomainError::validation(format!("There is no model {id}."))
                    .with_field("models"));
            }
        }
        for id in &servers {
            if self.servers.get_shared(actor.user_id, *id).await?.is_none() {
                return Err(DomainError::validation(format!(
                    "The tool server {id} is not shared."
                ))
                .with_field("toolServers"));
            }
        }
        let grants = UserGrants {
            models: models.into_iter().collect(),
            servers: servers.into_iter().collect(),
        };
        self.grants.set_user(user, &grants).await?;
        tracing::info!(user_id = %user, by = %actor.user_id, "core.access.user.saved");
        Ok(grants)
    }

    /// Who may use the connection.
    pub async fn provider(&self, actor: &Actor, id: ProviderId) -> DomainResult<ProviderAccess> {
        admin(actor, "who can use a connection")?;
        let audience = self.connection(id)?.audience();
        let grants = match audience {
            Audience::Selected => self.grants.provider(id).await?,
            Audience::Everyone => Vec::new(),
        };
        Ok(ProviderAccess { audience, grants })
    }

    /// Replaces who may use which model of a connection for selected users.
    pub async fn set_provider(
        &self,
        actor: &Actor,
        id: ProviderId,
        grants: Vec<(UserId, ModelId)>,
    ) -> DomainResult<ProviderAccess> {
        admin(actor, "who can use a connection")?;
        let audience = self.connection(id)?.audience();
        if audience == Audience::Everyone {
            return Err(DomainError::validation(
                "Everyone can use this connection. The providers file decides that.",
            )
            .with_field("grants"));
        }
        let grants: BTreeSet<(UserId, ModelId)> = grants.into_iter().collect();
        let models: BTreeSet<ModelId> = self
            .models
            .all()
            .await?
            .iter()
            .filter(|model| model.provider_id() == id)
            .map(Model::id)
            .collect();
        if let Some((_, model)) = grants.iter().find(|(_, model)| !models.contains(model)) {
            return Err(DomainError::validation(format!(
                "The model {model} is not a model of this connection."
            ))
            .with_field("grants"));
        }
        let users: Vec<UserId> = grants
            .iter()
            .map(|(user, _)| *user)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        self.accounts(&users).await?;
        let grants: Vec<(UserId, ModelId)> = grants.into_iter().collect();
        self.grants.set_provider(id, &grants).await?;
        tracing::info!(provider_id = %id, by = %actor.user_id, "core.access.provider.saved");
        Ok(ProviderAccess { audience, grants })
    }

    /// Who may use the tool server.
    pub async fn server(&self, actor: &Actor, id: ToolServerId) -> DomainResult<ServerAccess> {
        let server = self.load_server(actor, id).await?;
        admin(actor, "who can use a tool server")?;
        let users = match server.audience() {
            Some(_) => self.grants.server(id).await?,
            None => Vec::new(),
        };
        Ok(ServerAccess {
            audience: server.audience(),
            credentials: server.credentials(),
            users,
        })
    }

    /// Shares the tool server (`audience`), changes its grants or where its bearer token and
    /// headers come from, or stops sharing it (`None`), which removes it from every other
    /// user's personas and chats with their sign-ins and credentials, as deleting it would.
    /// Sharing ends the server's own OAuth sign-in (sign-ins of a shared server are per user),
    /// and `PerUser` credentials clear its own bearer token and headers.
    pub async fn set_server(
        &self,
        actor: &Actor,
        id: ToolServerId,
        access: ServerAccess,
    ) -> DomainResult<ServerAccess> {
        let server = self.load_server(actor, id).await?;
        admin(actor, "who can use a tool server")?;
        let users: Vec<UserId> = access
            .users
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if access.audience.is_none() {
            if !users.is_empty() {
                return Err(
                    DomainError::validation("Share the tool server before granting it.")
                        .with_field("users"),
                );
            }
            self.servers.share(id, None, access.credentials).await?;
            tracing::info!(server_id = %id, by = %actor.user_id, "core.access.server.unshared");
            return Ok(ServerAccess {
                credentials: access.credentials,
                ..ServerAccess::default()
            });
        }
        if matches!(server.transport(), Transport::Device | Transport::Plugin) {
            return Err(DomainError::validation(
                "A tool server that runs on your own devices cannot be shared.",
            )
            .with_field("audience"));
        }
        if server.transport() == Transport::Stdio && access.credentials == CredentialMode::PerUser {
            // A stdio server has no token or headers to enter: its program reads its environment.
            return Err(DomainError::validation(
                "A stdio server takes no bearer token or headers: share its environment instead.",
            )
            .with_field("credentials"));
        }
        if server.auth() == AuthMode::OAuth && access.credentials == CredentialMode::Shared {
            return Err(DomainError::validation(
                "Every user signs in to an OAuth server with their own account.",
            )
            .with_field("credentials"));
        }
        self.accounts(&users).await?;
        self.servers
            .share(id, access.audience, access.credentials)
            .await?;
        self.grants.set_server(id, &users).await?;
        tracing::info!(server_id = %id, by = %actor.user_id, "core.access.server.shared");
        Ok(ServerAccess {
            audience: access.audience,
            credentials: access.credentials,
            users,
        })
    }

    fn connection(&self, id: ProviderId) -> DomainResult<Provider> {
        self.connections
            .get(id)
            .ok_or_else(|| DomainError::not_found("Provider", id.to_string()))
    }

    /// The caller's own tool server, or any shared one for an administrator.
    async fn load_server(&self, actor: &Actor, id: ToolServerId) -> DomainResult<ToolServer> {
        let found = match self.servers.get(actor.user_id, id).await? {
            Some(server) => Some(server),
            None if actor.is_admin => self.servers.get_shared(actor.user_id, id).await?,
            None => None,
        };
        found.ok_or_else(|| DomainError::not_found("Tool server", id.to_string()))
    }

    /// `user` must be an active account.
    async fn account(&self, user: UserId) -> DomainResult<()> {
        if self.owners.active(&[user]).await?.contains(&user) {
            Ok(())
        } else {
            Err(DomainError::not_found("User", user.to_string()))
        }
    }

    /// Every one of `users` must be an active account.
    async fn accounts(&self, users: &[UserId]) -> DomainResult<()> {
        if users.is_empty() {
            return Ok(());
        }
        let active = self.owners.active(users).await?;
        match users.iter().find(|user| !active.contains(user)) {
            Some(user) => Err(DomainError::validation(format!(
                "The user {user} does not exist or is disabled."
            ))
            .with_field("users")),
            None => Ok(()),
        }
    }
}

fn admin(actor: &Actor, what: &str) -> DomainResult<()> {
    if actor.is_admin {
        Ok(())
    } else {
        Err(admin_only(what))
    }
}
