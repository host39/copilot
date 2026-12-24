//! What an optional feature adds to a turn: a note in the system text and tools of its own.
//!
//! The composition root registers the features that are on ([`Extensions`]), so the chat service
//! and the engine name none of them, and a build or an instance without a feature runs nothing
//! for it. A feature's tools run without approval, except those it names in [`Extension::asks`].

use std::fmt::Debug;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::domains::chat::{Chat, Message, RunMode, Source};
use crate::domains::conversation::engine::TurnOutcome;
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
    /// Runs other chats for a tool; `None` outside a tool call.
    pub runs: Option<&'a dyn ChatRuns>,
}

/// A task for another chat of the same user.
#[derive(Clone, Debug)]
pub struct Delegation {
    pub chat: Chat,
    /// Whether `chat` is stored with the task; otherwise the task continues it.
    pub new: bool,
    pub task: String,
    pub mode: RunMode,
}

/// Answers a chat on behalf of a tool call of another one.
#[async_trait]
pub trait ChatRuns: Debug + Send + Sync {
    /// Saves the task as a message of its chat and waits until the answer ends or pauses.
    /// Dropping the call stops the answer.
    async fn run(&self, actor: &Actor, delegation: Delegation) -> DomainResult<TurnOutcome>;
}

/// What the features add to a new snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// Paragraphs of the system text, after the instructions.
    pub notes: Vec<String>,
    pub tools: Vec<ToolSpec>,
    /// Tools a turn can do without: left out when they alone would cost the model its reasoning.
    pub spare: Vec<ToolSpec>,
    /// The memories the notes hold.
    pub memories: Vec<MemoryId>,
}

/// An optional feature.
#[async_trait]
pub trait Extension: Send + Sync {
    /// What it adds to a new turn: nothing when the user turned it off.
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer>;

    /// Whether the user approves each call of its tool `name`.
    fn asks(&self, _name: &str) -> bool {
        false
    }

    /// Runs one of its tools and gives the model JSON; `None` when `name` is not its own. The
    /// switches count again, because the call may come after a pause.
    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>>;

    /// The passages an answer names, of those its tools gave in `history`.
    async fn sources(
        &self,
        _turn: &ExtensionTurn<'_>,
        _history: &[Message],
        _text: &str,
    ) -> DomainResult<Vec<Source>> {
        Ok(Vec::new())
    }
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
            all.spare.extend(offer.spare);
            all.memories.extend(offer.memories);
        }
        Ok(all)
    }

    pub async fn sources(
        &self,
        turn: &ExtensionTurn<'_>,
        history: &[Message],
        text: &str,
    ) -> DomainResult<Vec<Source>> {
        let mut all = Vec::new();
        for extension in &self.0 {
            all.extend(extension.sources(turn, history, text).await?);
        }
        Ok(all)
    }

    pub fn asks(&self, name: &str) -> bool {
        self.0.iter().any(|extension| extension.asks(name))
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
