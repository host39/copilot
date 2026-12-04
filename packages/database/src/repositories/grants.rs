//! `GrantRepository` on Postgres (`model_grants`, `tool_server_grants`). The keys accept shared
//! models and tool servers only (`CHECK (model_shared)`, `CHECK (tool_server_shared)`), and the
//! `reference_owner` trigger fills each row's owner key.

use async_trait::async_trait;
use copilot_core::{
    DomainResult, GrantRepository, ModelId, ProviderId, ToolServerId, UserGrants, UserId,
};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

#[async_trait]
impl GrantRepository for PgStore {
    async fn user(&self, user: UserId) -> DomainResult<UserGrants> {
        let (models, servers): (Vec<Uuid>, Vec<Uuid>) = tokio::try_join!(
            sqlx::query_scalar(
                "SELECT model_id FROM model_grants WHERE user_id = $1 ORDER BY model_id"
            )
            .bind(user.uuid())
            .fetch_all(self.pool()),
            sqlx::query_scalar(
                "SELECT tool_server_id FROM tool_server_grants WHERE user_id = $1 \
                 ORDER BY tool_server_id"
            )
            .bind(user.uuid())
            .fetch_all(self.pool()),
        )
        .map_err(failed("database.grants.user.failed"))?;
        Ok(UserGrants {
            models: models.into_iter().map(ModelId::new).collect(),
            servers: servers.into_iter().map(ToolServerId::new).collect(),
        })
    }

    async fn set_user(&self, user: UserId, grants: &UserGrants) -> DomainResult<()> {
        let fail = || failed("database.grants.set-user.failed");
        let now = self.now();
        let models: Vec<Uuid> = grants.models.iter().map(|id| id.uuid()).collect();
        let servers: Vec<Uuid> = grants.servers.iter().map(|id| id.uuid()).collect();
        let mut tx = self.pool().begin().await.map_err(fail())?;
        sqlx::query("DELETE FROM model_grants WHERE user_id = $1")
            .bind(user.uuid())
            .execute(&mut *tx)
            .await
            .map_err(fail())?;
        sqlx::query("DELETE FROM tool_server_grants WHERE user_id = $1")
            .bind(user.uuid())
            .execute(&mut *tx)
            .await
            .map_err(fail())?;
        sqlx::query(
            "INSERT INTO model_grants (created_at, model_id, user_id) \
             SELECT $1, model, $2 FROM UNNEST($3::uuid[]) AS model",
        )
        .bind(now)
        .bind(user.uuid())
        .bind(&models)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        sqlx::query(
            "INSERT INTO tool_server_grants (created_at, tool_server_id, user_id) \
             SELECT $1, server, $2 FROM UNNEST($3::uuid[]) AS server",
        )
        .bind(now)
        .bind(user.uuid())
        .bind(&servers)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn provider(&self, provider: ProviderId) -> DomainResult<Vec<(UserId, ModelId)>> {
        let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT g.user_id, g.model_id FROM model_grants g \
             JOIN models m ON m.id = g.model_id WHERE m.provider_id = $1 \
             ORDER BY g.user_id, g.model_id",
        )
        .bind(provider.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.grants.provider.failed"))?;
        Ok(rows
            .into_iter()
            .map(|(user, model)| (UserId::new(user), ModelId::new(model)))
            .collect())
    }

    async fn set_provider(
        &self,
        provider: ProviderId,
        grants: &[(UserId, ModelId)],
    ) -> DomainResult<()> {
        let fail = || failed("database.grants.set-provider.failed");
        let users: Vec<Uuid> = grants.iter().map(|(user, _)| user.uuid()).collect();
        let models: Vec<Uuid> = grants.iter().map(|(_, model)| model.uuid()).collect();
        let mut tx = self.pool().begin().await.map_err(fail())?;
        sqlx::query(
            "DELETE FROM model_grants g USING models m \
             WHERE m.id = g.model_id AND m.provider_id = $1",
        )
        .bind(provider.uuid())
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        // Only the connection's own models: another id inserts nothing.
        sqlx::query(
            "INSERT INTO model_grants (created_at, model_id, user_id) \
             SELECT $1, rows.model, rows.grantee \
             FROM UNNEST($3::uuid[], $4::uuid[]) AS rows (grantee, model) \
             JOIN models m ON m.id = rows.model AND m.provider_id = $2",
        )
        .bind(self.now())
        .bind(provider.uuid())
        .bind(&users)
        .bind(&models)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn server(&self, server: ToolServerId) -> DomainResult<Vec<UserId>> {
        let rows: Vec<Uuid> = sqlx::query_scalar(
            "SELECT user_id FROM tool_server_grants WHERE tool_server_id = $1 ORDER BY user_id",
        )
        .bind(server.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.grants.server.failed"))?;
        Ok(rows.into_iter().map(UserId::new).collect())
    }

    async fn set_server(&self, server: ToolServerId, users: &[UserId]) -> DomainResult<()> {
        let fail = || failed("database.grants.set-server.failed");
        let users: Vec<Uuid> = users.iter().map(|user| user.uuid()).collect();
        let mut tx = self.pool().begin().await.map_err(fail())?;
        sqlx::query("DELETE FROM tool_server_grants WHERE tool_server_id = $1")
            .bind(server.uuid())
            .execute(&mut *tx)
            .await
            .map_err(fail())?;
        sqlx::query(
            "INSERT INTO tool_server_grants (created_at, tool_server_id, user_id) \
             SELECT $1, $2, grantee FROM UNNEST($3::uuid[]) AS grantee",
        )
        .bind(self.now())
        .bind(server.uuid())
        .bind(&users)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }
}
