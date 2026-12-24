//! Provider connections and their models.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, PoisonError, RwLock};

use chrono::{DateTime, Utc};

use crate::domains::access::Audience;
use crate::domains::provider::capabilities::{Capabilities, CapabilityOverrides, Locks};
use crate::domains::provider::headers::ProviderHeaders;
use crate::domains::provider::price::Price;
use crate::domains::provider::values::{Dialect, OpenAiApi, Preset, ProviderKind};
use crate::ports::llm_gateway::{ModelTarget, ProviderTarget};
use crate::shared::base_url::BaseUrl;
use crate::shared::constants::{MODEL_ID_MAX_CHARS, NAME_MAX_CHARS};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ModelId, ProviderId};
use crate::shared::net::NetworkScope;
use crate::shared::secret::{REDACTED, Secret};
use crate::shared::tags::Tags;
use crate::shared::text;

/// Longest key of a connection.
const KEY_MAX_CHARS: usize = 64;

/// A connection as the providers file describes it, before [`Provider::define`] checks it.
#[derive(Clone)]
pub struct NewProvider {
    /// Its key in the file, which it is known by across restarts: lowercase letters, digits,
    /// and `-`.
    pub key: String,
    /// `None` takes the key.
    pub name: Option<String>,
    pub preset: Preset,
    /// `None` takes `anthropic` for the preset of that name, else `openai`.
    pub kind: Option<ProviderKind>,
    /// `None` takes the preset's default ([`OpenAiApi::default_for`]).
    pub api: Option<OpenAiApi>,
    /// `None` takes the preset's base URL (`custom` has none).
    pub base_url: Option<String>,
    /// Blank means no key.
    pub api_key: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub tags: Vec<String>,
    pub audience: Audience,
    /// The models people may use; empty permits every model the provider lists.
    pub models: Vec<ModelRule>,
}

impl NewProvider {
    pub fn new(key: &str, preset: Preset) -> Self {
        Self {
            key: key.to_owned(),
            name: None,
            preset,
            kind: None,
            api: None,
            base_url: None,
            api_key: None,
            headers: BTreeMap::new(),
            tags: Vec::new(),
            audience: Audience::Everyone,
            models: Vec::new(),
        }
    }
}

/// Never prints the API key or a header value.
impl std::fmt::Debug for NewProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NewProvider")
            .field("key", &self.key)
            .field("preset", &self.preset)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// A model the providers file permits, with what the file says about it. Values it leaves out
/// come from the provider's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelRule {
    pub remote_id: String,
    pub display_name: Option<String>,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub capabilities: CapabilityOverrides,
    pub price: Option<Price>,
}

impl ModelRule {
    pub fn new(remote_id: &str) -> Self {
        Self {
            remote_id: remote_id.to_owned(),
            ..Self::default()
        }
    }
}

/// A connection to a model provider, from the providers file. It lives in memory only: the
/// database knows its id, name, and audience, never its address, key, or headers.
#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    id: ProviderId,
    key: String,
    name: String,
    kind: ProviderKind,
    preset: Preset,
    /// `Some` exactly for `openai` connections.
    api: Option<OpenAiApi>,
    base_url: BaseUrl,
    api_key: Option<Secret>,
    headers: Vec<(String, Secret)>,
    /// LiteLLM tags sent with every answer of a chat that names none of its own.
    tags: Tags,
    audience: Audience,
    models: Vec<ModelRule>,
    network: NetworkScope,
}

