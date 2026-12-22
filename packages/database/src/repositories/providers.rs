//! `ProviderRepository`, `ModelRepository`, and `DeploymentRepository` on Postgres (`providers`,
//! `models`, `provider_deployments`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    Capabilities, Deployment, DeploymentRepository, DomainError, DomainResult, Model, ModelId,
    ModelParts, ModelRepository, OfferedModel, Provider, ProviderId, ProviderRepository, UserId,
};
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use crate::records::CapabilitiesRecord;
use crate::repositories::store::{PgStore, failed, int, invalid, json, record, uint};

/// The models user `$1` may use: every one of a connection for everyone, and those granted to
/// them.
const USABLE: &str = "(p.audience = 'everyone' OR EXISTS ( \
     SELECT 1 FROM model_grants g WHERE g.model_id = m.id AND g.user_id = $1))";

const MODELS: &str = "SELECT m.created_at, m.updated_at, m.context_window, m.max_output_tokens, \
     m.id, m.provider_id, m.available AND p.in_use AS available, m.remote_id, m.display_name, \
     m.capabilities FROM models m JOIN providers p ON p.id = m.provider_id";

#[derive(sqlx::FromRow)]
struct ModelRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    context_window: Option<i32>,
    max_output_tokens: Option<i32>,
    id: Uuid,
    provider_id: Uuid,
    available: bool,
    remote_id: String,
    display_name: String,
    capabilities: Value,
}

impl TryFrom<ModelRow> for Model {
    type Error = DomainError;

