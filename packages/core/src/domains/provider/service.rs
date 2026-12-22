//! The connections of the providers file: which models they offer, and how reading each
//! provider's list went.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Utc};
use futures_util::future::join_all;

use crate::domains::access::admin_only;
use crate::domains::provider::capabilities::Capabilities;
use crate::domains::provider::entities::{Connections, Model, Provider};
use crate::domains::provider::ports::{ModelRepository, OfferedModel, ProviderRepository};
use crate::ports::clock::Clock;
use crate::ports::llm_gateway::{LlmGateway, RemoteModel};
use crate::shared::actor::Actor;
use crate::shared::constants::{MAX_MODELS_PER_PROVIDER, MODEL_ID_MAX_CHARS, NAME_MAX_CHARS};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::ProviderId;

/// Code of a model list that cannot be used.
const BAD_LIST: &str = "PROVIDER_BAD_RESPONSE";

/// How the last read of a provider's model list went.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderStatus {
    pub checked_at: DateTime<Utc>,
    /// What went wrong, in words an administrator can act on; `None` when it worked.
    pub error: Option<String>,
}

/// A connection as administrators see it. It says whether a key is set, never which.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderDetails {
    pub provider: Provider,
    /// `None` until its list was read once since the server started.
    pub status: Option<ProviderStatus>,
    /// Its models, available or not, by display name.
    pub models: Vec<Model>,
}

#[derive(Clone)]
pub struct ProviderService {
    providers: Arc<dyn ProviderRepository>,
    models: Arc<dyn ModelRepository>,
    gateway: Arc<dyn LlmGateway>,
    clock: Arc<dyn Clock>,
    connections: Connections,
    status: Arc<Mutex<HashMap<ProviderId, ProviderStatus>>>,
}

impl ProviderService {
    pub fn new(
        providers: Arc<dyn ProviderRepository>,
        models: Arc<dyn ModelRepository>,
        gateway: Arc<dyn LlmGateway>,
        clock: Arc<dyn Clock>,
        connections: Connections,
    ) -> Self {
        Self {
            providers,
            models,
            gateway,
            clock,
            connections,
            status: Arc::default(),
        }
    }

    /// Whether the providers file has a connection, so there is AI to offer.
    pub fn configured(&self) -> bool {
        !self.connections.is_empty()
    }

    /// Makes the file's connections the ones in use. Call once at startup, before anything
    /// reads models.
    pub async fn register(&self) -> DomainResult<()> {
        self.providers.register(&self.connections.all()).await
    }

    /// Reads every provider's model list again. A failure is logged and kept for
    /// [`ProviderService::list`]; it never affects the other connections.
    pub async fn refresh(&self) {
        join_all(self.connections.all().iter().map(|provider| async {
            let error = self.read(provider).await.err();
            if let Some(error) = &error {
                tracing::warn!(
                    connection = provider.key(),
                    code = error.code(),
                    error = %error,
                    "core.providers.refresh.failed"
                );
            } else {
                tracing::info!(connection = provider.key(), "core.providers.refreshed");
            }
            let status = ProviderStatus {
                checked_at: self.clock.now(),
                error: error.map(|error| match error {
                    DomainError::Internal { .. } => "Copilot could not save its models.".to_owned(),
                    error => error.to_string(),
                }),
            };
            self.status
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(provider.id(), status);
        }))
        .await;
    }