impl Provider {
    /// Checks a connection of the providers file. `network` is where it may connect to.
    pub fn define(input: NewProvider, network: NetworkScope) -> DomainResult<Self> {
        let key = provider_key(&input.key)?;
        let preset = input.preset;
        let kind = input.kind.unwrap_or(match preset {
            Preset::Anthropic => ProviderKind::Anthropic,
            _ => ProviderKind::OpenAi,
        });
        if !preset.fits(kind) {
            return Err(DomainError::validation(format!(
                "The {preset} preset does not exist for {kind} connections."
            )));
        }
        if let Some(api) = input.api
            && !api.fits(kind, preset)
        {
            return Err(DomainError::validation(match kind {
                ProviderKind::Anthropic => {
                    "Anthropic connections use the Messages API; there is no API to choose."
                        .to_owned()
                }
                ProviderKind::OpenAi => format!("The {preset} preset uses Chat Completions."),
            }));
        }
        let api = input.api.or(OpenAiApi::default_for(kind, preset));
        let base_url = input
            .base_url
            .as_deref()
            .or(preset.base_url())
            .ok_or_else(|| {
                DomainError::validation("Enter the base URL of this connection (base_url).")
            })?;
        let name = input.name.as_deref().unwrap_or(&key);
        let mut seen = HashSet::new();
        for rule in &input.models {
            check_rule(rule, &Locks::new(kind, preset, api, &rule.remote_id))?;
            if !seen.insert(rule.remote_id.as_str()) {
                return Err(DomainError::validation(format!(
                    "The model {} is listed twice.",
                    rule.remote_id
                )));
            }
        }
        Ok(Self {
            id: ProviderId::of_key(&key),
            name: text::name(name, "Provider name", "name", NAME_MAX_CHARS)?,
            key,
            kind,
            preset,
            api,
            base_url: BaseUrl::parse(base_url, network)?,
            api_key: input
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|key| !key.is_empty())
                .map(Secret::new),
            headers: ProviderHeaders::new(&input.headers)?.into_secrets(),
            tags: Tags::parse(&input.tags)?,
            audience: input.audience,
            models: input.models,
            network,
        })
    }

    pub fn dialect(&self) -> Dialect {
        Dialect::new(self.kind, self.preset)
    }

    /// The adapter's view of this connection.
    pub fn target(&self) -> ProviderTarget {
        ProviderTarget {
            provider_id: self.id,
            kind: self.kind,
            preset: self.preset,
            api: self.api,
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            headers: self.headers.clone(),
            network: self.network,
        }
    }

    /// What the file says about a model.
    pub fn rule(&self, remote_id: &str) -> Option<&ModelRule> {
        self.models.iter().find(|rule| rule.remote_id == remote_id)
    }

    /// Derived from the key, so it is the same after every start.
    pub fn id(&self) -> ProviderId {
        self.id
    }

    /// Its key in the providers file.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> ProviderKind {
        self.kind
    }

    pub fn preset(&self) -> Preset {
        self.preset
    }

    /// The OpenAI API of an `openai` connection; `None` for `anthropic` ones.
    pub fn api(&self) -> Option<OpenAiApi> {
        self.api
    }

    pub fn base_url(&self) -> &BaseUrl {
        &self.base_url
    }

    pub fn has_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// The names of the custom headers; their values never leave the adapter.
    pub fn header_names(&self) -> Vec<String> {
        self.headers.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The default LiteLLM tags of this connection's answers.
    pub fn tags(&self) -> &Tags {
        &self.tags
    }

    /// Who may use it: everyone, or the users granted its models.
    pub fn audience(&self) -> Audience {
        self.audience
    }

    /// The models the file permits; empty permits every model the provider lists.
    pub fn models(&self) -> &[ModelRule] {
        &self.models
    }
}

/// The connections to AI providers and the model new chats start with, shared by every service.
/// The server reads them once from its file. An encrypted account has its own, which the person
/// changes while the app runs ([`Connections::replace`]).
#[derive(Clone, Debug, Default)]
pub struct Connections(Arc<RwLock<Arc<Catalog>>>);

#[derive(Debug, Default)]
struct Catalog {
    providers: Vec<Provider>,
    default_model: Option<(ProviderId, String)>,
}

impl Connections {
    /// `default_model` is `<connection key>/<model id>`.
    pub fn new(providers: Vec<Provider>, default_model: Option<&str>) -> DomainResult<Self> {
        let mut keys = HashSet::new();
        if let Some(twice) = providers
            .iter()
            .find(|provider| !keys.insert(provider.key()))
        {
            return Err(DomainError::validation(format!(
                "The connection {} is defined twice.",
                twice.key()
            )));
        }
        let default_model = default_model
            .map(|text| {
                text.split_once('/')
                    .and_then(|(key, model)| {
                        let provider = providers.iter().find(|provider| provider.key() == key)?;
                        let permitted =
                            provider.models.is_empty() || provider.rule(model).is_some();
                        (permitted && !model.is_empty()).then(|| (provider.id(), model.to_owned()))
                    })
                    .ok_or_else(|| {
                        DomainError::validation(
                            "The default model must be <connection>/<model id>, with a model that \
                             connection permits.",
                        )
                    })
            })
            .transpose()?;
        let catalog = Catalog {
            providers,
            default_model,
        };
        Ok(Self(Arc::new(RwLock::new(Arc::new(catalog)))))
    }

