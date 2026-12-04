//! Provider connection use cases.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::Arc;

use crate::domains::access::{Access, Owners, admin_only};
use crate::domains::provider::capabilities::Capabilities;
use crate::domains::provider::entities::{KeyState, Model, Provider};
use crate::domains::provider::headers::ProviderHeaders;
use crate::domains::provider::ports::{
    DetectedModel, ModelQuery, ModelRepository, ProviderRepository, ProviderUsage, SyncReport,
};
use crate::domains::provider::values::{OpenAiApi, Preset, ProviderKind};
use crate::domains::schedule::{MODEL_REMOVED, ScheduleRepository};
use crate::ports::clock::Clock;
use crate::ports::llm_gateway::{LlmGateway, ProviderTarget};
use crate::ports::secret_cipher::{SealContext, SecretCipher};
use crate::shared::actor::Actor;
use crate::shared::base_url::BaseUrl;
use crate::shared::constants::{
    MAX_MODELS_PER_PROVIDER, MODEL_AUTO_ENABLE_MAX, MODEL_ID_MAX_CHARS, NAME_MAX_CHARS,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::headers::Redacted;
use crate::shared::ids::ProviderId;
use crate::shared::net::PrivateNetwork;
use crate::shared::secret::REDACTED;
use crate::shared::tags::Tags;

/// Input of [`ProviderService::create`]. `Debug` prints `***` for the key and header values.
#[derive(Clone)]
pub struct NewProvider {
    pub kind: ProviderKind,
    pub preset: Preset,
    /// `None` takes the preset's default (`OpenAiApi::default_for`), except on an `openai`
    /// connection of the `custom` preset, whose server is asked (`LlmGateway::has_responses`):
    /// Responses when it has that API, else Chat Completions.
    pub api: Option<OpenAiApi>,
    pub name: String,
    /// `None` takes the preset's base URL (`custom` requires one).
    pub base_url: Option<String>,
    /// Blank means no key.
    pub api_key: Option<String>,
    /// Custom headers sent with every request (`ProviderHeaders`); empty means none.
    pub headers: BTreeMap<String, String>,
    /// Default LiteLLM tags (`Tags::parse`); empty means none.
    pub tags: Vec<String>,
}

impl fmt::Debug for NewProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewProvider")
            .field("kind", &self.kind)
            .field("preset", &self.preset)
            .field("api", &self.api)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .field("headers", &Redacted(&self.headers))
            .field("tags", &self.tags)
            .finish()
    }
}

/// Input of [`ProviderService::update`]; `None` keeps a field. Kind and preset never change.
/// `Debug` prints `***` for the key and header values.
#[derive(Clone, Default)]
pub struct ProviderUpdate {
    pub name: Option<String>,
    /// Switches the OpenAI API (`openai` connections; Responses on the `openai` and `custom`
    /// presets only).
    pub api: Option<OpenAiApi>,
    pub base_url: Option<String>,
    pub api_key: Option<KeyChange>,
    /// Replaces every custom header; an empty map removes them.
    pub headers: Option<BTreeMap<String, String>>,
    /// Replaces the default LiteLLM tags; an empty list removes them.
    pub tags: Option<Vec<String>>,
    pub enabled: Option<bool>,
}

impl fmt::Debug for ProviderUpdate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderUpdate")
            .field("name", &self.name)
            .field("api", &self.api)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key)
            .field("headers", &self.headers.as_ref().map(Redacted))
            .field("tags", &self.tags)
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// A change to the stored API key. `Debug` prints `***` for the key.
#[derive(Clone, Eq, PartialEq)]
pub enum KeyChange {
    /// A new key; blank clears it.
    Set(String),
    Clear,
}

impl fmt::Debug for KeyChange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Set(_) => formatter.debug_tuple("Set").field(&REDACTED).finish(),
            Self::Clear => formatter.write_str("Clear"),
        }
    }
}

/// A connection with what its settings page and delete confirmation show.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderDetails {
    pub provider: Provider,
    /// The caller's access: `Owner` or `Admin` (viewers never get the settings).
    pub access: Access,
    pub usage: ProviderUsage,
    pub key: KeyState,
    /// Whether the custom headers are stored and still open.
    pub headers: KeyState,
}

/// What [`ProviderService::detect`] found: the connection on the API it now uses, and whether
/// the server's answer told (`false`: Copilot could not tell, and the connection uses Chat
/// Completions).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Detection {
    pub provider: Provider,
    pub detected: bool,
}

#[derive(Clone)]
pub struct ProviderService {
    providers: Arc<dyn ProviderRepository>,
    models: Arc<dyn ModelRepository>,
    schedules: Arc<dyn ScheduleRepository>,
    gateway: Arc<dyn LlmGateway>,
    cipher: Arc<dyn SecretCipher>,
    clock: Arc<dyn Clock>,
    network: PrivateNetwork,
    owners: Owners,
}

impl ProviderService {
    /// `network` is `ALLOW_PRIVATE_NETWORK`.
    pub fn new(
        providers: Arc<dyn ProviderRepository>,
        models: Arc<dyn ModelRepository>,
        schedules: Arc<dyn ScheduleRepository>,
        gateway: Arc<dyn LlmGateway>,
        cipher: Arc<dyn SecretCipher>,
        clock: Arc<dyn Clock>,
        network: PrivateNetwork,
    ) -> Self {
        Self {
            providers,
            models,
            schedules,
            gateway,
            cipher,
            clock,
            network,
            owners: Owners::default(),
        }
    }

    /// Lets administrators take over shared connections whose owner is no longer an active
    /// administrator, and granted users see shared connections only while their owner is one.
    #[must_use]
    pub fn with_owners(mut self, owners: Owners) -> Self {
        self.owners = owners;
        self
    }

    /// The connections whose settings the caller manages, oldest first: their own, and for an
    /// administrator every shared one.
    pub async fn list(&self, actor: &Actor) -> DomainResult<Vec<Provider>> {
        let mut providers: Vec<Provider> = self
            .providers
            .list(actor.user_id)
            .await?
            .into_iter()
            .filter(|provider| provider.user_id() == actor.user_id)
            .collect();
        if actor.is_admin {
            let shared = self.providers.shared().await?;
            providers.extend(
                shared
                    .into_iter()
                    .filter(|provider| provider.user_id() != actor.user_id),
            );
            providers.sort_by_key(|provider| (provider.created_at(), provider.id()));
        }
        Ok(providers)
    }

