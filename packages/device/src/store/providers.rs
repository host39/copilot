//! The models and deployments of the person's own connections.

use async_trait::async_trait;
use copilot_core::{
    Deployment, DeploymentRepository, DomainError, DomainResult, Model, ModelId, ModelRepository,
    OfferedModel, Provider, ProviderId, ProviderRepository, UserId,
};
use copilot_records::CapabilitiesRecord;
use copilot_records::rows::ModelRow;
use copilot_records::values::int;
use rusqlite::params;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{fields, list, time};

const MODEL: &str = "SELECT m.created_at, m.updated_at, m.context_window, m.max_output_tokens, \
     m.id, m.provider_id, m.available AND p.in_use AS \"available [boolean]\", m.remote_id, \
     m.display_name, m.capabilities FROM models m JOIN providers p ON p.id = m.provider_id";

/// The same on every device, so a chat that was synchronized finds its model.
fn model_id(provider: ProviderId, remote_id: &str) -> Uuid {
    let mut digest = Sha256::new();
    digest.update(provider.uuid().as_bytes());
    digest.update(remote_id);
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest.finalize()[..16]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid()
}

#[async_trait]
impl ProviderRepository for Store {
    async fn register(&self, connections: &[Provider]) -> DomainResult<()> {
        let ids = list(connections.iter().map(Provider::id));
        let now = time(self.clock.now());
        self.write_quietly("device.providers.register.failed", move |db| {
            db.execute(
                "UPDATE providers SET in_use = false, updated_at = ?2 WHERE in_use \
                 AND id NOT IN (SELECT value FROM json_each(?1))",
                [&ids, &now],
            )?;
            db.execute(
                "INSERT INTO providers (created_at, updated_at, id, in_use) \
                 SELECT ?2, ?2, value, true FROM json_each(?1) WHERE true \
                 ON CONFLICT (id) DO UPDATE SET updated_at = excluded.updated_at, in_use = true",
                [&ids, &now],
            )?;
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl ModelRepository for Store {
    async fn list(&self, _user: UserId) -> DomainResult<Vec<Model>> {
        let rows: Vec<ModelRow> = self
            .read("device.models.list.failed", |db| {
                let sql =
                    format!("{MODEL} WHERE m.available AND p.in_use ORDER BY m.display_name, m.id");
                db.all(&sql, [])
            })
            .await?;
        rows.into_iter().map(Model::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: ModelId) -> DomainResult<Option<Model>> {
        let row: Option<ModelRow> = self
            .read("device.models.get.failed", move |db| {
                db.one(&format!("{MODEL} WHERE m.id = ?1"), [id.to_string()])
            })
            .await?;
        row.map(Model::try_from).transpose()
    }

    async fn all(&self) -> DomainResult<Vec<Model>> {
        let rows: Vec<ModelRow> = self
            .read("device.models.all.failed", |db| {
                db.all(&format!("{MODEL} ORDER BY m.display_name, m.id"), [])
            })
            .await?;
        rows.into_iter().map(Model::try_from).collect()
    }

    async fn sync(&self, provider: ProviderId, offered: Vec<OfferedModel>) -> DomainResult<()> {
        let now = self.clock.now();
        self.write_quietly("device.models.sync.failed", move |db| {
            let id = provider.to_string();
            let sql = "SELECT EXISTS (SELECT 1 FROM providers WHERE id = ?1)";
            if db.value(sql, [&id])? != Some(true) {
                return Err(DomainError::Internal {
                    key: "device.models.sync.provider-missing".to_owned(),
                    source: None,
                }
                .into());
            }
            let remote_ids = list(offered.iter().map(|model| &model.remote_id));
            for model in offered {
                let row = ModelRow {
                    created_at: now,
                    updated_at: now,
                    context_window: int(model.context_window),
                    max_output_tokens: int(model.max_output_tokens),
                    id: model_id(provider, &model.remote_id),
                    provider_id: provider.uuid(),
                    available: true,
                    remote_id: model.remote_id,
                    display_name: model.display_name,
                    capabilities: serde_json::to_value(CapabilitiesRecord::from(
                        &model.capabilities,
                    ))?,
                };
                let columns = [
                    "updated_at",
                    "context_window",
                    "max_output_tokens",
                    "available",
                    "display_name",
                    "capabilities",
                ];
                db.upsert("models", "id", &fields(row)?, &columns)?;
            }
            db.execute(
                "UPDATE models SET updated_at = ?3, available = false WHERE provider_id = ?1 \
                 AND available AND remote_id NOT IN (SELECT value FROM json_each(?2))",
                [&id, &remote_ids, &time(now)],
            )?;
            db.execute(
                "DELETE FROM models WHERE provider_id = ?1 AND NOT available \
                 AND id NOT IN (SELECT model_id FROM chats WHERE model_id IS NOT NULL \
                   UNION SELECT model_id FROM messages WHERE model_id IS NOT NULL \
                   UNION SELECT default_model_id FROM projects WHERE default_model_id IS NOT NULL \
                   UNION SELECT model_id FROM schedules WHERE model_id IS NOT NULL)",
                [&id],
            )?;
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl DeploymentRepository for Store {
    async fn name(&self, provider: ProviderId, id: &str) -> DomainResult<Option<String>> {
        let id = id.to_owned();
        self.read("device.provider-deployments.get.failed", move |db| {
            db.value(
                "SELECT name FROM provider_deployments WHERE provider_id = ?1 AND id = ?2",
                [provider.to_string(), id],
            )
        })
        .await
    }

    async fn replace(
        &self,
        provider: ProviderId,
        deployments: Vec<Deployment>,
    ) -> DomainResult<()> {
        let key = "device.provider-deployments.replace.failed";
        self.write_quietly(key, move |db| {
            let provider = provider.to_string();
            let sql = "DELETE FROM provider_deployments WHERE provider_id = ?1";
            db.execute(sql, [&provider])?;
            for deployment in deployments {
                db.execute(
                    "INSERT OR REPLACE INTO provider_deployments (provider_id, id, name) \
                     VALUES (?1, ?2, ?3)",
                    params![provider, deployment.id, deployment.name],
                )?;
            }
            Ok(())
        })
        .await
    }
}