    /// Gives every service the connections of `other`. Answers under way go on with the old ones.
    pub fn replace(&self, other: &Self) {
        let catalog = other.catalog();
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = catalog;
    }

    fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// The connection and the model of `<connection key>/<model id>`.
    #[cfg(feature = "rag")]
    pub(crate) fn named<'a>(&self, name: &'a str) -> Option<(Provider, &'a str)> {
        let (key, model) = name.split_once('/')?;
        let mut all = self.all().into_iter();
        let provider = all.find(|provider| provider.key() == key)?;
        (!model.trim().is_empty()).then_some((provider, model))
    }

    pub fn get(&self, id: ProviderId) -> Option<Provider> {
        let catalog = self.catalog();
        let mut all = catalog.providers.iter();
        all.find(|provider| provider.id() == id).cloned()
    }

    /// In the file's order.
    pub fn all(&self) -> Vec<Provider> {
        self.catalog().providers.clone()
    }

    /// Whether no connection is configured, so Copilot has no AI to offer.
    pub fn is_empty(&self) -> bool {
        self.catalog().providers.is_empty()
    }

    /// Whether new chats start with `model`.
    pub fn is_default(&self, model: &Model) -> bool {
        self.catalog()
            .default_model
            .as_ref()
            .is_some_and(|(provider, remote_id)| {
                *provider == model.provider_id() && remote_id == model.remote_id()
            })
    }

    /// What answers when nobody picked a model: the default one, else the first of the picker.
    pub fn usual(&self, models: &[Model]) -> Option<ModelId> {
        let offered = |model: &&Model| self.get(model.provider_id()).is_some();
        let place = |model: &&Model| {
            let provider = self.get(model.provider_id());
            let connection = provider.map(|provider| provider.name().to_owned());
            (connection, model.display_name().to_owned())
        };
        models
            .iter()
            .find(|model| offered(model) && self.is_default(model))
            .or_else(|| models.iter().filter(offered).min_by_key(place))
            .map(Model::id)
    }
}

fn provider_key(key: &str) -> DomainResult<String> {
    let valid = (1..=KEY_MAX_CHARS).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if valid {
        Ok(key.to_owned())
    } else {
        Err(DomainError::validation(format!(
            "A connection's key is 1 to {KEY_MAX_CHARS} lowercase letters, digits, and dashes."
        )))
    }
}

fn check_rule(rule: &ModelRule, locks: &Locks) -> DomainResult<()> {
    let id = &rule.remote_id;
    if id.trim() != id || id.is_empty() || id.chars().count() > MODEL_ID_MAX_CHARS {
        return Err(DomainError::validation(format!(
            "A model id is 1 to {MODEL_ID_MAX_CHARS} characters, without spaces around it."
        )));
    }
    let fail = |message: String| Err(DomainError::validation(format!("Model {id}: {message}")));
    if let Some(name) = &rule.display_name {
        text::name(name, "Model name", "name", NAME_MAX_CHARS)?;
    }
    // The columns are Postgres `integer`.
    let limits = [rule.context_window, rule.max_output_tokens];
    if limits
        .into_iter()
        .flatten()
        .any(|value| value == 0 || i32::try_from(value).is_err())
    {
        return fail("token limits must be between 1 and 2147483647.".to_owned());
    }
    if let (Some(window), Some(output)) = (rule.context_window, rule.max_output_tokens)
        && output >= window
    {
        return fail("max_output_tokens must be less than context_window.".to_owned());
    }
    if let Some(lock) = rule.capabilities.flags().find_map(|flag| locks.get(flag)) {
        return fail(format!(
            "{} cannot be changed. {}",
            lock.capability.label(),
            lock.reason
        ));
    }
    if let Some(price) = rule.price
        && let Err(error) = price.check()
    {
        return fail(error.to_string());
    }
    Ok(())
}