    /// Other users' connections shared with the caller, oldest first, each with the enabled and
    /// available models granted to them. A connection that is off, whose owner is no longer an
    /// active administrator, or with no such model is left out.
    pub async fn shared_with(&self, actor: &Actor) -> DomainResult<Vec<(Provider, Vec<Model>)>> {
        let providers = self.providers.list(actor.user_id).await?;
        let mut shared = Vec::new();
        for provider in providers {
            if provider.user_id() == actor.user_id || !provider.enabled() {
                continue;
            }
            if self
                .owners
                .rights(actor, provider.user_id())
                .await?
                .is_none()
            {
                continue;
            }
            let models: Vec<Model> = self
                .models
                .list(actor.user_id, ModelQuery::provider(provider.id()))
                .await?
                .into_iter()
                .filter(Model::is_usable)
                .collect();
            if !models.is_empty() {
                shared.push((provider, models));
            }
        }
        Ok(shared)
    }

    /// The connection, its usage counts, and whether its key still opens.
    pub async fn get(&self, actor: &Actor, id: ProviderId) -> DomainResult<ProviderDetails> {
        let (provider, access) = self.managed(actor, id).await?;
        let usage = self.providers.usage(provider.user_id(), id).await?;
        let key = KeyState::check(
            &*self.cipher,
            provider.api_key_sealed(),
            &provider.key_context(),
        )?;
        let headers = KeyState::check(
            &*self.cipher,
            provider.headers_sealed(),
            &provider.headers_context(),
        )?;
        Ok(ProviderDetails {
            provider,
            access,
            usage,
            key,
            headers,
        })
    }

    /// The names of a connection's custom headers (never their values); empty when it has none
    /// or they no longer open.
    pub fn header_names(&self, provider: &Provider) -> Vec<String> {
        provider
            .headers_sealed()
            .and_then(|sealed| self.cipher.open(sealed, &provider.headers_context()).ok())
            .and_then(|secret| ProviderHeaders::names(&secret).ok())
            .unwrap_or_default()
    }

    /// Saves a new connection. An `openai` connection of the `custom` preset created without an
    /// API asks its server which one it has first (the rule of [`ProviderService::detect`]); a
    /// server that cannot tell never fails the creation.
    pub async fn create(&self, actor: &Actor, input: NewProvider) -> DomainResult<Provider> {
        let headers = ProviderHeaders::new(&input.headers)?;
        let tags = Tags::parse(&input.tags)?;
        let base_url = match input.base_url.as_deref().or(input.preset.base_url()) {
            Some(text) => self.base_url(actor, text)?,
            None => {
                return Err(
                    DomainError::validation("Enter the base URL of this connection.")
                        .with_field("baseUrl"),
                );
            }
        };
        let mut provider = Provider::create(
            actor.user_id,
            input.kind,
            input.preset,
            &input.name,
            base_url,
            self.clock.now(),
        )?;
        if let Some(api) = input.api {
            provider = provider.with_api(api)?;
        }
        let sealed = self.seal(&provider, input.api_key.as_deref())?;
        let headers = self.seal_headers(&provider, &headers)?;
        provider = provider
            .with_key(sealed)
            .with_headers(headers)
            .with_tags(tags);
        if input.api.is_none() && detects(&provider) {
            provider = self.probe(actor, provider).await?.0;
        }
        self.providers.insert(&provider).await?;
        Ok(provider)
    }

    /// Asks the server of an `openai` connection of the `custom` preset again whether it has the
    /// Responses API, and stores the answer: Responses when it has, Chat Completions when it has
    /// not or the answer does not tell.
    pub async fn detect(&self, actor: &Actor, id: ProviderId) -> DomainResult<Detection> {
        let provider = self.load(actor, id).await?;
        if !detects(&provider) {
            return Err(DomainError::validation(
                "Copilot detects the API of your own OpenAI-compatible servers only.",
            )
            .with_field("api"));
        }
        let (provider, detected) = self.probe(actor, provider).await?;
        let provider = provider.touched(self.clock.now());
        self.providers.update(&provider).await?;
        Ok(Detection { provider, detected })
    }

    /// Changing the origin (scheme, host, or port) of the base URL clears the stored key and
    /// custom headers unless the same update sets new ones, so neither goes to a host it was not
    /// entered for.
    pub async fn update(
        &self,
        actor: &Actor,
        id: ProviderId,
        changes: ProviderUpdate,
    ) -> DomainResult<Provider> {
        let provider = self.load(actor, id).await?;
        let mut provider = self.take_over(actor, provider).await?;
        if let Some(name) = &changes.name {
            provider = provider.with_name(name)?;
        }
        if let Some(api) = changes.api {
            provider = provider.with_api(api)?;
        }
        if let Some(tags) = &changes.tags {
            provider = provider.with_tags(Tags::parse(tags)?);
        }
        let mut key = changes.api_key;
        let mut headers = changes
            .headers
            .as_ref()
            .map(ProviderHeaders::new)
            .transpose()?;
        if let Some(text) = &changes.base_url {
            let base_url = self.base_url(actor, text)?;
            if !base_url.same_origin(provider.base_url()) {
                // Secrets entered for one host never follow the address to another.
                if key.is_none() {
                    key = Some(KeyChange::Clear);
                }
                if headers.is_none() {
                    headers = Some(ProviderHeaders::default());
                }
            }
            provider = provider.with_base_url(base_url);
        }
        if let Some(headers) = headers {
            let sealed = self.seal_headers(&provider, &headers)?;
            provider = provider.with_headers(sealed);
        }
        match key {
            Some(KeyChange::Set(text)) => {
                let sealed = self.seal(&provider, Some(&text))?;
                provider = provider.with_key(sealed);
            }
            Some(KeyChange::Clear) => provider = provider.with_key(None),
            None => {}
        }
        if let Some(enabled) = changes.enabled {
            provider = provider.with_enabled(enabled);
        }
        let provider = provider.touched(self.clock.now());
        self.providers.update(&provider).await?;
        Ok(provider)
    }

