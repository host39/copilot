//! The deployment names of a LiteLLM connection: which model a router sent a request to.
//!
//! An answer's `x-litellm-model-id` header names the deployment that served it, and the proxy's
//! model list (`GET {base}/model/info`) names each deployment. The names are kept per connection,
//! so an answer is named from the database; the list is read again only when an id is not known,
//! and at most once in [`REFRESH_MIN_SECS`] per connection, so an id the proxy does not list costs
//! no request per answer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};

use crate::domains::provider::ports::DeploymentRepository;
use crate::domains::provider::values::Preset;
use crate::ports::clock::Clock;
use crate::ports::llm_gateway::{LlmGateway, ProviderTarget};
use crate::shared::ids::{ProviderId, UserId};

/// The shortest time between two reads of one connection's deployment list.
const REFRESH_MIN_SECS: i64 = 300;

#[derive(Clone)]
pub struct DeploymentService {
    repository: Arc<dyn DeploymentRepository>,
    gateway: Arc<dyn LlmGateway>,
    clock: Arc<dyn Clock>,
    /// When each connection's list was last asked for, answered or not.
    asked: Arc<Mutex<HashMap<ProviderId, DateTime<Utc>>>>,
}

impl DeploymentService {
    pub fn new(
        repository: Arc<dyn DeploymentRepository>,
        gateway: Arc<dyn LlmGateway>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            gateway,
            clock,
            asked: Arc::default(),
        }
    }

    /// The model name of deployment `id` on the user's connection `target`, or `None` when it is
    /// not an own server (the `custom` preset: a LiteLLM proxy), the proxy does not list the
    /// deployment, or the list could not be read. It never fails: an answer is saved either way.
    pub async fn routed(&self, user: UserId, target: &ProviderTarget, id: &str) -> Option<String> {
        if target.preset != Preset::Custom {
            return None;
        }
        match self.repository.name(user, target.provider_id, id).await {
            Ok(Some(name)) => return Some(name),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(error = %error, "core.deployments.read.failed");
                return None;
            }
        }
        if !self.due(target.provider_id) {
            return None;
        }
        let list = self.gateway.deployments(target).await?;
        let name = list
            .iter()
            .find(|deployment| deployment.id == id)
            .map(|deployment| deployment.name.clone());
        if let Err(error) = self
            .repository
            .replace(user, target.provider_id, list)
            .await
        {
            tracing::warn!(error = %error, "core.deployments.write.failed");
        }
        name
    }

    /// Whether the list may be asked for now; records the attempt.
    fn due(&self, provider: ProviderId) -> bool {
        let now = self.clock.now();
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = asked
            .get(&provider)
            .is_some_and(|at| now - *at < Duration::seconds(REFRESH_MIN_SECS));
        if !recent {
            asked.insert(provider, now);
        }
        !recent
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::domains::provider::values::ProviderKind;
    use crate::ports::llm_gateway::Deployment;
    use crate::shared::base_url::BaseUrl;
    use crate::shared::net::NetworkScope;
    use crate::testing::{FixedClock, MemoryStore, ScriptedGateway};

    const ID: &str = "dd3b2780";

    struct Fixture {
        service: DeploymentService,
        gateway: Arc<ScriptedGateway>,
        store: Arc<MemoryStore>,
        clock: Arc<FixedClock>,
        user: UserId,
        target: ProviderTarget,
    }

    fn fixture(preset: Preset) -> Fixture {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        let gateway = Arc::new(ScriptedGateway::new());
        Fixture {
            service: DeploymentService::new(store.clone(), gateway.clone(), clock.clone()),
            gateway,
            store,
            clock,
            user: UserId::new(uuid::Uuid::now_v7()),
            target: ProviderTarget {
                provider_id: ProviderId::generate(),
                kind: ProviderKind::OpenAi,
                preset,
                api: None,
                base_url: BaseUrl::parse("https://litellm.example.com/v1", NetworkScope::Public)
                    .expect("a base URL"),
                api_key: None,
                headers: Vec::new(),
                network: NetworkScope::Public,
            },
        }
    }

    fn listed() -> Option<Vec<Deployment>> {
        Some(vec![
            Deployment {
                id: ID.to_owned(),
                name: "GPT OSS 120B (AWS)".to_owned(),
            },
            Deployment {
                id: "other".to_owned(),
                name: "Gemma 3".to_owned(),
            },
        ])
    }

    #[tokio::test]
    async fn names_a_deployment_from_the_list_and_keeps_every_name() {
        let f = fixture(Preset::Custom);
        f.gateway.push_deployments(listed());
        let name = f.service.routed(f.user, &f.target, ID).await;
        assert_eq!(name.as_deref(), Some("GPT OSS 120B (AWS)"));
        // The other deployments were stored too: no second request for them.
        let other = f.service.routed(f.user, &f.target, "other").await;
        assert_eq!(other.as_deref(), Some("Gemma 3"));
        assert_eq!(f.gateway.deployment_calls(), 1);
    }

    #[tokio::test]
    async fn asks_the_proxy_again_only_after_a_while() {
        let f = fixture(Preset::Custom);
        f.gateway.push_deployments(listed());
        assert_eq!(f.service.routed(f.user, &f.target, "new").await, None);
        assert_eq!(f.service.routed(f.user, &f.target, "new").await, None);
        assert_eq!(
            f.gateway.deployment_calls(),
            1,
            "a miss does not ask again at once"
        );
        f.clock.advance(Duration::seconds(REFRESH_MIN_SECS + 1));
        f.gateway.push_deployments(Some(vec![Deployment {
            id: "new".to_owned(),
            name: "Added later".to_owned(),
        }]));
        let name = f.service.routed(f.user, &f.target, "new").await;
        assert_eq!(name.as_deref(), Some("Added later"));
        // The list replaced the old one: a deployment it dropped is gone.
        assert_eq!(
            f.store
                .name(f.user, f.target.provider_id, ID)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn a_list_that_cannot_be_read_names_nothing_and_is_not_retried_at_once() {
        let f = fixture(Preset::Custom);
        f.gateway.push_deployments(None);
        assert_eq!(f.service.routed(f.user, &f.target, ID).await, None);
        assert_eq!(f.service.routed(f.user, &f.target, ID).await, None);
        assert_eq!(f.gateway.deployment_calls(), 1);
    }

    #[tokio::test]
    async fn only_own_servers_are_asked() {
        let f = fixture(Preset::OpenAi);
        f.gateway.push_deployments(listed());
        assert_eq!(f.service.routed(f.user, &f.target, ID).await, None);
        assert_eq!(f.gateway.deployment_calls(), 0);
    }

    #[tokio::test]
    async fn names_are_per_owner() {
        let f = fixture(Preset::Custom);
        f.gateway.push_deployments(listed());
        f.service.routed(f.user, &f.target, ID).await;
        let stranger = UserId::new(uuid::Uuid::now_v7());
        let known = f
            .store
            .name(stranger, f.target.provider_id, ID)
            .await
            .unwrap();
        assert_eq!(known, None);
    }
}
