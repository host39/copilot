//! What an encrypted account keeps of a connection to an AI provider. The operator's connections
//! stay on the server, so the account brings its own.

use std::collections::BTreeMap;

use copilot_contracts::{
    BackgroundModels, ConnectionRequest, ModelChoice, Preset, ProviderApi, ProviderKind,
    SearchModelChoice,
};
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
    /// The model of this connection that searches documents by meaning.
    search: Option<SearchModel>,
    /// The id of the model of this connection that reads scanned pages.
    scans: Option<String>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchModel {
    id: String,
    query_prefix: String,
    document_prefix: String,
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
            search: before.and_then(|before| before.search.clone()),
            scans: before.and_then(|before| before.scans.clone()),
        })
    }

    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// The definition with what `models` says about the connection `id`.
    pub fn with_models(&self, id: Uuid, models: &BackgroundModels) -> Self {
        let search = models.search.as_ref().filter(|it| it.connection_id == id);
        let scans = models.scans.as_ref().filter(|it| it.connection_id == id);
        Self {
            search: search.map(|model| SearchModel {
                id: model.model.clone(),
                query_prefix: model.query_prefix.clone(),
                document_prefix: model.document_prefix.clone(),
            }),
            scans: scans.map(|model| model.model.clone()),
            ..self.clone()
        }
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

/// The models that work in the background. When two devices chose one each, the older connection
/// counts.
pub fn background_models(all: &[(Uuid, Definition)]) -> BackgroundModels {
    let search = all.iter().find_map(|(id, definition)| {
        let model = definition.search.clone()?;
        Some(SearchModelChoice {
            connection_id: *id,
            model: model.id,
            query_prefix: model.query_prefix,
            document_prefix: model.document_prefix,
        })
    });
    let scans = all.iter().find_map(|(id, definition)| {
        Some(ModelChoice {
            connection_id: *id,
            model: definition.scans.clone()?,
        })
    });
    BackgroundModels { search, scans }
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