    /// Deletes the connection and its models. Schedules that run one of its models are paused
    /// first ("Model removed"); chats, projects, and schedules that used one keep existing with
    /// no model (`ProviderDetails::usage` counts them first).
    pub async fn delete(&self, actor: &Actor, id: ProviderId) -> DomainResult<()> {
        let owner = self.load(actor, id).await?.user_id();
        let models = self.models.list(owner, ModelQuery::provider(id)).await?;
        for model in &models {
            self.schedules
                .disable_for_model(owner, model.id(), MODEL_REMOVED)
                .await?;
        }
        if self.providers.delete(owner, id).await? {
            Ok(())
        } else {
            Err(not_found(id))
        }
    }

    /// Lists the provider's models (this is also the connection test), applies capability
    /// defaults, and stores the result (before locks: `Model::effective` applies them, so a lock
    /// that follows the connection's API lifts when the API changes). New models are enabled automatically when the
    /// provider lists at most `MODEL_AUTO_ENABLE_MAX` models. A list of more than
    /// `MAX_MODELS_PER_PROVIDER` models, or a model id longer than `MODEL_ID_MAX_CHARS`, fails
    /// as a bad response and stores nothing; display names are cut to `NAME_MAX_CHARS`.
    pub async fn refresh(&self, actor: &Actor, id: ProviderId) -> DomainResult<SyncReport> {
        let provider = self.load(actor, id).await?;
        let target = self.target(actor, &provider)?;
        let listed = self.gateway.models(&target).await?;
        if listed.len() > MAX_MODELS_PER_PROVIDER {
            return Err(DomainError::upstream(
                format!(
                    "The provider listed more than {MAX_MODELS_PER_PROVIDER} models, more than \
                     a connection can keep."
                ),
                BAD_LIST,
            ));
        }
        if listed
            .iter()
            .any(|remote| remote.remote_id.trim().chars().count() > MODEL_ID_MAX_CHARS)
        {
            return Err(DomainError::upstream(
                format!(
                    "The provider listed a model id longer than {MODEL_ID_MAX_CHARS} characters."
                ),
                BAD_LIST,
            ));
        }

        let mut seen = HashSet::new();
        let detected: Vec<DetectedModel> = listed
            .into_iter()
            .filter_map(|mut remote| {
                remote.remote_id = remote.remote_id.trim().to_owned();
                if remote.remote_id.is_empty() || !seen.insert(remote.remote_id.clone()) {
                    return None;
                }
                if remote.display_name.trim().is_empty() {
                    remote.display_name.clone_from(&remote.remote_id);
                }
                if remote.display_name.chars().count() > NAME_MAX_CHARS {
                    remote.display_name =
                        remote.display_name.chars().take(NAME_MAX_CHARS).collect();
                }
                let capabilities = Capabilities::defaults(provider.preset(), &remote);
                Some(DetectedModel {
                    remote,
                    capabilities,
                })
            })
            .collect();
        let auto_enable = detected.len() <= MODEL_AUTO_ENABLE_MAX;
        self.models
            .sync(
                provider.user_id(),
                id,
                detected,
                auto_enable,
                MAX_MODELS_PER_PROVIDER,
            )
            .await
    }

    /// The adapter's view of a connection owned by `actor`: the opened key and custom headers,
    /// and the network scope from `ALLOW_PRIVATE_NETWORK` and the owner's `is_admin`. Fails with
    /// `SECRET_UNREADABLE` when the stored key or headers no longer open.
    pub fn target(&self, actor: &Actor, provider: &Provider) -> DomainResult<ProviderTarget> {
        provider.open(&*self.cipher, self.network.scope(actor))
    }

    /// Asks the connection's server whether it has the Responses API and switches the
    /// connection to the answer (Chat Completions when it cannot tell); `true` when it told.
    async fn probe(&self, actor: &Actor, provider: Provider) -> DomainResult<(Provider, bool)> {
        let target = self.target(actor, &provider)?;
        let answer = self.gateway.has_responses(&target).await;
        let api = if answer == Some(true) {
            OpenAiApi::Responses
        } else {
            OpenAiApi::ChatCompletions
        };
        Ok((provider.with_api(api)?, answer.is_some()))
    }

    /// A connection whose settings the caller manages: their own, or any shared one for an
    /// administrator. A shared connection granted to a plain user is `FORBIDDEN`; anything else
    /// is `NOT_FOUND`.
    async fn load(&self, actor: &Actor, id: ProviderId) -> DomainResult<Provider> {
        Ok(self.managed(actor, id).await?.0)
    }

    /// [`ProviderService::load`] with the caller's access.
    async fn managed(&self, actor: &Actor, id: ProviderId) -> DomainResult<(Provider, Access)> {
        let found = match self.providers.get(actor.user_id, id).await? {
            Some(provider) => Some(provider),
            None if actor.is_admin => self.providers.get_shared(id).await?,
            None => None,
        };
        let provider = found.ok_or_else(|| not_found(id))?;
        match Access::of(actor, provider.user_id(), provider.audience()) {
            // Only administrators manage shared items, a demoted owner's own included.
            Some(_) if provider.shared() && !actor.is_admin => Err(admin_only(SHARED)),
            Some(access) if access.manages() => Ok((provider, access)),
            Some(_) => Err(admin_only(SHARED)),
            None => Err(not_found(id)),
        }
    }

    /// A shared connection whose owner is no longer an active administrator passes to the
    /// administrator who saves it, with its key and headers sealed again for them.
    async fn take_over(&self, actor: &Actor, provider: Provider) -> DomainResult<Provider> {
        let previous = provider.user_id();
        if previous == actor.user_id
            || !provider.shared()
            || !actor.is_admin
            || self.owners.admin(previous).await?
        {
            return Ok(provider);
        }
        let reseal = |sealed: Option<&[u8]>, from: SealContext| -> DomainResult<Option<Vec<u8>>> {
            sealed
                .map(|sealed| {
                    let secret = self.cipher.open(sealed, &from)?;
                    let to = SealContext {
                        user_id: actor.user_id,
                        ..from
                    };
                    self.cipher.seal(secret.expose(), &to)
                })
                .transpose()
        };
        let key = reseal(provider.api_key_sealed(), provider.key_context())?;
        let headers = reseal(provider.headers_sealed(), provider.headers_context())?;
        let taken = provider.with_owner(actor.user_id, key, headers);
        if !self.providers.take(&taken, previous).await? {
            return Err(DomainError::business_rule(
                "The connection changed meanwhile. Open it again.",
                "PROVIDER_CHANGED",
            ));
        }
        tracing::info!(provider_id = %taken.id(), from = %previous, to = %actor.user_id, "core.providers.shared.taken-over");
        Ok(taken)
    }