    /// Every connection, in the file's order. Administrators only.
    pub async fn list(&self, actor: &Actor) -> DomainResult<Vec<ProviderDetails>> {
        if !actor.is_admin {
            return Err(admin_only("provider connections"));
        }
        let models = self.models.all().await?;
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .connections
            .all()
            .iter()
            .map(|provider| ProviderDetails {
                provider: provider.clone(),
                status: status.get(&provider.id()).cloned(),
                models: models
                    .iter()
                    .filter(|model| model.provider_id() == provider.id())
                    .cloned()
                    .collect(),
            })
            .collect())
    }

    /// Reads one provider's list and stores what the connection offers: the models the file
    /// permits, listed or not (some servers list only what they have loaded), else every listed
    /// one. When the list cannot be read, the permitted models are still offered, with what
    /// was detected before.
    async fn read(&self, provider: &Provider) -> DomainResult<()> {
        let listed = match self.gateway.models(&provider.target()).await {
            Ok(listed) => check(listed),
            Err(error) => Err(error),
        };
        let (listed, failed) = match listed {
            Ok(listed) => (listed, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        if provider.models().is_empty() {
            if let Some(error) = failed {
                return Err(error);
            }
            let offered = listed
                .iter()
                .map(|remote| offered(provider, remote))
                .collect();
            return self.models.sync(provider.id(), offered).await;
        }
        let known: Vec<Model> = if failed.is_some() {
            self.models.all().await?
        } else {
            Vec::new()
        };
        let permitted = provider
            .models()
            .iter()
            .map(|rule| {
                if let Some(remote) = listed
                    .iter()
                    .find(|remote| remote.remote_id == rule.remote_id)
                {
                    return offered(provider, remote);
                }
                let mut model = offered(
                    provider,
                    &RemoteModel {
                        remote_id: rule.remote_id.clone(),
                        ..RemoteModel::default()
                    },
                );
                if let Some(before) = known.iter().find(|model| {
                    model.provider_id() == provider.id() && model.remote_id() == rule.remote_id
                }) {
                    model.capabilities = before.capabilities().clone();
                    model.context_window = model.context_window.or(before.context_window());
                    model.max_output_tokens =
                        model.max_output_tokens.or(before.max_output_tokens());
                    if rule.display_name.is_none() {
                        before.display_name().clone_into(&mut model.display_name);
                    }
                }
                model
            })
            .collect();
        self.models.sync(provider.id(), permitted).await?;
        failed.map_or(Ok(()), Err)
    }
}

/// A listed model with the file's name and limits on top.
fn offered(provider: &Provider, remote: &RemoteModel) -> OfferedModel {
    let rule = provider.rule(&remote.remote_id);
    let listed = Some(remote.display_name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or(&remote.remote_id);
    OfferedModel {
        remote_id: remote.remote_id.clone(),
        display_name: rule
            .and_then(|rule| rule.display_name.clone())
            .unwrap_or_else(|| listed.chars().take(NAME_MAX_CHARS).collect()),
        context_window: rule
            .and_then(|rule| rule.context_window)
            .or(remote.context_window),
        max_output_tokens: rule
            .and_then(|rule| rule.max_output_tokens)
            .or(remote.max_output_tokens),
        capabilities: Capabilities::defaults(provider.preset(), remote),
    }
}

/// A list with trimmed ids, without blank and repeated ones. A list of more than
/// `MAX_MODELS_PER_PROVIDER` models, or an id longer than `MODEL_ID_MAX_CHARS`, is refused.
fn check(listed: Vec<RemoteModel>) -> DomainResult<Vec<RemoteModel>> {
    if listed.len() > MAX_MODELS_PER_PROVIDER {
        return Err(DomainError::upstream(
            format!("The provider listed more than {MAX_MODELS_PER_PROVIDER} models."),
            BAD_LIST,
        ));
    }
    let mut seen = HashSet::new();
    let mut models = Vec::with_capacity(listed.len());
    for mut remote in listed {
        remote.remote_id = remote.remote_id.trim().to_owned();
        if remote.remote_id.chars().count() > MODEL_ID_MAX_CHARS {
            return Err(DomainError::upstream(
                format!(
                    "The provider listed a model id longer than {MODEL_ID_MAX_CHARS} characters."
                ),
                BAD_LIST,
            ));
        }
        if !remote.remote_id.is_empty() && seen.insert(remote.remote_id.clone()) {
            models.push(remote);
        }
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::provider::entities::{ModelRule, NewProvider};
    use crate::domains::provider::values::Preset;
    use crate::testing::{
        FixedClock, MemoryStore, ScriptedGateway, actor, admin, define, remote_model,
    };

    struct Fixture {
        service: ProviderService,
        gateway: Arc<ScriptedGateway>,
        store: Arc<MemoryStore>,
    }

    async fn fixture(providers: Vec<NewProvider>) -> Fixture {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        let gateway = Arc::new(ScriptedGateway::new());
        let providers = providers.into_iter().map(define).collect();
        let service = ProviderService::new(
            store.clone(),
            store.clone(),
            gateway.clone(),
            clock,
            Connections::new(providers, None).unwrap(),
        );
        service.register().await.unwrap();
        Fixture {
            service,
            gateway,
            store,
        }
    }

    impl Fixture {
        async fn available(&self) -> Vec<String> {
            self.store
                .all()
                .await
                .unwrap()
                .into_iter()
                .filter(Model::available)
                .map(|model| model.remote_id().to_owned())
                .collect()
        }

        async fn error(&self) -> Option<String> {
            let details = self.service.list(&admin()).await.unwrap();
            details[0].status.clone().expect("read once").error
        }
    }

    fn rejected() -> DomainError {
        DomainError::upstream("Key rejected.", "PROVIDER_AUTH")
    }

    #[tokio::test]
    async fn without_a_model_list_every_listed_model_is_offered() {
        let f = fixture(vec![NewProvider::new("a", Preset::OpenAi)]).await;
        assert!(f.service.configured());
        f.gateway.push_models(vec![
            remote_model("one"),
            remote_model(" two "),
            remote_model("two"),
        ]);
        f.service.refresh().await;
        assert_eq!(f.available().await, ["one", "two"]);
        assert_eq!(f.error().await, None);

        f.gateway.push_error(rejected());
        f.service.refresh().await;
        assert_eq!(
            f.available().await,
            ["one", "two"],
            "a failure changes nothing"
        );
        assert_eq!(f.error().await.as_deref(), Some("Key rejected."));

        f.gateway.push_models(vec![remote_model("two")]);
        f.service.refresh().await;
        assert_eq!(f.available().await, ["two"]);
        assert_eq!(f.error().await, None);
    }

    #[tokio::test]
    async fn only_permitted_models_are_offered_with_the_files_names_and_limits() {
        let f = fixture(vec![NewProvider {
            models: vec![
                ModelRule {
                    display_name: Some("Best".to_owned()),
                    context_window: Some(1_000),
                    ..ModelRule::new("one")
                },
                ModelRule::new("unlisted"),
            ],
            ..NewProvider::new("a", Preset::OpenAi)
        }])
        .await;
        let mut one = remote_model("one");
        one.context_window = Some(9_000);
        one.max_output_tokens = Some(500);
        f.gateway.push_models(vec![one, remote_model("hidden")]);
        f.service.refresh().await;
        assert_eq!(f.available().await, ["one", "unlisted"]);
        let best = f.store.all().await.unwrap()[0].clone();
        assert_eq!(best.display_name(), "Best");
        assert_eq!(best.context_window(), Some(1_000));
        assert_eq!(best.max_output_tokens(), Some(500));

        // A provider that is down keeps what it reported before.
        f.gateway.push_error(rejected());
        f.service.refresh().await;
        assert_eq!(f.store.all().await.unwrap()[0], best);
        assert_eq!(f.error().await.as_deref(), Some("Key rejected."));
    }

    #[tokio::test]
    async fn permitted_models_work_when_the_provider_never_answered() {
        let f = fixture(vec![NewProvider {
            models: vec![ModelRule::new("one")],
            ..NewProvider::new("a", Preset::OpenAi)
        }])
        .await;
        f.gateway.push_error(rejected());
        f.service.refresh().await;
        assert_eq!(f.available().await, ["one"]);
    }

    #[tokio::test]
    async fn refuses_lists_that_cannot_be_stored() {
        let f = fixture(vec![NewProvider::new("a", Preset::OpenAi)]).await;
        let many = (0..=MAX_MODELS_PER_PROVIDER)
            .map(|index| remote_model(&format!("m{index}")))
            .collect();
        f.gateway.push_models(many);
        f.service.refresh().await;
        assert!(f.error().await.unwrap().contains("more than"));
        f.gateway
            .push_models(vec![remote_model(&"m".repeat(MODEL_ID_MAX_CHARS + 1))]);
        f.service.refresh().await;
        assert!(f.error().await.unwrap().contains("longer than"));
        assert!(f.available().await.is_empty());
    }

    #[tokio::test]
    async fn a_connection_that_left_the_file_offers_nothing() {
        let f = fixture(vec![NewProvider::new("a", Preset::OpenAi)]).await;
        f.gateway.push_models(vec![remote_model("one")]);
        f.service.refresh().await;
        f.store.register(&[]).await.unwrap();
        assert!(f.available().await.is_empty());
        f.service.register().await.unwrap();
        assert_eq!(f.available().await, ["one"], "it returned");
    }

    #[tokio::test]
    async fn only_administrators_see_connections() {
        let f = fixture(vec![NewProvider::new("a", Preset::OpenAi)]).await;
        let error = f.service.list(&actor()).await.unwrap_err();
        assert_eq!(error.code(), "FORBIDDEN");
        assert_eq!(f.service.list(&admin()).await.unwrap()[0].status, None);
    }
}
