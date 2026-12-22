//! What an optional feature adds to a turn: a note in the system text and tools of its own.
//!
//! The composition root registers the features that are on ([`Extensions`]), so the chat service
//! and the engine name none of them, and a build or an instance without a feature runs nothing
//! for it. A feature's tools never ask for approval: they only read the user's own data, or
//! write something the user reviews before it takes effect.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::domains::chat::{Chat, RunMode};
use crate::domains::settings::UserSettings;
use crate::domains::tool::ToolSpec;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainResult;
use crate::shared::ids::MemoryId;

/// The turn a feature is asked about.
#[derive(Clone, Copy, Debug)]
pub struct ExtensionTurn<'a> {
    pub actor: &'a Actor,
    pub chat: &'a Chat,
    pub settings: &'a UserSettings,
    /// Whether the model can call tools.
    pub tools: bool,
    pub mode: RunMode,
}

/// What the features add to a new snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// Paragraphs of the system text, after the instructions.
    pub notes: Vec<String>,
    pub tools: Vec<ToolSpec>,
    /// The memories the notes hold.
    pub memories: Vec<MemoryId>,
}

/// An optional feature.
#[async_trait]
pub trait Extension: Send + Sync {
    /// What it adds to a new turn: nothing when the user turned it off.
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer>;

    /// Runs one of its tools and gives the model JSON; `None` when `name` is not its own. The
    /// switches count again, because the call may come after a pause.
    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>>;
}

/// The features that are on.
#[derive(Clone, Default)]
pub struct Extensions(Vec<Arc<dyn Extension>>);

impl Extensions {
    #[must_use]
    pub fn with(mut self, extension: Arc<dyn Extension>) -> Self {
        self.0.push(extension);
        self
    }

    pub async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut all = Offer::default();
        for extension in &self.0 {
            let offer = extension.offer(turn).await?;
            all.notes.extend(offer.notes);
            all.tools.extend(offer.tools);
            all.memories.extend(offer.memories);
        }
        Ok(all)
    }

    pub async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        for extension in &self.0 {
            if let Some(result) = extension.call(turn, name, arguments).await {
                return Some(result);
            }
        }
        None
    }
}