    fn base_url(&self, actor: &Actor, text: &str) -> DomainResult<BaseUrl> {
        BaseUrl::parse(text, self.network.scope(actor)).map_err(|error| error.with_field("baseUrl"))
    }

    /// Seals a key for `provider`'s row; blank or absent means no key.
    fn seal(&self, provider: &Provider, key: Option<&str>) -> DomainResult<Option<Vec<u8>>> {
        key.map(str::trim)
            .filter(|key| !key.is_empty())
            .map(|key| self.cipher.seal(key.as_bytes(), &provider.key_context()))
            .transpose()
    }

    /// Seals custom headers for `provider`'s row; none means nothing stored.
    fn seal_headers(
        &self,
        provider: &Provider,
        headers: &ProviderHeaders,
    ) -> DomainResult<Option<Vec<u8>>> {
        if headers.is_empty() {
            return Ok(None);
        }
        self.cipher
            .seal(&headers.to_json(), &provider.headers_context())
            .map(Some)
    }
}

/// Whether Copilot asks the connection's server for its API: an own OpenAI-compatible server
/// (the `custom` preset of the `openai` kind), the one kind of connection that may use either
/// API and has no known default.
fn detects(provider: &Provider) -> bool {
    provider.kind() == ProviderKind::OpenAi && provider.preset() == Preset::Custom
}

/// What only administrators change.
const SHARED: &str = "a shared connection";

/// The code of a model list Copilot does not accept.
const BAD_LIST: &str = "PROVIDER_BAD_RESPONSE";

