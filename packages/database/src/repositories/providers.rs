//! `ProviderRepository` and `ModelRepository` on Postgres (`providers`, `models`).

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    Audience, BaseUrl, Capabilities, CapabilityOverrides, Deployment, DeploymentRepository,
    DetectedModel, DomainError, DomainResult, Model, ModelId, ModelParts, ModelQuery,
    ModelRepository, Provider, ProviderId, ProviderParts, ProviderRepository, ProviderUsage,
    SyncReport, Tags, UserId,
};
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use crate::records::{CapabilitiesRecord, OverridesRecord};
use crate::repositories::store::{PgStore, failed, int, invalid, json, record, text, uint};

const PROVIDER_COLUMNS: &str = "created_at, updated_at, id, user_id, enabled, kind, preset, \
     name, base_url, api_key_sealed, api, headers_sealed, tags, audience";

/// The connections user `$1` may see: their own, and the shared ones they may use (shared with
/// everyone, or one of their models granted to them).
const VISIBLE: &str = "(p.user_id = $1 OR (p.shared AND (p.audience = 'everyone' OR EXISTS ( \
     SELECT 1 FROM model_grants g JOIN models gm ON gm.id = g.model_id \
     WHERE gm.provider_id = p.id AND g.user_id = $1))))";

/// The models user `$1` may use: those of their own connections, and the shared ones granted to
/// them (every model of a connection shared with everyone).
const USABLE: &str = "(m.user_id = $1 OR (m.shared AND (p.audience = 'everyone' OR EXISTS ( \
     SELECT 1 FROM model_grants g WHERE g.model_id = m.id AND g.user_id = $1))))";

/// An audience column.
fn audience(value: Option<&str>) -> DomainResult<Option<Audience>> {
    value
        .map(|value| text(value, "database.sharing.audience.invalid"))
        .transpose()
}

#[derive(sqlx::FromRow)]
struct ProviderRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    id: Uuid,
    user_id: Uuid,
    enabled: bool,
    kind: String,
    preset: String,
    name: String,
    base_url: String,
    api_key_sealed: Option<Vec<u8>>,
    api: Option<String>,
    headers_sealed: Option<Vec<u8>>,
    tags: Vec<String>,
    audience: Option<String>,
}

impl TryFrom<ProviderRow> for Provider {
    type Error = DomainError;

