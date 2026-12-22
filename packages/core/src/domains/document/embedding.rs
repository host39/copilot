//! The embedding model of the providers file, which turns texts into vectors that say how close
//! their meanings are.

use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::domains::document::ports::EmbeddingTarget;
use crate::domains::provider::{Connections, ProviderKind};
use crate::shared::errors::{DomainError, DomainResult};

/// The most numbers a vector may have.
const DIMENSIONS_MAX: u32 = 4_096;
const PREFIX_MAX_CHARS: usize = 500;
/// Where a document's prefix takes the title.
const TITLE: &str = "{title}";

/// `[embedding]` as the operator wrote it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewEmbedding {
    /// `<connection key>/<model id>`.
    pub model: String,
    /// `None` takes the vectors as the model gives them.
    pub dimensions: Option<u32>,
    pub query_prefix: String,
    pub document_prefix: String,
    /// US dollars per million tokens.
    pub price: f64,
}

/// Names a model with its size and prefixes. Only vectors with the same tag can be compared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModelTag(Uuid);

impl ModelTag {
    pub fn uuid(self) -> Uuid {
        self.0
    }

    fn of(input: &NewEmbedding) -> Self {
        let dimensions = input.dimensions.map(|count| count.to_string());
        let dimensions = dimensions.unwrap_or_default();
        let mut digest = Sha256::new();
        for part in [
            input.model.as_str(),
            &dimensions,
            &input.query_prefix,
            &input.document_prefix,
        ] {
            digest.update(part.len().to_be_bytes());
            digest.update(part);
        }
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&digest.finalize()[..16]);
        Self(uuid::Builder::from_custom_bytes(bytes).into_uuid())
    }
}

/// The one embedding model in use.
#[derive(Clone, Debug)]
pub struct EmbeddingModel {
    tag: ModelTag,
    input: NewEmbedding,
    service: String,
    target: EmbeddingTarget,
}

impl EmbeddingModel {
    pub fn define(input: NewEmbedding, connections: &Connections) -> DomainResult<Self> {
        let invalid = |message: &str| Err(DomainError::validation(message));
        let Some((provider, model)) = connections.named(&input.model) else {
            return invalid(
                "model must be <connection>/<model id>, with a connection of this file.",
            );
        };
        if provider.kind() == ProviderKind::Anthropic {
            return invalid("model cannot be on an anthropic connection, which has no embeddings.");
        }
        let mut dimensions = input.dimensions.iter();
        if !dimensions.all(|count| (1..=DIMENSIONS_MAX).contains(count)) {
            return invalid("dimensions must be from 1 to 4096.");
        }
        for (prefix, message) in [
            (&input.query_prefix, "query_prefix is too long."),
            (&input.document_prefix, "document_prefix is too long."),
        ] {
            if prefix.chars().count() > PREFIX_MAX_CHARS {
                return invalid(message);
            }
        }
        if !input.price.is_finite() || input.price < 0.0 {
            return invalid("price must be US dollars per million tokens, zero or more.");
        }
        Ok(Self {
            tag: ModelTag::of(&input),
            service: provider.name().to_owned(),
            target: EmbeddingTarget {
                provider: provider.target(),
                model: model.to_owned(),
                dimensions: input.dimensions,
            },
            input,
        })
    }

    pub fn tag(&self) -> ModelTag {
        self.tag
    }

    /// `<connection key>/<model id>`, as in the providers file.
    pub fn name(&self) -> &str {
        &self.input.model
    }

    pub fn target(&self) -> &EmbeddingTarget {
        &self.target
    }

    /// The name of the connection that receives the texts.
    pub fn service(&self) -> &str {
        &self.service
    }

    /// What is sent for a search.
    pub fn query(&self, text: &str) -> String {
        format!("{}{text}", self.input.query_prefix)
    }

    /// What is sent for a piece of the document `title`.
    pub fn document(&self, title: &str, text: &str) -> String {
        let prefix = self.input.document_prefix.replace(TITLE, title);
        format!("{prefix}{text}")
    }

    /// US dollars for `tokens`.
    pub fn cost(&self, tokens: u64) -> f64 {
        let tokens = u32::try_from(tokens).unwrap_or(u32::MAX);
        f64::from(tokens) * self.input.price / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::provider::{NewProvider, Preset, Provider};
    use crate::shared::net::NetworkScope;

    fn connections() -> Connections {
        let define = |input| Provider::define(input, NetworkScope::Private).expect("valid");
        let local = NewProvider::new("local", Preset::Ollama);
        let claude = NewProvider::new("claude", Preset::Anthropic);
        Connections::new(vec![define(local), define(claude)], None).expect("valid")
    }

    fn input() -> NewEmbedding {
        NewEmbedding {
            model: "local/library/gemma:300m".to_owned(),
            dimensions: Some(768),
            query_prefix: "query: ".to_owned(),
            document_prefix: "title: {title} | text: ".to_owned(),
            price: 0.5,
        }
    }

    #[test]
    fn a_model_knows_what_to_send_and_what_it_costs() {
        let model = EmbeddingModel::define(input(), &connections()).expect("valid");
        assert_eq!(model.target().model, "library/gemma:300m");
        assert_eq!(model.service(), "local");
        assert_eq!(model.query("valve"), "query: valve");
        let document = model.document("a.pdf", "Turn it.");
        assert_eq!(document, "title: a.pdf | text: Turn it.");
        assert_eq!(model.cost(2_000_000), 1.0);
    }

    #[test]
    fn the_tag_changes_with_what_changes_the_vectors() {
        let tag = |change: fn(&mut NewEmbedding)| {
            let mut input = input();
            change(&mut input);
            EmbeddingModel::define(input, &connections())
                .expect("valid")
                .tag()
        };
        let same = tag(|input| input.price = 9.0);
        assert_eq!(same, tag(|_| {}));
        assert_ne!(same, tag(|input| input.model = "local/other".to_owned()));
        assert_ne!(same, tag(|input| input.dimensions = Some(256)));
        assert_ne!(same, tag(|input| input.query_prefix.clear()));
        assert_ne!(same, tag(|input| input.document_prefix.clear()));
    }

    #[test]
    fn a_mistake_names_the_setting() {
        type Change = fn(&mut NewEmbedding);
        let cases: [(&str, Change); 9] = [
            ("model must", |input| input.model = "gemma".to_owned()),
            ("model must", |input| input.model = "local/".to_owned()),
            ("model must", |input| input.model = "other/gemma".to_owned()),
            ("model cannot", |input| input.model = "claude/x".to_owned()),
            ("dimensions", |input| input.dimensions = Some(0)),
            ("dimensions", |input| input.dimensions = Some(4_097)),
            ("query_prefix", |input| input.query_prefix = "a".repeat(501)),
            ("price", |input| input.price = -1.0),
            ("price", |input| input.price = f64::NAN),
        ];
        for (named, change) in cases {
            let mut input = input();
            change(&mut input);
            let error = EmbeddingModel::define(input, &connections()).expect_err("invalid");
            assert!(error.to_string().starts_with(named), "{error}");
        }
    }
}