    fn try_from(row: ModelRow) -> DomainResult<Self> {
        let key = "database.models.capabilities.invalid";
        let capabilities: CapabilitiesRecord = record(row.capabilities, key)?;
        Ok(Self::restore(ModelParts {
            id: ModelId::new(row.id),
            provider_id: ProviderId::new(row.provider_id),
            remote_id: row.remote_id,
            display_name: row.display_name,
            available: row.available,
            context_window: uint(row.context_window),
            max_output_tokens: uint(row.max_output_tokens),
            capabilities: Capabilities::try_from(capabilities).map_err(invalid(key))?,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

#[async_trait]
impl ProviderRepository for PgStore {
    async fn register(&self, connections: &[Provider]) -> DomainResult<()> {
        let key = "database.providers.register.failed";
        let ids: Vec<Uuid> = connections.iter().map(|item| item.id().uuid()).collect();
        let keys: Vec<&str> = connections.iter().map(Provider::key).collect();
        let audiences: Vec<&str> = connections
            .iter()
            .map(|item| item.audience().as_str())
            .collect();
        let now = self.now();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        sqlx::query(
            "UPDATE providers SET in_use = false, updated_at = $2 \
             WHERE in_use AND id <> ALL($1)",
        )
        .bind(&ids)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        sqlx::query(
            "INSERT INTO providers (created_at, updated_at, id, in_use, key, audience) \
             SELECT $1, $1, u.id, true, u.key, u.audience \
             FROM UNNEST($2::uuid[], $3::text[], $4::text[]) AS u (id, key, audience) \
             ON CONFLICT (id) DO UPDATE SET updated_at = EXCLUDED.updated_at, in_use = true, \
             audience = EXCLUDED.audience",
        )
        .bind(now)
        .bind(&ids)
        .bind(&keys)
        .bind(&audiences)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))
    }
}

#[async_trait]
impl ModelRepository for PgStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Model>> {
        let sql = format!(
            "{MODELS} WHERE m.available AND p.in_use AND {USABLE} ORDER BY m.display_name, m.id"
        );
        let rows: Vec<ModelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.models.list.failed"))?;
        rows.into_iter().map(Model::try_from).collect()
    }

    async fn get(&self, user: UserId, id: ModelId) -> DomainResult<Option<Model>> {
        let sql = format!("{MODELS} WHERE m.id = $2 AND {USABLE}");
        let row: Option<ModelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.models.get.failed"))?;
        row.map(Model::try_from).transpose()
    }

    async fn all(&self) -> DomainResult<Vec<Model>> {
        let sql = format!("{MODELS} ORDER BY m.display_name, m.id");
        let rows: Vec<ModelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.models.all.failed"))?;
        rows.into_iter().map(Model::try_from).collect()
    }

    async fn sync(&self, provider: ProviderId, offered: Vec<OfferedModel>) -> DomainResult<()> {
        let key = "database.models.sync.failed";
        let now = self.now();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // The row lock serializes refreshes of one connection.
        let found: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM providers WHERE id = $1 FOR UPDATE")
                .bind(provider.uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(failed(key))?;
        if found.is_none() {
            return Err(DomainError::Internal {
                key: "database.models.sync.provider-missing".to_owned(),
                source: None,
            });
        }

        let mut batch = Batch::default();
        for model in offered {
            batch.ids.push(ModelId::generate().uuid());
            batch.remote_ids.push(model.remote_id);
            batch.names.push(model.display_name);
            batch.context_windows.push(int(model.context_window));
            batch.output_limits.push(int(model.max_output_tokens));
            batch
                .capabilities
                .push(json(CapabilitiesRecord::from(&model.capabilities)));
        }
        sqlx::query(
            "INSERT INTO models (created_at, updated_at, context_window, max_output_tokens, id, \
             provider_id, available, remote_id, display_name, capabilities) \
             SELECT $1, $1, u.context_window, u.max_output_tokens, u.id, $2, true, u.remote_id, \
             u.display_name, u.capabilities \
             FROM UNNEST($3::integer[], $4::integer[], $5::uuid[], $6::text[], $7::text[], \
             $8::jsonb[]) \
             AS u (context_window, max_output_tokens, id, remote_id, display_name, capabilities) \
             ON CONFLICT (provider_id, remote_id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             context_window = EXCLUDED.context_window, \
             max_output_tokens = EXCLUDED.max_output_tokens, available = true, \
             display_name = EXCLUDED.display_name, capabilities = EXCLUDED.capabilities",
        )
        .bind(now)
        .bind(provider.uuid())
        .bind(&batch.context_windows)
        .bind(&batch.output_limits)
        .bind(&batch.ids)
        .bind(&batch.remote_ids)
        .bind(&batch.names)
        .bind(&batch.capabilities)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        sqlx::query(
            "UPDATE models SET updated_at = $3, available = false \
             WHERE provider_id = $1 AND available AND remote_id <> ALL($2)",
        )
        .bind(provider.uuid())
        .bind(&batch.remote_ids)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        sqlx::query(
            "DELETE FROM models m WHERE m.provider_id = $1 AND NOT m.available \
             AND NOT EXISTS (SELECT 1 FROM chats c WHERE c.model_id = m.id) \
             AND NOT EXISTS (SELECT 1 FROM messages x WHERE x.model_id = m.id) \
             AND NOT EXISTS (SELECT 1 FROM projects p WHERE p.default_model_id = m.id) \
             AND NOT EXISTS (SELECT 1 FROM schedules s WHERE s.model_id = m.id) \
             AND NOT EXISTS (SELECT 1 FROM model_grants g WHERE g.model_id = m.id)",
        )
        .bind(provider.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))
    }
}

/// Columns of the models a refresh writes, one array per column (`UNNEST`).
#[derive(Default)]
struct Batch {
    ids: Vec<Uuid>,
    remote_ids: Vec<String>,
    names: Vec<String>,
    capabilities: Vec<Json<CapabilitiesRecord>>,
    context_windows: Vec<Option<i32>>,
    output_limits: Vec<Option<i32>>,
}

#[async_trait]
impl DeploymentRepository for PgStore {
    async fn name(&self, provider: ProviderId, id: &str) -> DomainResult<Option<String>> {
        sqlx::query_scalar(
            "SELECT name FROM provider_deployments WHERE provider_id = $1 AND id = $2",
        )
        .bind(provider.uuid())
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.provider-deployments.get.failed"))
    }

    async fn replace(&self, provider: ProviderId, list: Vec<Deployment>) -> DomainResult<()> {
        let key = "database.provider-deployments.replace.failed";
        let (ids, names): (Vec<String>, Vec<String>) = list
            .into_iter()
            .map(|deployment| (deployment.id, deployment.name))
            .unzip();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        sqlx::query("DELETE FROM provider_deployments WHERE provider_id = $1 AND id <> ALL($2)")
            .bind(provider.uuid())
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        sqlx::query(
            "INSERT INTO provider_deployments (updated_at, provider_id, id, name) \
             SELECT $1, $2, id, name FROM UNNEST($3::text[], $4::text[]) AS listed(id, name) \
             ON CONFLICT (provider_id, id) DO UPDATE SET name = EXCLUDED.name, \
             updated_at = EXCLUDED.updated_at",
        )
        .bind(self.now())
        .bind(provider.uuid())
        .bind(&ids)
        .bind(&names)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))
    }
}