    fn try_from(row: ProviderRow) -> DomainResult<Self> {
        Ok(Self::restore(ProviderParts {
            id: ProviderId::new(row.id),
            user_id: UserId::new(row.user_id),
            kind: text(&row.kind, "database.providers.kind.invalid")?,
            preset: text(&row.preset, "database.providers.preset.invalid")?,
            api: row
                .api
                .as_deref()
                .map(|api| text(api, "database.providers.api.invalid"))
                .transpose()?,
            name: row.name,
            base_url: BaseUrl::restore(&row.base_url)?,
            api_key_sealed: row.api_key_sealed,
            headers_sealed: row.headers_sealed,
            tags: Tags::restore(row.tags),
            enabled: row.enabled,
            audience: audience(row.audience.as_deref())?,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

#[derive(sqlx::FromRow)]
struct ModelRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    context_window: Option<i32>,
    max_output_tokens: Option<i32>,
    id: Uuid,
    user_id: Uuid,
    provider_id: Uuid,
    enabled: bool,
    available: bool,
    remote_id: String,
    display_name: String,
    capabilities: Value,
    capability_overrides: Value,
    audience: Option<String>,
}

impl TryFrom<ModelRow> for Model {
    type Error = DomainError;

    fn try_from(row: ModelRow) -> DomainResult<Self> {
        let capabilities: CapabilitiesRecord =
            record(row.capabilities, "database.models.capabilities.invalid")?;
        let overrides: OverridesRecord = record(
            row.capability_overrides,
            "database.models.capability-overrides.invalid",
        )?;
        Ok(Self::restore(ModelParts {
            id: ModelId::new(row.id),
            user_id: UserId::new(row.user_id),
            provider_id: ProviderId::new(row.provider_id),
            remote_id: row.remote_id,
            display_name: row.display_name,
            enabled: row.enabled,
            available: row.available,
            context_window: uint(row.context_window),
            max_output_tokens: uint(row.max_output_tokens),
            capabilities: Capabilities::try_from(capabilities)
                .map_err(invalid("database.models.capabilities.invalid"))?,
            overrides: CapabilityOverrides::try_from(overrides)
                .map_err(invalid("database.models.capability-overrides.invalid"))?,
            audience: audience(row.audience.as_deref())?,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

#[async_trait]
impl ProviderRepository for PgStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Provider>> {
        let sql = format!(
            "SELECT {PROVIDER_COLUMNS} FROM providers p WHERE {VISIBLE} ORDER BY created_at, id"
        );
        let rows: Vec<ProviderRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.providers.list.failed"))?;
        rows.into_iter().map(Provider::try_from).collect()
    }

    async fn get(&self, user: UserId, id: ProviderId) -> DomainResult<Option<Provider>> {
        let sql =
            format!("SELECT {PROVIDER_COLUMNS} FROM providers p WHERE p.id = $2 AND {VISIBLE}");
        let row: Option<ProviderRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.providers.get.failed"))?;
        row.map(Provider::try_from).transpose()
    }

    async fn shared(&self) -> DomainResult<Vec<Provider>> {
        let sql = format!(
            "SELECT {PROVIDER_COLUMNS} FROM providers WHERE shared ORDER BY created_at, id"
        );
        let rows: Vec<ProviderRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.providers.shared.failed"))?;
        rows.into_iter().map(Provider::try_from).collect()
    }

    async fn get_shared(&self, id: ProviderId) -> DomainResult<Option<Provider>> {
        let sql = format!("SELECT {PROVIDER_COLUMNS} FROM providers WHERE id = $1 AND shared");
        let row: Option<ProviderRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.providers.get.failed"))?;
        row.map(Provider::try_from).transpose()
    }

    async fn take(&self, provider: &Provider, previous: UserId) -> DomainResult<bool> {
        // `ON UPDATE CASCADE` moves its models, deployments, grants, and every reference.
        let taken = sqlx::query(
            "UPDATE providers SET user_id = $3, updated_at = $4, enabled = $5, name = $6, \
             base_url = $7, api_key_sealed = $8, api = $9, headers_sealed = $10, tags = $11 \
             WHERE id = $1 AND user_id = $2 AND shared",
        )
        .bind(provider.id().uuid())
        .bind(previous.uuid())
        .bind(provider.user_id().uuid())
        .bind(provider.updated_at())
        .bind(provider.enabled())
        .bind(provider.name())
        .bind(provider.base_url().as_str())
        .bind(provider.api_key_sealed())
        .bind(provider.api().map(|api| api.as_str()))
        .bind(provider.headers_sealed())
        .bind(provider.tags().as_slice())
        .execute(self.pool())
        .await
        .map_err(failed("database.providers.take.failed"))?
        .rows_affected();
        Ok(taken > 0)
    }

    async fn share(&self, id: ProviderId, audience: Option<Audience>) -> DomainResult<()> {
        let fail = || failed("database.providers.share.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        if audience.is_none() {
            // Other users' references would name a personal model, which the keys refuse:
            // they go first, as a delete would clear them.
            let owner: Option<Uuid> =
                sqlx::query_scalar("SELECT user_id FROM providers WHERE id = $1 FOR UPDATE")
                    .bind(id.uuid())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(fail())?;
            let Some(owner) = owner else {
                return Ok(());
            };
            for statement in UNSHARE {
                sqlx::query(*statement)
                    .bind(id.uuid())
                    .bind(owner)
                    .execute(&mut *tx)
                    .await
                    .map_err(fail())?;
            }
        }
        sqlx::query("UPDATE providers SET shared = $2, audience = $3 WHERE id = $1")
            .bind(id.uuid())
            .bind(audience.is_some())
            .bind(audience.map(Audience::as_str))
            .execute(&mut *tx)
            .await
            .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn insert(&self, provider: &Provider) -> DomainResult<()> {
        sqlx::query(
            "INSERT INTO providers (created_at, updated_at, id, user_id, enabled, kind, preset, \
             name, base_url, api_key_sealed, api, headers_sealed, tags) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(provider.created_at())
        .bind(provider.updated_at())
        .bind(provider.id().uuid())
        .bind(provider.user_id().uuid())
        .bind(provider.enabled())
        .bind(provider.kind().as_str())
        .bind(provider.preset().as_str())
        .bind(provider.name())
        .bind(provider.base_url().as_str())
        .bind(provider.api_key_sealed())
        .bind(provider.api().map(|api| api.as_str()))
        .bind(provider.headers_sealed())
        .bind(provider.tags().as_slice())
        .execute(self.pool())
        .await
        .map_err(failed("database.providers.insert.failed"))?;
        Ok(())
    }

    async fn update(&self, provider: &Provider) -> DomainResult<()> {
        sqlx::query(
            "UPDATE providers SET updated_at = $3, enabled = $4, name = $5, base_url = $6, \
             api_key_sealed = $7, api = $8, headers_sealed = $9, tags = $10 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(provider.id().uuid())
        .bind(provider.user_id().uuid())
        .bind(provider.updated_at())
        .bind(provider.enabled())
        .bind(provider.name())
        .bind(provider.base_url().as_str())
        .bind(provider.api_key_sealed())
        .bind(provider.api().map(|api| api.as_str()))
        .bind(provider.headers_sealed())
        .bind(provider.tags().as_slice())
        .execute(self.pool())
        .await
        .map_err(failed("database.providers.update.failed"))?;
        Ok(())
    }

    async fn delete(&self, user: UserId, id: ProviderId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM providers WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.providers.delete.failed"))?
            .rows_affected();
        Ok(deleted > 0)
    }

    async fn usage(&self, user: UserId, id: ProviderId) -> DomainResult<ProviderUsage> {
        // The keys keep a row's model the row owner's or a shared one, so a personal
        // connection's models are named by its owner's rows only, and a shared one's by every
        // user's: all of them count.
        let row: UsageRow = sqlx::query_as(
            "SELECT \
             (SELECT count(*) FROM chats c JOIN models m ON m.id = c.model_id \
               WHERE m.user_id = $1 AND m.provider_id = $2) AS chats, \
             (SELECT count(*) FROM projects p JOIN models m ON m.id = p.default_model_id \
               WHERE m.user_id = $1 AND m.provider_id = $2) AS projects, \
             (SELECT count(*) FROM schedules s JOIN models m ON m.id = s.model_id \
               WHERE m.user_id = $1 AND m.provider_id = $2) AS schedules",
        )
        .bind(user.uuid())
        .bind(id.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.providers.usage.failed"))?;
        Ok(ProviderUsage {
            chats: unsigned(row.chats),
            projects: unsigned(row.projects),
            schedules: unsigned(row.schedules),
        })
    }
}

/// What unsharing connection `$1` of owner `$2` clears first: its grants, and other users'
/// references to it and its models.
const UNSHARE: &[&str] = &[
    "DELETE FROM model_grants g USING models m \
     WHERE m.id = g.model_id AND m.provider_id = $1 AND m.user_id = $2",
    "UPDATE projects SET default_model_id = NULL \
     WHERE default_model_id IN (SELECT id FROM models WHERE provider_id = $1) AND user_id <> $2",
    "UPDATE schedules SET model_id = NULL \
     WHERE model_id IN (SELECT id FROM models WHERE provider_id = $1) AND user_id <> $2",
    "UPDATE chats SET model_id = NULL \
     WHERE model_id IN (SELECT id FROM models WHERE provider_id = $1) AND user_id <> $2",
    "UPDATE messages SET model_id = NULL \
     WHERE model_id IN (SELECT id FROM models WHERE provider_id = $1) AND user_id <> $2",
    "UPDATE messages SET provider_id = NULL WHERE provider_id = $1 AND user_id <> $2",
];

/// The rows that name one of a connection's models.
#[derive(sqlx::FromRow)]
struct UsageRow {
    chats: i64,
    projects: i64,
    schedules: i64,
}

/// A `count(*)`, which is never negative.
fn unsigned(count: i64) -> u64 {
    u64::try_from(count).unwrap_or_default()
}

const MODEL_COLUMNS: &str = "m.created_at, m.updated_at, m.context_window, m.max_output_tokens, \
     m.id, m.user_id, m.provider_id, m.enabled, m.available, m.remote_id, m.display_name, \
     m.capabilities, m.capability_overrides, p.audience";

/// Columns of the models a refresh updates or inserts, one array per column (`UNNEST`).
#[derive(Default)]
struct Batch {
    ids: Vec<Uuid>,
    remote_ids: Vec<String>,
    names: Vec<String>,
    capabilities: Vec<Json<CapabilitiesRecord>>,
    context_windows: Vec<Option<i32>>,
    output_limits: Vec<Option<i32>>,
}

fn count(rows: usize) -> u32 {
    u32::try_from(rows).unwrap_or(u32::MAX)
}

/// A stored model's limits, for a refresh that keeps the ones the provider no longer reports.
#[derive(sqlx::FromRow)]
struct KnownRow {
    id: Uuid,
    remote_id: String,
    available: bool,
}

#[async_trait]
impl ModelRepository for PgStore {
    async fn list(&self, user: UserId, query: ModelQuery) -> DomainResult<Vec<Model>> {
        let sql = format!(
            "SELECT {MODEL_COLUMNS} FROM models m \
             JOIN providers p ON p.id = m.provider_id AND p.user_id = m.user_id \
             WHERE {USABLE} AND ($2::uuid IS NULL OR m.provider_id = $2) \
             AND (NOT $3 OR (m.enabled AND m.available AND p.enabled)) \
             ORDER BY m.provider_id, m.display_name, m.id"
        );
        let rows: Vec<ModelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(query.provider.map(ProviderId::uuid))
            .bind(query.usable)
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.models.list.failed"))?;
        rows.into_iter().map(Model::try_from).collect()
    }

    async fn get(&self, user: UserId, id: ModelId) -> DomainResult<Option<Model>> {
        let sql = format!(
            "SELECT {MODEL_COLUMNS} FROM models m \
             JOIN providers p ON p.id = m.provider_id AND p.user_id = m.user_id \
             WHERE m.id = $2 AND {USABLE}"
        );
        let row: Option<ModelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.models.get.failed"))?;
        row.map(Model::try_from).transpose()
    }

    async fn get_shared(&self, id: ModelId) -> DomainResult<Option<Model>> {
        let sql = format!(
            "SELECT {MODEL_COLUMNS} FROM models m \
             JOIN providers p ON p.id = m.provider_id AND p.user_id = m.user_id \
             WHERE m.id = $1 AND m.shared"
        );
        let row: Option<ModelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.models.get.failed"))?;
        row.map(Model::try_from).transpose()
    }

    async fn sync(
        &self,
        user: UserId,
        provider: ProviderId,
        remote: Vec<DetectedModel>,
        auto_enable: bool,
        keep: usize,
    ) -> DomainResult<SyncReport> {
        let now = self.now();
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(failed("database.models.sync.failed"))?;
        // The row lock serializes refreshes of one connection, so two of them never insert the
        // same remote model.
        let owned: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM providers WHERE id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(provider.uuid())
        .bind(user.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed("database.models.sync.failed"))?;
        if owned.is_none() {
            return Err(DomainError::Internal {
                key: "database.models.sync.provider-missing".to_owned(),
                source: None,
            });
        }
        let known: Vec<KnownRow> = sqlx::query_as(
            "SELECT id, remote_id, available FROM models WHERE provider_id = $1 AND user_id = $2",
        )
        .bind(provider.uuid())
        .bind(user.uuid())
        .fetch_all(&mut *tx)
        .await
        .map_err(failed("database.models.sync.failed"))?;
        let ids: HashMap<&str, Uuid> = known
            .iter()
            .map(|row| (row.remote_id.as_str(), row.id))
            .collect();

        // One statement per kind of change, whatever the number of models.
        let mut listed = Batch::default();
        let mut added = Batch::default();
        for detected in remote {
            let capabilities = json(CapabilitiesRecord::from(&detected.capabilities));
            let model = detected.remote;
            let batch = match ids.get(model.remote_id.as_str()) {
                Some(id) => {
                    listed.ids.push(*id);
                    &mut listed
                }
                None => {
                    added.ids.push(ModelId::generate().uuid());
                    added.remote_ids.push(model.remote_id);
                    added.names.push(model.display_name);
                    &mut added
                }
            };
            batch.capabilities.push(capabilities);
            batch.context_windows.push(int(model.context_window));
            batch.output_limits.push(int(model.max_output_tokens));
        }
        if !listed.ids.is_empty() {
            sqlx::query(
                "UPDATE models m SET updated_at = $2, available = true, \
                 capabilities = u.capabilities, \
                 context_window = COALESCE(u.context_window, m.context_window), \
                 max_output_tokens = COALESCE(u.max_output_tokens, m.max_output_tokens) \
                 FROM UNNEST($1::uuid[], $3::jsonb[], $4::integer[], $5::integer[]) \
                 AS u (id, capabilities, context_window, max_output_tokens) WHERE m.id = u.id",
            )
            .bind(&listed.ids)
            .bind(now)
            .bind(&listed.capabilities)
            .bind(&listed.context_windows)
            .bind(&listed.output_limits)
            .execute(&mut *tx)
            .await
            .map_err(failed("database.models.sync.failed"))?;
        }
        if !added.ids.is_empty() {
            sqlx::query(
                "INSERT INTO models (created_at, updated_at, context_window, max_output_tokens, \
                 id, user_id, provider_id, enabled, available, remote_id, display_name, \
                 capabilities, capability_overrides) \
                 SELECT $1, $1, u.context_window, u.max_output_tokens, u.id, $2, $3, $4, true, \
                 u.remote_id, u.display_name, u.capabilities, $5 \
                 FROM UNNEST($6::integer[], $7::integer[], $8::uuid[], $9::text[], $10::text[], \
                 $11::jsonb[]) \
                 AS u (context_window, max_output_tokens, id, remote_id, display_name, capabilities)",
            )
            .bind(now)
            .bind(user.uuid())
            .bind(provider.uuid())
            .bind(auto_enable)
            .bind(json(OverridesRecord::from(&CapabilityOverrides::default())))
            .bind(&added.context_windows)
            .bind(&added.output_limits)
            .bind(&added.ids)
            .bind(&added.remote_ids)
            .bind(&added.names)
            .bind(&added.capabilities)
            .execute(&mut *tx)
            .await
            .map_err(failed("database.models.sync.failed"))?;
        }

        let mut report = SyncReport {
            added: count(added.ids.len()),
            updated: count(listed.ids.len()),
            enabled: if auto_enable {
                count(added.ids.len())
            } else {
                0
            },
            ..SyncReport::default()
        };
        let still: HashSet<Uuid> = listed.ids.iter().copied().collect();
        let gone: Vec<Uuid> = known
            .iter()
            .filter(|row| row.available && !still.contains(&row.id))
            .map(|row| row.id)
            .collect();
        if !gone.is_empty() {
            sqlx::query("UPDATE models SET updated_at = $2, available = false WHERE id = ANY($1)")
                .bind(&gone)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(failed("database.models.sync.failed"))?;
            report.unavailable = count(gone.len());
        }
        let excess = (known.len() + added.ids.len()).saturating_sub(keep);
        if excess > 0 {
            sqlx::query(
                "DELETE FROM models WHERE id IN (SELECT m.id FROM models m \
                 WHERE m.provider_id = $1 AND m.user_id = $2 AND NOT m.available \
                 AND NOT m.enabled \
                 AND NOT EXISTS (SELECT 1 FROM chats c WHERE c.model_id = m.id) \
                 AND NOT EXISTS (SELECT 1 FROM messages x WHERE x.model_id = m.id) \
                 AND NOT EXISTS (SELECT 1 FROM projects p WHERE p.default_model_id = m.id) \
                 AND NOT EXISTS (SELECT 1 FROM schedules s WHERE s.model_id = m.id) \
                 ORDER BY m.updated_at, m.id LIMIT $3)",
            )
            .bind(provider.uuid())
            .bind(user.uuid())
            .bind(i64::try_from(excess).unwrap_or(i64::MAX))
            .execute(&mut *tx)
            .await
            .map_err(failed("database.models.sync.failed"))?;
        }
        tx.commit()
            .await
            .map_err(failed("database.models.sync.failed"))?;
        Ok(report)
    }

    async fn update(&self, model: &Model) -> DomainResult<()> {
        sqlx::query(
            "UPDATE models SET updated_at = $3, context_window = $4, max_output_tokens = $5, \
             enabled = $6, available = $7, display_name = $8, capabilities = $9, \
             capability_overrides = $10 WHERE id = $1 AND user_id = $2",
        )
        .bind(model.id().uuid())
        .bind(model.user_id().uuid())
        .bind(model.updated_at())
        .bind(int(model.context_window()))
        .bind(int(model.max_output_tokens()))
        .bind(model.enabled())
        .bind(model.available())
        .bind(model.display_name())
        .bind(json(CapabilitiesRecord::from(model.capabilities())))
        .bind(json(OverridesRecord::from(model.overrides())))
        .execute(self.pool())
        .await
        .map_err(failed("database.models.update.failed"))?;
        Ok(())
    }
}

#[async_trait]
impl DeploymentRepository for PgStore {
    async fn name(
        &self,
        user: UserId,
        provider: ProviderId,
        id: &str,
    ) -> DomainResult<Option<String>> {
        sqlx::query_scalar(
            "SELECT name FROM provider_deployments \
             WHERE provider_id = $1 AND user_id = $2 AND id = $3",
        )
        .bind(provider.uuid())
        .bind(user.uuid())
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.provider-deployments.get.failed"))
    }

    async fn replace(
        &self,
        user: UserId,
        provider: ProviderId,
        list: Vec<Deployment>,
    ) -> DomainResult<()> {
        let now = self.now();
        let (ids, names): (Vec<String>, Vec<String>) = list
            .into_iter()
            .map(|deployment| (deployment.id, deployment.name))
            .unzip();
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(failed("database.provider-deployments.replace.failed"))?;
        // Rows of ids the proxy no longer lists go; the connection's own row is the owner check.
        sqlx::query(
            "DELETE FROM provider_deployments \
             WHERE provider_id = $1 AND user_id = $2 AND id <> ALL($3)",
        )
        .bind(provider.uuid())
        .bind(user.uuid())
        .bind(&ids)
        .execute(&mut *tx)
        .await
        .map_err(failed("database.provider-deployments.replace.failed"))?;
        sqlx::query(
            "INSERT INTO provider_deployments (updated_at, provider_id, user_id, id, name) \
             SELECT $1, $2, $3, id, name FROM UNNEST($4::text[], $5::text[]) AS listed(id, name) \
             ON CONFLICT (provider_id, id) DO UPDATE SET name = EXCLUDED.name, \
             updated_at = EXCLUDED.updated_at",
        )
        .bind(now)
        .bind(provider.uuid())
        .bind(user.uuid())
        .bind(&ids)
        .bind(&names)
        .execute(&mut *tx)
        .await
        .map_err(failed("database.provider-deployments.replace.failed"))?;
        tx.commit()
            .await
            .map_err(failed("database.provider-deployments.replace.failed"))
    }
}
