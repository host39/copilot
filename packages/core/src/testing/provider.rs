//! In-memory `ProviderRepository`, `ModelRepository`, and `DeploymentRepository`, and shortcuts
//! for connections in tests.

use std::collections::HashSet;

use async_trait::async_trait;

use crate::domains::access::Audience;
use crate::domains::provider::{
    Capabilities, Connections, DeploymentRepository, Model, ModelParts, ModelRepository,
    NewProvider, OfferedModel, Preset, Provider, ProviderRepository,
};
use crate::ports::llm_gateway::{Deployment, RemoteModel};
use crate::shared::actor::Actor;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ModelId, ProviderId, UserId};
use crate::shared::net::NetworkScope;
use crate::testing::store::{MemoryStore, Tables};

/// A connection of the providers file that may reach private addresses.
pub fn define(input: NewProvider) -> Provider {
    Provider::define(input, NetworkScope::Private).expect("a valid connection")
}

/// One connection, `openai` with the key `sk-1`, whose models are granted user by user
/// ([`own_model`]), so tests can tell users apart.
pub fn connections() -> Connections {
    let provider = define(NewProvider {
        name: Some("OpenAI".to_owned()),
        api_key: Some("sk-1".to_owned()),
        audience: Audience::Selected,
        ..NewProvider::new("openai", Preset::OpenAi)
    });
    Connections::new(vec![provider], None).expect("one connection")
}

/// The model `remote` of the first of `connections`, granted to `caller`. It replaces
/// the models offered before.
pub async fn own_model(
    store: &MemoryStore,
    connections: &Connections,
    caller: &Actor,
    remote: RemoteModel,
) -> ModelId {
    let key = connections.all()[0].key().to_owned();
    let (_, models) = connect(store, connections, &key, &[remote]).await;
    store
        .tables()
        .model_grants
        .insert((models[0], caller.user_id));
    models[0]
}

/// Puts `connections` in use and makes `listed` the models the one named `key` offers, as a
/// refresh would. Returns that connection's id and its models in the order given.
pub async fn connect(
    store: &MemoryStore,
    connections: &Connections,
    key: &str,
    listed: &[RemoteModel],
) -> (ProviderId, Vec<ModelId>) {
    let provider = connections
        .all()
        .into_iter()
        .find(|provider| provider.key() == key)
        .expect("a defined connection");
    store
        .register(&connections.all())
        .await
        .expect("registered connections");
    let offered = listed
        .iter()
        .map(|remote| OfferedModel {
            remote_id: remote.remote_id.clone(),
            display_name: remote.display_name.clone(),
            context_window: remote.context_window,
            max_output_tokens: remote.max_output_tokens,
            capabilities: Capabilities::defaults(provider.preset(), remote),
        })
        .collect();
    store
        .sync(provider.id(), offered)
        .await
        .expect("synced models");
    let models = store.all().await.expect("models");
    let ids = listed
        .iter()
        .map(|remote| {
            models
                .iter()
                .find(|model| {
                    model.provider_id() == provider.id() && model.remote_id() == remote.remote_id
                })
                .expect("a synced model")
                .id()
        })
        .collect();
    (provider.id(), ids)
}

#[async_trait]
impl ProviderRepository for MemoryStore {
    async fn register(&self, connections: &[Provider]) -> DomainResult<()> {
        let mut tables = self.tables();
        for row in tables.providers.values_mut() {
            row.in_use = false;
        }
        for provider in connections {
            let row = tables.providers.entry(provider.id()).or_default();
            row.in_use = true;
            row.audience = Some(provider.audience());
        }
        Ok(())
    }
}

#[async_trait]
impl DeploymentRepository for MemoryStore {
    async fn name(&self, provider: ProviderId, id: &str) -> DomainResult<Option<String>> {
        Ok(self
            .tables()
            .deployments
            .get(&(provider, id.to_owned()))
            .cloned())
    }

