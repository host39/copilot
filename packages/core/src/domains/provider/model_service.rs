//! The model picker.

use std::sync::Arc;

use crate::domains::provider::capabilities::{Capabilities, reasoning_off_with_tools};
use crate::domains::provider::entities::{Connections, Model, Provider};
use crate::domains::provider::ports::ModelRepository;
use crate::domains::provider::values::{Preset, ProviderKind};
use crate::shared::actor::Actor;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::ModelId;

/// A model as the picker shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelView {
    pub model: Model,
    pub provider_name: String,
    pub kind: ProviderKind,
    pub preset: Preset,
    /// After the providers file's overrides and the locks.
    pub capabilities: Capabilities,
    /// The `openai` preset on Chat Completions sends `reasoning_effort: none` whenever tools are
    /// on.
    pub reasoning_off_with_tools: bool,
    /// New chats start with it (`default_model` of the providers file).
    pub is_default: bool,
}

impl ModelView {
    fn new(model: Model, provider: &Provider, is_default: bool) -> Self {
        Self {
            capabilities: model.effective(provider),
            reasoning_off_with_tools: reasoning_off_with_tools(
                provider.preset(),
                provider.api(),
                model.remote_id(),
            ),
            provider_name: provider.name().to_owned(),
            kind: provider.kind(),
            preset: provider.preset(),
            is_default,
            model,
        }
    }
}

#[derive(Clone)]
pub struct ModelService {
    models: Arc<dyn ModelRepository>,
    connections: Connections,
}

impl ModelService {
    pub fn new(models: Arc<dyn ModelRepository>, connections: Connections) -> Self {
        Self {
            models,
            connections,
        }
    }

    /// The models the caller may use, grouped by connection name and sorted by display name.
    pub async fn list(&self, actor: &Actor) -> DomainResult<Vec<ModelView>> {
        let mut views: Vec<ModelView> = self
            .models
            .list(actor.user_id)
            .await?
            .into_iter()
            .filter_map(|model| self.view(model))
            .collect();
        views.sort_by(|left, right| {
            (left.provider_name.as_str(), left.model.display_name())
                .cmp(&(right.provider_name.as_str(), right.model.display_name()))
        });
        Ok(views)
    }

    /// A model the caller may use now.
    pub async fn get(&self, actor: &Actor, id: ModelId) -> DomainResult<ModelView> {
        self.models
            .get(actor.user_id, id)
            .await?
            .filter(Model::available)
            .and_then(|model| self.view(model))
            .ok_or_else(|| DomainError::not_found("Model", id.to_string()))
    }

    /// `None` when the model's connection is not in the providers file.
    fn view(&self, model: Model) -> Option<ModelView> {
        let provider = self.connections.get(model.provider_id())?;
        let is_default = self.connections.is_default(&model);
        Some(ModelView::new(model, &provider, is_default))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::access::{Audience, GrantRepository, UserGrants};
    use crate::domains::provider::capabilities::CapabilityOverrides;
    use crate::domains::provider::entities::{ModelRule, NewProvider};
    use crate::testing::{FixedClock, MemoryStore, actor, connect, define, remote_model};

    fn names(views: &[ModelView]) -> Vec<(&str, &str)> {
        views
            .iter()
            .map(|view| (view.provider_name.as_str(), view.model.remote_id()))
            .collect()
    }

    fn named(key: &str, name: &str, preset: Preset) -> NewProvider {
        NewProvider {
            name: Some(name.to_owned()),
            ..NewProvider::new(key, preset)
        }
    }

    #[tokio::test]
    async fn the_picker_lists_what_the_caller_may_use_by_connection() {
        let store = Arc::new(MemoryStore::new(Arc::new(FixedClock::default())));
        let selected = NewProvider {
            audience: Audience::Selected,
            ..named("b", "Beta", Preset::OpenRouter)
        };
        let connections = Connections::new(
            vec![
                define(selected),
                define(named("a", "Alpha", Preset::OpenAi)),
            ],
            Some("a/two"),
        )
        .unwrap();
        connect(
            &store,
            &connections,
            "b",
            &[remote_model("x"), remote_model("y")],
        )
        .await;
        connect(
            &store,
            &connections,
            "a",
            &[remote_model("two"), remote_model("one")],
        )
        .await;
        let models = ModelService::new(store.clone(), connections);
        let (alice, bob) = (actor(), actor());

        let listed = models.list(&alice).await.unwrap();
        assert_eq!(names(&listed), [("Alpha", "one"), ("Alpha", "two")]);
        assert_eq!(
            listed
                .iter()
                .map(|view| view.is_default)
                .collect::<Vec<_>>(),
            [false, true]
        );

        let x = store
            .all()
            .await
            .unwrap()
            .into_iter()
            .find(|model| model.remote_id() == "x")
            .unwrap();
        assert!(models.get(&bob, x.id()).await.is_err());
        let grants = UserGrants {
            models: vec![x.id()],
            servers: Vec::new(),
        };
        store.set_user(bob.user_id, &grants).await.unwrap();
        assert_eq!(
            names(&models.list(&bob).await.unwrap()).last(),
            Some(&("Beta", "x"))
        );
        assert!(models.get(&bob, x.id()).await.is_ok());
        assert!(models.get(&alice, x.id()).await.is_err(), "not granted");
    }

    #[tokio::test]
    async fn a_model_its_provider_dropped_leaves_the_picker() {
        let store = Arc::new(MemoryStore::new(Arc::new(FixedClock::default())));
        let connections =
            Connections::new(vec![define(NewProvider::new("a", Preset::OpenAi))], None).unwrap();
        connect(&store, &connections, "a", &[remote_model("old")]).await;
        connect(&store, &connections, "a", &[remote_model("new")]).await;
        let models = ModelService::new(store, connections);
        assert_eq!(names(&models.list(&actor()).await.unwrap()), [("a", "new")]);
    }

    #[tokio::test]
    async fn capabilities_follow_the_file_then_the_locks() {
        let store = Arc::new(MemoryStore::new(Arc::new(FixedClock::default())));
        let provider = define(NewProvider {
            api: Some(crate::domains::provider::OpenAiApi::ChatCompletions),
            models: vec![ModelRule {
                capabilities: CapabilityOverrides {
                    vision: Some(true),
                    pdf: Some(false),
                    ..CapabilityOverrides::default()
                },
                ..ModelRule::new("gpt-6")
            }],
            ..NewProvider::new("a", Preset::OpenAi)
        });
        let connections = Connections::new(vec![provider], None).unwrap();
        connect(&store, &connections, "a", &[remote_model("gpt-6")]).await;
        let views = ModelService::new(store, connections)
            .list(&actor())
            .await
            .unwrap();
        let shown = &views[0].capabilities;
        assert!(shown.vision && !shown.pdf);
        assert!(!shown.tools, "locked on Chat Completions");
    }
}
