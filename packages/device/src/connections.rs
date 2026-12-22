//! What an encrypted account keeps of a connection to an AI provider. The operator's connections
//! stay on the server, so the account brings its own.

use std::collections::BTreeMap;

use copilot_contracts::{ConnectionRequest, Preset, ProviderApi, ProviderKind};
use copilot_core::{DomainError, DomainResult, ModelRule, NetworkScope, NewProvider, Provider};
use copilot_routes::wire::convert::ToCore;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Sealed like every record, so the key is in it as it is.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Definition {
    name: String,
    preset: Preset,
    kind: Option<ProviderKind>,
    api: Option<ProviderApi>,
    base_url: Option<String>,
    api_key: Option<String>,
    headers: BTreeMap<String, String>,
    models: Vec<String>,
}

impl Definition {
    /// What the person entered, with the secrets of `before` where they left them.
    pub fn new(input: ConnectionRequest, before: Option<&Self>) -> DomainResult<Self> {
        let mut headers = BTreeMap::new();
        for (name, value) in input.headers {
            let known = || before.and_then(|before| before.headers.get(&name).cloned());
            let value = value.or_else(known).ok_or_else(|| {
                DomainError::validation(format!("Enter a value for the header {name}."))
                    .with_field("headers")
            })?;
            headers.insert(name, value);
        }
        Ok(Self {
            name: input.name,
            preset: input.preset,
            kind: input.kind,
            api: input.api,
            base_url: input.base_url,
            api_key: input
                .api_key
                .unwrap_or_else(|| before.and_then(|before| before.api_key.clone())),
            headers,
            models: input.models,
        })
    }

    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// The connection, which may also reach the person's own network.
    pub fn provider(&self, id: Uuid) -> DomainResult<Provider> {
        let input = NewProvider {
            name: Some(self.name.clone()),
            kind: self.kind.map(ToCore::to_core),
            api: self.api.map(ToCore::to_core),
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            headers: self.headers.clone(),
            models: self.models.iter().map(|id| ModelRule::new(id)).collect(),
            ..NewProvider::new(&id.to_string(), self.preset.to_core())
        };
        Provider::define(input, NetworkScope::Private)
    }
}

/// Never prints the key or a header.
impl std::fmt::Debug for Definition {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Definition")
            .field("name", &self.name)
            .field("preset", &self.preset)
            .finish_non_exhaustive()
    }
}