    async fn replace(&self, provider: ProviderId, list: Vec<Deployment>) -> DomainResult<()> {
        let mut tables = self.tables();
        tables
            .deployments
            .retain(|(connection, _), _| *connection != provider);
        for deployment in list {
            tables
                .deployments
                .insert((provider, deployment.id), deployment.name);
        }
        Ok(())
    }
}

#[async_trait]
impl ModelRepository for MemoryStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Model>> {
        let tables = self.tables();
        Ok(tables.read_models(|model| model.available() && tables.usable_model(user, model)))
    }

    async fn get(&self, user: UserId, id: ModelId) -> DomainResult<Option<Model>> {
        let tables = self.tables();
        Ok(tables
            .read_models(|model| model.id() == id && tables.usable_model(user, model))
            .pop())
    }

    async fn all(&self) -> DomainResult<Vec<Model>> {
        Ok(self.tables().read_models(|_| true))
    }

    async fn sync(&self, provider: ProviderId, offered: Vec<OfferedModel>) -> DomainResult<()> {
        let now = self.now();
        let mut tables = self.tables();
        if !tables.providers.contains_key(&provider) {
            return Err(DomainError::Internal {
                key: "testing.models.sync.provider-missing".to_owned(),
                source: None,
            });
        }
        let mut kept = HashSet::new();
        for model in offered {
            let before = tables
                .models
                .values()
                .find(|stored| {
                    stored.provider_id() == provider && stored.remote_id() == model.remote_id
                })
                .map(|stored| (stored.id(), stored.created_at()));
            let (id, created_at) = before.unwrap_or_else(|| (ModelId::generate(), now));
            kept.insert(id);
            tables.models.insert(
                id,
                Model::restore(ModelParts {
                    id,
                    provider_id: provider,
                    remote_id: model.remote_id,
                    display_name: model.display_name,
                    available: true,
                    context_window: model.context_window,
                    max_output_tokens: model.max_output_tokens,
                    capabilities: model.capabilities,
                    created_at,
                    updated_at: now,
                }),
            );
        }
        let gone: Vec<Model> = tables
            .models
            .values()
            .filter(|model| model.provider_id() == provider && !kept.contains(&model.id()))
            .cloned()
            .collect();
        for model in gone {
            if tables.names_model(model.id()) {
                let id = model.id();
                tables.models.insert(id, with_available(&model, false));
            } else {
                tables.models.remove(&model.id());
            }
        }
        Ok(())
    }
}

impl Tables {
    /// The models that `wanted` picks, as a read returns them: unavailable while their
    /// connection is not in use, by display name.
    fn read_models(&self, wanted: impl Fn(&Model) -> bool) -> Vec<Model> {
        let mut models: Vec<Model> = self
            .models
            .values()
            .map(|model| {
                let in_use = self
                    .providers
                    .get(&model.provider_id())
                    .is_some_and(|row| row.in_use);
                with_available(model, model.available() && in_use)
            })
            .filter(|model| wanted(model))
            .collect();
        models.sort_by(|left, right| {
            (left.display_name(), left.id()).cmp(&(right.display_name(), right.id()))
        });
        models
    }

    fn names_model(&self, id: ModelId) -> bool {
        self.chats.values().any(|chat| chat.model_id() == Some(id))
            || self
                .messages
                .values()
                .any(|message| message.model_id() == Some(id))
            || self
                .personas
                .values()
                .any(|persona| persona.default_model_id() == Some(id))
            || self
                .schedules
                .values()
                .any(|schedule| schedule.model_id() == Some(id))
            || self.model_grants.iter().any(|(model, _)| *model == id)
    }
}

fn with_available(model: &Model, available: bool) -> Model {
    Model::restore(ModelParts {
        id: model.id(),
        provider_id: model.provider_id(),
        remote_id: model.remote_id().to_owned(),
        display_name: model.display_name().to_owned(),
        available,
        context_window: model.context_window(),
        max_output_tokens: model.max_output_tokens(),
        capabilities: model.capabilities().clone(),
        created_at: model.created_at(),
        updated_at: model.updated_at(),
    })
}