/// A model of a provider connection (`models`), written when the connection's list is read
/// (`ModelRepository::sync`). One the connection no longer offers becomes unavailable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Model {
    id: ModelId,
    provider_id: ProviderId,
    remote_id: String,
    display_name: String,
    available: bool,
    context_window: Option<u32>,
    max_output_tokens: Option<u32>,
    capabilities: Capabilities,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Every field of a stored model, for [`Model::restore`].
#[derive(Clone, Debug)]
pub struct ModelParts {
    pub id: ModelId,
    pub provider_id: ProviderId,
    pub remote_id: String,
    pub display_name: String,
    /// Offered by its connection, which is still in the providers file.
    pub available: bool,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    /// Detected capabilities, before the file's overrides and the locks.
    pub capabilities: Capabilities,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Model {
    pub fn restore(parts: ModelParts) -> Self {
        Self {
            id: parts.id,
            provider_id: parts.provider_id,
            remote_id: parts.remote_id,
            display_name: parts.display_name,
            available: parts.available,
            context_window: parts.context_window,
            max_output_tokens: parts.max_output_tokens,
            capabilities: parts.capabilities,
            created_at: parts.created_at,
            updated_at: parts.updated_at,
        }
    }

    /// The locked flags of this model on `provider`.
    pub fn locks(&self, provider: &Provider) -> Locks {
        Locks::new(
            provider.kind(),
            provider.preset(),
            provider.api(),
            &self.remote_id,
        )
    }

    /// What the model can do once the file's overrides and the locks apply.
    pub fn effective(&self, provider: &Provider) -> Capabilities {
        let overrides = provider
            .rule(&self.remote_id)
            .map(|rule| rule.capabilities.clone())
            .unwrap_or_default();
        Capabilities::effective(&self.capabilities, &overrides, &self.locks(provider))
    }

    /// The adapter's view of this model, without tags (a turn sets its effective tags).
    pub fn target(&self, provider: &Provider) -> ModelTarget {
        ModelTarget {
            provider: provider.target(),
            remote_id: self.remote_id.clone(),
            dialect: provider.dialect(),
            tags: Tags::default(),
        }
    }

    pub fn id(&self) -> ModelId {
        self.id
    }

    pub fn provider_id(&self) -> ProviderId {
        self.provider_id
    }

    pub fn remote_id(&self) -> &str {
        &self.remote_id
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn context_window(&self) -> Option<u32> {
        self.context_window
    }

    pub fn max_output_tokens(&self) -> Option<u32> {
        self.max_output_tokens
    }

    /// Detected capabilities, before overrides and locks.
    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::provider::capabilities::Capability;

    fn define(input: NewProvider) -> DomainResult<Provider> {
        Provider::define(input, NetworkScope::Private)
    }

    fn message(input: NewProvider) -> String {
        define(input).expect_err("refused").to_string()
    }

    #[test]
    fn a_preset_fills_in_what_the_file_leaves_out() {
        let claude = define(NewProvider::new("claude", Preset::Anthropic)).unwrap();
        assert_eq!(claude.kind(), ProviderKind::Anthropic);
        assert_eq!(claude.api(), None);
        assert_eq!(claude.name(), "claude");
        assert_eq!(claude.base_url().as_str(), "https://api.anthropic.com");
        assert!(!claude.has_key());

        let openai = define(NewProvider::new("openai", Preset::OpenAi)).unwrap();
        assert_eq!(openai.api(), Some(OpenAiApi::Responses));

        let ollama = define(NewProvider::new("local", Preset::Ollama)).unwrap();
        assert_eq!(ollama.base_url().as_str(), "http://localhost:11434/v1");
    }

    #[test]
    fn a_connection_keeps_its_id_across_starts() {
        let first = define(NewProvider::new("local", Preset::Ollama)).unwrap();
        let mut moved = NewProvider::new("local", Preset::Custom);
        moved.base_url = Some("https://llm.example.com/v1".to_owned());
        assert_eq!(define(moved).unwrap().id(), first.id());
        let other = define(NewProvider::new("other", Preset::Ollama)).unwrap();
        assert_ne!(other.id(), first.id());
    }

    #[test]
    fn every_copy_of_the_connections_changes_together() {
        let named = |key| define(NewProvider::new(key, Preset::Ollama)).unwrap();
        let connections = Connections::new(vec![named("old")], None).unwrap();
        let copy = connections.clone();
        connections.replace(&Connections::new(vec![named("new")], None).unwrap());
        assert_eq!(copy.all()[0].key(), "new");
        assert!(copy.get(named("old").id()).is_none());
    }

    #[test]
    fn refuses_settings_that_do_not_fit() {
        for key in ["", "Up", "a b", "a/b", &"k".repeat(65)] {
            assert!(
                define(NewProvider::new(key, Preset::OpenAi)).is_err(),
                "{key}"
            );
        }
        assert!(message(NewProvider::new("own", Preset::Custom)).contains("base_url"));
        assert_eq!(
            message(NewProvider {
                api: Some(OpenAiApi::Responses),
                ..NewProvider::new("local", Preset::Ollama)
            }),
            "The ollama preset uses Chat Completions."
        );
        assert!(
            message(NewProvider {
                kind: Some(ProviderKind::Anthropic),
                ..NewProvider::new("g", Preset::Gemini)
            })
            .contains("does not exist")
        );
        let private = NewProvider::new("local", Preset::Ollama);
        assert!(Provider::define(private, NetworkScope::Public).is_err());
    }

    #[test]
    fn refuses_model_rules_that_cannot_apply() {
        let with = |rule: ModelRule| NewProvider {
            models: vec![rule],
            ..NewProvider::new("claude", Preset::Anthropic)
        };
        assert!(message(with(ModelRule::new(" x"))).contains("model id"));
        assert!(
            message(with(ModelRule {
                context_window: Some(10),
                max_output_tokens: Some(10),
                ..ModelRule::new("m")
            }))
            .starts_with("Model m: max_output_tokens")
        );
        assert!(
            message(with(ModelRule {
                context_window: Some(0),
                ..ModelRule::new("m")
            }))
            .contains("token limits")
        );
        assert!(
            message(with(ModelRule {
                capabilities: CapabilityOverrides {
                    audio_in: Some(true),
                    ..CapabilityOverrides::default()
                },
                ..ModelRule::new("m")
            }))
            .contains(Capability::AudioIn.label())
        );
        let twice = NewProvider {
            models: vec![ModelRule::new("m"), ModelRule::new("m")],
            ..NewProvider::new("claude", Preset::Anthropic)
        };
        assert_eq!(message(twice), "The model m is listed twice.");
    }

    #[test]
    fn never_prints_secrets() {
        let input = NewProvider {
            api_key: Some("sk-secret".to_owned()),
            headers: BTreeMap::from([("X-Access".to_owned(), "header-secret".to_owned())]),
            ..NewProvider::new("claude", Preset::Anthropic)
        };
        let printed = format!("{input:?} {:?}", define(input.clone()).unwrap());
        assert!(!printed.contains("sk-secret"), "{printed}");
        assert!(!printed.contains("header-secret"), "{printed}");
        assert!(printed.contains("X-Access"), "{printed}");
    }

    #[test]
    fn the_default_model_is_one_a_connection_permits() {
        let providers = || {
            vec![
                define(NewProvider::new("any", Preset::OpenRouter)).unwrap(),
                define(NewProvider {
                    models: vec![ModelRule::new("claude-a")],
                    ..NewProvider::new("claude", Preset::Anthropic)
                })
                .unwrap(),
            ]
        };
        for fits in ["any/vendor/model", "claude/claude-a"] {
            assert!(Connections::new(providers(), Some(fits)).is_ok(), "{fits}");
        }
        for wrong in ["claude/claude-b", "gone/m", "any/", "any"] {
            assert!(
                Connections::new(providers(), Some(wrong)).is_err(),
                "{wrong}"
            );
        }
        let mut twice = providers();
        twice.push(twice[0].clone());
        assert!(Connections::new(twice, None).is_err());
        assert!(Connections::default().is_empty());
    }
}
