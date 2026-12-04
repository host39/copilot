//! In-memory `GrantRepository`.

use async_trait::async_trait;

use crate::domains::access::{GrantRepository, UserGrants};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ModelId, ProviderId, ToolServerId, UserId};
use crate::testing::store::MemoryStore;

#[async_trait]
impl GrantRepository for MemoryStore {
    async fn user(&self, user: UserId) -> DomainResult<UserGrants> {
        let tables = self.tables();
        Ok(UserGrants {
            models: tables
                .model_grants
                .iter()
                .filter(|(_, grantee)| *grantee == user)
                .map(|(model, _)| *model)
                .collect(),
            servers: tables
                .server_grants
                .iter()
                .filter(|(_, grantee)| *grantee == user)
                .map(|(server, _)| *server)
                .collect(),
        })
    }

    async fn set_user(&self, user: UserId, grants: &UserGrants) -> DomainResult<()> {
        let mut tables = self.tables();
        // `CHECK (model_shared)` and `CHECK (tool_server_shared)`.
        let models_ok = grants.models.iter().all(|id| {
            tables
                .models
                .get(id)
                .is_some_and(|model| model.audience().is_some())
        });
        let servers_ok = grants.servers.iter().all(|id| {
            tables
                .tool_servers
                .get(id)
                .is_some_and(|server| server.shared())
        });
        if !models_ok || !servers_ok {
            return Err(refused());
        }
        tables.model_grants.retain(|(_, grantee)| *grantee != user);
        tables.server_grants.retain(|(_, grantee)| *grantee != user);
        tables
            .model_grants
            .extend(grants.models.iter().map(|model| (*model, user)));
        tables
            .server_grants
            .extend(grants.servers.iter().map(|server| (*server, user)));
        Ok(())
    }

    async fn provider(&self, provider: ProviderId) -> DomainResult<Vec<(UserId, ModelId)>> {
        let tables = self.tables();
        let mut grants: Vec<(UserId, ModelId)> = tables
            .model_grants
            .iter()
            .filter(|(model, _)| {
                tables
                    .models
                    .get(model)
                    .is_some_and(|stored| stored.provider_id() == provider)
            })
            .map(|(model, user)| (*user, *model))
            .collect();
        grants.sort();
        Ok(grants)
    }

    async fn set_provider(
        &self,
        provider: ProviderId,
        grants: &[(UserId, ModelId)],
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        let ok = grants.iter().all(|(_, id)| {
            tables
                .models
                .get(id)
                .is_some_and(|model| model.provider_id() == provider && model.audience().is_some())
        });
        if !ok {
            return Err(refused());
        }
        let models: Vec<ModelId> = tables
            .models
            .values()
            .filter(|model| model.provider_id() == provider)
            .map(|model| model.id())
            .collect();
        tables
            .model_grants
            .retain(|(model, _)| !models.contains(model));
        tables
            .model_grants
            .extend(grants.iter().map(|(user, model)| (*model, *user)));
        Ok(())
    }

    async fn server(&self, server: ToolServerId) -> DomainResult<Vec<UserId>> {
        let tables = self.tables();
        Ok(tables
            .server_grants
            .iter()
            .filter(|(id, _)| *id == server)
            .map(|(_, user)| *user)
            .collect())
    }

    async fn set_server(&self, server: ToolServerId, users: &[UserId]) -> DomainResult<()> {
        let mut tables = self.tables();
        if !tables
            .tool_servers
            .get(&server)
            .is_some_and(|stored| stored.shared())
        {
            return Err(refused());
        }
        tables.server_grants.retain(|(id, _)| *id != server);
        tables
            .server_grants
            .extend(users.iter().map(|user| (server, *user)));
        Ok(())
    }
}

/// What the database answers a grant of an item that is not shared.
fn refused() -> DomainError {
    DomainError::Internal {
        key: "testing.grants.check".to_owned(),
        source: None,
    }
}