fn not_found(id: ProviderId) -> DomainError {
    DomainError::not_found("Provider", id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::llm_gateway::{RemoteModel, ReportedCapabilities};
    use crate::ports::secret_cipher::SECRET_UNREADABLE;
    use crate::shared::net::NetworkScope;
    use crate::shared::secret::Secret;
    use crate::testing::{
        FakeCipher, FixedClock, MemoryStore, ScriptedGateway, actor, admin, remote_model,
    };

    #[test]
    fn inputs_never_print_the_key() {
        let new = NewProvider {
            kind: ProviderKind::OpenAi,
            preset: Preset::OpenAi,
            api: None,
            name: "OpenAI".to_owned(),
            base_url: None,
            api_key: Some("sk-live-TOPSECRET".to_owned()),
            headers: Default::default(),
            tags: Vec::new(),
        };
        let update = ProviderUpdate {
            api_key: Some(KeyChange::Set("sk-live-TOPSECRET".to_owned())),
            ..ProviderUpdate::default()
        };
        for printed in [format!("{new:?}"), format!("{update:?}")] {
            assert!(!printed.contains("TOPSECRET"), "{printed}");
            assert!(printed.contains("***"), "{printed}");
        }
        assert_eq!(format!("{:?}", KeyChange::Clear), "Clear");
    }

    struct Fixture {
        service: ProviderService,
        store: Arc<MemoryStore>,
        gateway: Arc<ScriptedGateway>,
        cipher: Arc<FakeCipher>,
    }

    fn fixture(network: PrivateNetwork) -> Fixture {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        let gateway = Arc::new(ScriptedGateway::new());
        let cipher = Arc::new(FakeCipher::new());
        let service = ProviderService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            gateway.clone(),
            cipher.clone(),
            clock,
            network,
        );
        Fixture {
            service,
            store,
            gateway,
            cipher,
        }
    }

    fn openai(key: Option<&str>) -> NewProvider {
        NewProvider {
            kind: ProviderKind::OpenAi,
            preset: Preset::OpenAi,
            api: None,
            name: "OpenAI".to_owned(),
            base_url: None,
            api_key: key.map(str::to_owned),
            headers: Default::default(),
            tags: Vec::new(),
        }
    }

    fn ollama(url: &str) -> NewProvider {
        NewProvider {
            kind: ProviderKind::OpenAi,
            preset: Preset::Ollama,
            api: None,
            name: "Ollama".to_owned(),
            base_url: Some(url.to_owned()),
            api_key: None,
            headers: Default::default(),
            tags: Vec::new(),
        }
    }

    fn validation_field(error: &DomainError) -> Option<&str> {
        match error {
            DomainError::Validation { field, .. } => field.as_deref(),
            _ => None,
        }
    }

    #[tokio::test]
    async fn creates_a_connection_with_the_preset_url_and_a_sealed_key() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("  sk-1  ")))
            .await
            .unwrap();
        assert_eq!(provider.base_url().as_str(), "https://api.openai.com/v1");
        assert_eq!(provider.user_id(), caller.user_id);
        let sealed = provider.api_key_sealed().expect("a sealed key");
        let opened = f.cipher.open(sealed, &provider.key_context()).unwrap();
        assert_eq!(opened.expose(), b"sk-1", "the key is trimmed and sealed");
        assert_eq!(f.service.list(&caller).await.unwrap(), [provider]);
    }

    #[tokio::test]
    async fn keeps_checked_default_tags_through_create_and_update() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let tags = |list: &[&str]| list.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>();
        let provider = f
            .service
            .create(
                &caller,
                NewProvider {
                    tags: tags(&["team", " restricted ", "team"]),
                    ..openai(None)
                },
            )
            .await
            .unwrap();
        assert_eq!(provider.tags().as_slice(), ["team", "restricted"]);

        let error = f
            .service
            .create(
                &caller,
                NewProvider {
                    tags: tags(&["no spaces"]),
                    ..openai(None)
                },
            )
            .await
            .unwrap_err();
        assert_eq!(validation_field(&error), Some("tags"));

        let renamed = f
            .service
            .update(
                &caller,
                provider.id(),
                ProviderUpdate {
                    name: Some("Gateway".to_owned()),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(renamed.tags(), provider.tags(), "absent keeps them");
        let moved = f
            .service
            .update(
                &caller,
                provider.id(),
                ProviderUpdate {
                    base_url: Some("https://litellm.example.com/v1".to_owned()),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(moved.tags(), provider.tags(), "tags are no secret");
        let cleared = f
            .service
            .update(
                &caller,
                provider.id(),
                ProviderUpdate {
                    tags: Some(Vec::new()),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap();
        assert!(cleared.tags().is_empty());
        let error = f
            .service
            .update(
                &caller,
                provider.id(),
                ProviderUpdate {
                    tags: Some((0..17).map(|index| format!("t{index}")).collect()),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Enter at most 16 tags.");
    }

    #[tokio::test]
    async fn stores_no_key_when_it_is_blank() {
        let f = fixture(PrivateNetwork::Admins);
        let provider = f
            .service
            .create(&actor(), openai(Some("   ")))
            .await
            .unwrap();
        assert!(!provider.has_key());
    }

    #[tokio::test]
    async fn requires_a_base_url_for_custom_connections() {
        let f = fixture(PrivateNetwork::Admins);
        let input = NewProvider {
            kind: ProviderKind::OpenAi,
            preset: Preset::Custom,
            api: None,
            name: "Gateway".to_owned(),
            base_url: None,
            api_key: None,
            headers: Default::default(),
            tags: Vec::new(),
        };
        let error = f.service.create(&actor(), input).await.unwrap_err();
        assert_eq!(error.to_string(), "Enter the base URL of this connection.");
        assert_eq!(validation_field(&error), Some("baseUrl"));
    }

    #[tokio::test]
    async fn validates_the_name_and_the_preset() {
        let f = fixture(PrivateNetwork::Admins);
        let mut input = openai(None);
        input.name = " ".to_owned();
        let error = f.service.create(&actor(), input).await.unwrap_err();
        assert_eq!(error.to_string(), "Provider name is required.");

        let mut input = openai(None);
        input.kind = ProviderKind::Anthropic;
        let error = f.service.create(&actor(), input).await.unwrap_err();
        assert_eq!(validation_field(&error), Some("preset"));
    }

    #[tokio::test]
    async fn allows_private_hosts_only_for_admins_by_default() {
        let f = fixture(PrivateNetwork::Admins);
        let error = f
            .service
            .create(&actor(), ollama("http://localhost:11434/v1"))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "This account cannot connect to private network addresses."
        );
        assert_eq!(validation_field(&error), Some("baseUrl"));
        f.service
            .create(&admin(), ollama("http://localhost:11434/v1"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn follows_the_private_network_setting() {
        let none = fixture(PrivateNetwork::None);
        assert!(
            none.service
                .create(&admin(), ollama("http://10.0.0.2:11434/v1"))
                .await
                .is_err()
        );
        let all = fixture(PrivateNetwork::All);
        assert!(
            all.service
                .create(&actor(), ollama("http://10.0.0.2:11434/v1"))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn hides_other_users_connections() {
        let f = fixture(PrivateNetwork::Admins);
        let alice = actor();
        let bob = actor();
        let provider = f
            .service
            .create(&alice, openai(Some("sk-1")))
            .await
            .unwrap();
        assert!(f.service.list(&bob).await.unwrap().is_empty());
        for error in [
            f.service.get(&bob, provider.id()).await.unwrap_err(),
            f.service
                .update(&bob, provider.id(), ProviderUpdate::default())
                .await
                .unwrap_err(),
            f.service.delete(&bob, provider.id()).await.unwrap_err(),
            f.service.refresh(&bob, provider.id()).await.unwrap_err(),
        ] {
            assert!(
                matches!(error, DomainError::EntityNotFound { .. }),
                "{error}"
            );
        }
        assert!(f.service.get(&alice, provider.id()).await.is_ok());
    }

    #[tokio::test]
    async fn clears_the_key_when_the_origin_changes_without_a_new_key() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();

        let same_origin = ProviderUpdate {
            base_url: Some("https://api.openai.com/v2".to_owned()),
            ..ProviderUpdate::default()
        };
        let updated = f
            .service
            .update(&caller, provider.id(), same_origin)
            .await
            .unwrap();
        assert!(updated.has_key(), "a path change keeps the key");

        let new_host = ProviderUpdate {
            base_url: Some("https://gateway.example.com/v1".to_owned()),
            ..ProviderUpdate::default()
        };
        let updated = f
            .service
            .update(&caller, provider.id(), new_host)
            .await
            .unwrap();
        assert!(!updated.has_key(), "a new origin clears the key");
        assert_eq!(
            updated.base_url().as_str(),
            "https://gateway.example.com/v1"
        );
    }

    #[tokio::test]
    async fn keeps_a_new_key_given_with_a_new_origin() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        let changes = ProviderUpdate {
            base_url: Some("https://gateway.example.com/v1".to_owned()),
            api_key: Some(KeyChange::Set("sk-2".to_owned())),
            ..ProviderUpdate::default()
        };
        let updated = f
            .service
            .update(&caller, provider.id(), changes)
            .await
            .unwrap();
        let opened = f
            .cipher
            .open(updated.api_key_sealed().unwrap(), &updated.key_context())
            .unwrap();
        assert_eq!(opened.expose(), b"sk-2");
    }

    #[tokio::test]
    async fn renames_disables_and_clears_the_key() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        let changes = ProviderUpdate {
            name: Some("Work".to_owned()),
            enabled: Some(false),
            api_key: Some(KeyChange::Clear),
            ..ProviderUpdate::default()
        };
        let updated = f
            .service
            .update(&caller, provider.id(), changes)
            .await
            .unwrap();
        assert_eq!(updated.name(), "Work");
        assert!(!updated.enabled());
        assert!(!updated.has_key());
        assert_eq!(f.service.list(&caller).await.unwrap(), [updated]);
    }

    #[tokio::test]
    async fn reports_the_key_state() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let without = f.service.create(&caller, openai(None)).await.unwrap();
        let with = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        assert_eq!(
            f.service.get(&caller, without.id()).await.unwrap().key,
            KeyState::Missing
        );
        assert_eq!(
            f.service.get(&caller, with.id()).await.unwrap().key,
            KeyState::Set
        );
        f.cipher.rotate();
        assert_eq!(
            f.service.get(&caller, with.id()).await.unwrap().key,
            KeyState::Unreadable
        );
    }

    #[tokio::test]
    async fn builds_the_target_with_the_opened_key_and_the_owner_scope() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = admin();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        f.gateway.push_models(vec![]);
        f.service.refresh(&caller, provider.id()).await.unwrap();
        let target = f.gateway.targets().pop().expect("the gateway was called");
        assert_eq!(target.provider_id, provider.id());
        assert_eq!(
            target.api_key.as_ref().and_then(|key| key.text()),
            Some("sk-1")
        );
        assert_eq!(target.network, NetworkScope::Private);
        assert_eq!(target.base_url.as_str(), "https://api.openai.com/v1");
    }

    #[tokio::test]
    async fn refuses_to_refresh_with_an_unreadable_key() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        f.cipher.rotate();
        let error = f.service.refresh(&caller, provider.id()).await.unwrap_err();
        assert_eq!(error.code(), crate::ports::secret_cipher::SECRET_UNREADABLE);
        assert!(
            f.gateway.targets().is_empty(),
            "the provider is never called"
        );
    }

    #[tokio::test]
    async fn passes_gateway_errors_through() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        f.gateway.push_error(DomainError::business_rule(
            "Key rejected: open provider settings.",
            "PROVIDER_AUTH",
        ));
        let error = f.service.refresh(&caller, provider.id()).await.unwrap_err();
        assert_eq!(error.code(), "PROVIDER_AUTH");
    }

    #[tokio::test]
    async fn refresh_applies_defaults_and_locks_and_auto_enables_small_lists() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        f.gateway.push_models(vec![
            remote_model("gpt-5.6-terra"),
            remote_model("gpt-6.1-sol"),
            remote_model(" gpt-5.6-terra "),
            remote_model(""),
        ]);
        let report = f.service.refresh(&caller, provider.id()).await.unwrap();
        assert_eq!(
            report,
            SyncReport {
                added: 2,
                updated: 0,
                unavailable: 0,
                enabled: 2
            }
        );
        let models = ModelRepository::list(
            f.store.as_ref(),
            caller.user_id,
            ModelQuery::provider(provider.id()),
        )
        .await
        .unwrap();
        let terra = models
            .iter()
            .find(|model| model.remote_id() == "gpt-5.6-terra")
            .unwrap();
        let sol = models
            .iter()
            .find(|model| model.remote_id() == "gpt-6.1-sol")
            .unwrap();
        assert!(terra.capabilities().pdf, "openai preset turns PDF on");
        assert!(terra.capabilities().tools);
        assert!(sol.capabilities().tools, "detection is stored before locks");
        assert!(
            sol.effective(&provider).tools,
            "the Responses API calls tools on gpt-6"
        );
        assert!(terra.enabled() && sol.enabled());

        // On Chat Completions the gpt-6 lock applies at once, and lifts again without a refresh.
        let chat = f
            .service
            .update(
                &caller,
                provider.id(),
                ProviderUpdate {
                    api: Some(OpenAiApi::ChatCompletions),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap();
        assert!(!sol.effective(&chat).tools, "gpt-6 tools are locked off");
        assert!(terra.effective(&chat).tools);
        let back = f
            .service
            .update(
                &caller,
                provider.id(),
                ProviderUpdate {
                    api: Some(OpenAiApi::Responses),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap();
        assert!(sol.effective(&back).tools);
    }

    #[tokio::test]
    async fn creates_with_the_preset_api_or_a_chosen_one() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = admin();
        let openai = f.service.create(&caller, openai(None)).await.unwrap();
        assert_eq!(openai.api(), Some(OpenAiApi::Responses));
        let custom = NewProvider {
            kind: ProviderKind::OpenAi,
            preset: Preset::Custom,
            api: Some(OpenAiApi::Responses),
            name: "Gateway".to_owned(),
            base_url: Some("https://gateway.example.com/v1".to_owned()),
            api_key: None,
            headers: Default::default(),
            tags: Vec::new(),
        };
        let custom = f.service.create(&caller, custom).await.unwrap();
        assert_eq!(custom.api(), Some(OpenAiApi::Responses));
        let stored = f.service.get(&caller, custom.id()).await.unwrap();
        assert_eq!(stored.provider.api(), Some(OpenAiApi::Responses));

        let refused = NewProvider {
            api: Some(OpenAiApi::Responses),
            ..ollama("http://127.0.0.1:11434/v1")
        };
        let error = f.service.create(&caller, refused).await.unwrap_err();
        assert_eq!(validation_field(&error), Some("api"));
        let switched = f
            .service
            .update(
                &caller,
                custom.id(),
                ProviderUpdate {
                    api: Some(OpenAiApi::ChatCompletions),
                    ..ProviderUpdate::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(switched.api(), Some(OpenAiApi::ChatCompletions));
    }

    #[tokio::test]
    async fn refresh_leaves_large_lists_for_the_user_to_pick() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        let listed: Vec<RemoteModel> = (0..=MODEL_AUTO_ENABLE_MAX)
            .map(|index| remote_model(&format!("model-{index}")))
            .collect();
        f.gateway.push_models(listed);
        let report = f.service.refresh(&caller, provider.id()).await.unwrap();
        assert_eq!(report.added, 21);
        assert_eq!(report.enabled, 0);
    }

    #[tokio::test]
    async fn refresh_refuses_lists_a_connection_cannot_keep() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        let stored = || async {
            ModelRepository::list(
                f.store.as_ref(),
                caller.user_id,
                ModelQuery::provider(provider.id()),
            )
            .await
            .unwrap()
        };

        let too_many: Vec<RemoteModel> = (0..=MAX_MODELS_PER_PROVIDER)
            .map(|index| remote_model(&format!("m{index}")))
            .collect();
        f.gateway.push_models(too_many);
        let error = f.service.refresh(&caller, provider.id()).await.unwrap_err();
        assert_eq!(error.code(), BAD_LIST);
        assert_eq!(
            error.to_string(),
            "The provider listed more than 2000 models, more than a connection can keep."
        );
        assert!(stored().await.is_empty(), "nothing is stored");

        let long_id = "x".repeat(MODEL_ID_MAX_CHARS + 1);
        f.gateway
            .push_models(vec![remote_model("ok"), remote_model(&long_id)]);
        let error = f.service.refresh(&caller, provider.id()).await.unwrap_err();
        assert_eq!(error.code(), BAD_LIST);
        assert!(stored().await.is_empty());

        let mut wordy = remote_model(&"y".repeat(MODEL_ID_MAX_CHARS));
        wordy.display_name = "é".repeat(NAME_MAX_CHARS + 50);
        f.gateway.push_models(vec![wordy]);
        f.service.refresh(&caller, provider.id()).await.unwrap();
        let models = stored().await;
        assert_eq!(models[0].display_name(), "é".repeat(NAME_MAX_CHARS));
    }

    #[tokio::test]
    async fn refresh_marks_missing_models_unavailable_and_keeps_user_settings() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        f.gateway
            .push_models(vec![remote_model("a"), remote_model("b")]);
        f.service.refresh(&caller, provider.id()).await.unwrap();

        let mut vision = remote_model("a");
        vision.reported = ReportedCapabilities {
            vision: Some(true),
            ..ReportedCapabilities::default()
        };
        vision.display_name = "Renamed upstream".to_owned();
        f.gateway.push_models(vec![vision, remote_model("c")]);
        let report = f.service.refresh(&caller, provider.id()).await.unwrap();
        assert_eq!(
            report,
            SyncReport {
                added: 1,
                updated: 1,
                unavailable: 1,
                enabled: 1
            }
        );
        let models = ModelRepository::list(
            f.store.as_ref(),
            caller.user_id,
            ModelQuery::provider(provider.id()),
        )
        .await
        .unwrap();
        let by_id = |id: &str| models.iter().find(|model| model.remote_id() == id).unwrap();
        assert!(by_id("a").available());
        assert!(
            by_id("a").capabilities().vision,
            "detected capabilities are replaced"
        );
        assert_eq!(
            by_id("a").display_name(),
            "Model a",
            "the stored name stays"
        );
        assert!(!by_id("b").available(), "never deleted, only unavailable");
        assert!(by_id("c").available());
    }

    #[tokio::test]
    async fn deletes_a_connection_with_its_models() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        f.gateway.push_models(vec![remote_model("a")]);
        f.service.refresh(&caller, provider.id()).await.unwrap();
        f.service.delete(&caller, provider.id()).await.unwrap();
        assert!(f.service.list(&caller).await.unwrap().is_empty());
        let models = ModelRepository::list(f.store.as_ref(), caller.user_id, ModelQuery::default())
            .await
            .unwrap();
        assert!(models.is_empty());
        let error = f.service.delete(&caller, provider.id()).await.unwrap_err();
        assert!(matches!(error, DomainError::EntityNotFound { .. }));
    }

    fn headers(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn gateway(headers: BTreeMap<String, String>) -> NewProvider {
        NewProvider {
            kind: ProviderKind::OpenAi,
            preset: Preset::Custom,
            api: None,
            name: "Gateway".to_owned(),
            base_url: Some("https://llm.example.com/v1".to_owned()),
            api_key: Some("sk-1".to_owned()),
            headers,
            tags: Vec::new(),
        }
    }

    fn access() -> BTreeMap<String, String> {
        headers(&[
            ("CF-Access-Client-Id", "id.access"),
            ("CF-Access-Client-Secret", "TOPSECRET"),
        ])
    }

    fn opened(f: &Fixture, provider: &Provider) -> Vec<(String, Secret)> {
        let sealed = provider.headers_sealed().expect("sealed headers");
        let secret = f.cipher.open(sealed, &provider.headers_context()).unwrap();
        ProviderHeaders::open(&secret).unwrap()
    }

    #[test]
    fn inputs_never_print_header_values() {
        let new = gateway(access());
        let update = ProviderUpdate {
            headers: Some(access()),
            ..ProviderUpdate::default()
        };
        for printed in [format!("{new:?}"), format!("{update:?}")] {
            assert!(!printed.contains("TOPSECRET"), "{printed}");
            assert!(printed.contains("CF-Access-Client-Secret"), "{printed}");
        }
    }

    #[tokio::test]
    async fn seals_custom_headers_bound_to_the_row_and_sends_them() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f.service.create(&caller, gateway(access())).await.unwrap();
        assert_eq!(
            opened(&f, &provider),
            [
                ("CF-Access-Client-Id".to_owned(), Secret::new("id.access")),
                (
                    "CF-Access-Client-Secret".to_owned(),
                    Secret::new("TOPSECRET")
                ),
            ]
        );
        assert!(
            f.cipher
                .open(provider.headers_sealed().unwrap(), &provider.key_context())
                .is_err(),
            "sealed for the headers column only"
        );
        assert_eq!(
            f.service.header_names(&provider),
            ["CF-Access-Client-Id", "CF-Access-Client-Secret"]
        );
        let details = f.service.get(&caller, provider.id()).await.unwrap();
        assert_eq!(details.headers, KeyState::Set);

        f.gateway.push_models(vec![remote_model("a")]);
        f.service.refresh(&caller, provider.id()).await.unwrap();
        let targets = f.gateway.targets();
        let target = targets.last().expect("a model list");
        assert_eq!(target.headers.len(), 2, "the model list carries them");
        assert_eq!(target.headers[1].1, Secret::new("TOPSECRET"));
        assert_eq!(target.api_key, Some(Secret::new("sk-1")));
    }

    #[tokio::test]
    async fn refuses_the_adapters_own_headers() {
        let f = fixture(PrivateNetwork::Admins);
        for name in ["Authorization", "x-api-key", "Content-Type", "HOST"] {
            let error = f
                .service
                .create(&actor(), gateway(headers(&[(name, "x")])))
                .await
                .unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("The {name} header is set by Copilot.")
            );
            assert_eq!(validation_field(&error), Some("headers"));
        }
        assert!(f.gateway.probe_targets().is_empty(), "nothing is sent");
    }

    #[tokio::test]
    async fn replaces_keeps_and_removes_the_headers() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f.service.create(&caller, gateway(access())).await.unwrap();

        let renamed = ProviderUpdate {
            name: Some("Work".to_owned()),
            ..ProviderUpdate::default()
        };
        let kept = f
            .service
            .update(&caller, provider.id(), renamed)
            .await
            .unwrap();
        assert_eq!(opened(&f, &kept).len(), 2, "an absent map keeps them");

        let replaced = ProviderUpdate {
            headers: Some(headers(&[("X-Team", "core")])),
            ..ProviderUpdate::default()
        };
        let replaced = f
            .service
            .update(&caller, provider.id(), replaced)
            .await
            .unwrap();
        assert_eq!(
            opened(&f, &replaced),
            [("X-Team".to_owned(), Secret::new("core"))]
        );

        let invalid = ProviderUpdate {
            headers: Some(headers(&[("anthropic-version", "1")])),
            ..ProviderUpdate::default()
        };
        let error = f
            .service
            .update(&caller, provider.id(), invalid)
            .await
            .unwrap_err();
        assert_eq!(validation_field(&error), Some("headers"));

        let removed = ProviderUpdate {
            headers: Some(BTreeMap::new()),
            ..ProviderUpdate::default()
        };
        let removed = f
            .service
            .update(&caller, provider.id(), removed)
            .await
            .unwrap();
        assert_eq!(removed.headers_sealed(), None, "an empty map removes them");
        assert!(removed.has_key(), "the key stays");
    }

    #[tokio::test]
    async fn clears_the_headers_when_the_origin_changes_unless_new_ones_come() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f.service.create(&caller, gateway(access())).await.unwrap();

        let path = ProviderUpdate {
            base_url: Some("https://llm.example.com/v2".to_owned()),
            ..ProviderUpdate::default()
        };
        let moved = f
            .service
            .update(&caller, provider.id(), path)
            .await
            .unwrap();
        assert!(moved.headers_sealed().is_some(), "a path change keeps them");

        let with_new = ProviderUpdate {
            base_url: Some("https://other.example.com/v1".to_owned()),
            headers: Some(headers(&[("X-Team", "core")])),
            ..ProviderUpdate::default()
        };
        let moved = f
            .service
            .update(&caller, provider.id(), with_new)
            .await
            .unwrap();
        assert_eq!(
            opened(&f, &moved),
            [("X-Team".to_owned(), Secret::new("core"))]
        );
        assert!(!moved.has_key(), "the key went");

        let elsewhere = ProviderUpdate {
            base_url: Some("https://third.example.com/v1".to_owned()),
            ..ProviderUpdate::default()
        };
        let moved = f
            .service
            .update(&caller, provider.id(), elsewhere)
            .await
            .unwrap();
        assert_eq!(moved.headers_sealed(), None, "a new origin clears them");
    }

    #[tokio::test]
    async fn reports_headers_that_no_longer_open() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f.service.create(&caller, gateway(access())).await.unwrap();
        f.cipher.rotate();
        let details = f.service.get(&caller, provider.id()).await.unwrap();
        assert_eq!(details.headers, KeyState::Unreadable);
        assert!(f.service.header_names(&provider).is_empty());
        let error = f.service.refresh(&caller, provider.id()).await.unwrap_err();
        assert_eq!(error.code(), SECRET_UNREADABLE);
    }

    #[tokio::test]
    async fn detects_the_api_of_an_own_server_when_none_is_given() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        f.gateway.push_probe(Some(true));
        let responses = f.service.create(&caller, gateway(access())).await.unwrap();
        assert_eq!(responses.api(), Some(OpenAiApi::Responses));
        let probes = f.gateway.probe_targets();
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].api_key, Some(Secret::new("sk-1")));
        assert_eq!(probes[0].headers.len(), 2, "the probe carries the headers");
        assert_eq!(probes[0].base_url.as_str(), "https://llm.example.com/v1");

        f.gateway.push_probe(Some(false));
        let chat = f.service.create(&caller, gateway(access())).await.unwrap();
        assert_eq!(chat.api(), Some(OpenAiApi::ChatCompletions));

        // Unreachable, rejected credentials, a server error: never fails the creation.
        f.gateway.push_probe(None);
        let unknown = f.service.create(&caller, gateway(access())).await.unwrap();
        assert_eq!(unknown.api(), Some(OpenAiApi::ChatCompletions));
        assert_eq!(f.service.list(&caller).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn asks_no_server_when_the_api_is_known() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let mut chosen = gateway(BTreeMap::new());
        chosen.api = Some(OpenAiApi::ChatCompletions);
        f.gateway.push_probe(Some(true));
        let chosen = f.service.create(&caller, chosen).await.unwrap();
        assert_eq!(chosen.api(), Some(OpenAiApi::ChatCompletions), "as given");
        let hosted = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        assert_eq!(
            hosted.api(),
            Some(OpenAiApi::Responses),
            "the preset default"
        );
        let mut claude = gateway(BTreeMap::new());
        claude.kind = ProviderKind::Anthropic;
        let claude = f.service.create(&caller, claude).await.unwrap();
        assert_eq!(claude.api(), None);
        assert!(f.gateway.probe_targets().is_empty());
    }

    #[tokio::test]
    async fn detects_the_api_again_and_stores_it() {
        let f = fixture(PrivateNetwork::Admins);
        let caller = actor();
        let provider = f.service.create(&caller, gateway(access())).await.unwrap();
        assert_eq!(provider.api(), Some(OpenAiApi::ChatCompletions));

        f.gateway.push_probe(Some(true));
        let found = f.service.detect(&caller, provider.id()).await.unwrap();
        assert!(found.detected);
        assert_eq!(found.provider.api(), Some(OpenAiApi::Responses));
        let details = f.service.get(&caller, provider.id()).await.unwrap();
        assert_eq!(details.provider.api(), Some(OpenAiApi::Responses), "stored");

        f.gateway.push_probe(None);
        let unknown = f.service.detect(&caller, provider.id()).await.unwrap();
        assert!(!unknown.detected);
        assert_eq!(unknown.provider.api(), Some(OpenAiApi::ChatCompletions));

        let hosted = f
            .service
            .create(&caller, openai(Some("sk-1")))
            .await
            .unwrap();
        let error = f.service.detect(&caller, hosted.id()).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "Copilot detects the API of your own OpenAI-compatible servers only."
        );
        let error = f.service.detect(&actor(), provider.id()).await.unwrap_err();
        assert!(matches!(error, DomainError::EntityNotFound { .. }));
    }
}
