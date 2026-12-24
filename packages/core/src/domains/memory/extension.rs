//! Memories in a turn: the active ones in the system text, and `propose_memory`.

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::domains::chat::RunMode;
use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::memory::service::MemoryService;
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::errors::{DomainError, DomainResult};

/// The tool a model proposes a memory with.
pub const PROPOSE_MEMORY: &str = "propose_memory";
/// The line above the memories in the system text.
pub const MEMORY_NOTE: &str =
    "What the user asked you to remember. Use it where it matters, without mentioning it:";

#[async_trait]
impl Extension for MemoryService {
    /// Every active memory that is on for the chat. The count and length limits bound the text.
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut offer = Offer::default();
        if !turn.settings.switches().memories {
            return Ok(offer);
        }
        let mut lines = vec![MEMORY_NOTE.to_owned()];
        for entry in self.active(turn.actor, turn.chat).await? {
            if entry.enabled {
                offer.memories.push(entry.memory.id());
                lines.push(format!("- {}", entry.memory.content()));
            }
        }
        if !offer.memories.is_empty() {
            offer.notes.push(lines.join("\n"));
        }
        if turn.tools && proposes(turn) {
            offer.tools.push(spec());
        }
        Ok(offer)
    }

    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        if name != PROPOSE_MEMORY {
            return None;
        }
        Some(self.proposal(turn, arguments).await)
    }
}

impl MemoryService {
    async fn proposal(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        if !proposes(turn) {
            return Err(DomainError::validation(
                "The user does not take proposed memories.",
            ));
        }
        let content = arguments["content"]
            .as_str()
            .ok_or_else(|| DomainError::validation("propose_memory needs content as text."))?;
        let persona = match arguments["scope"].as_str() {
            Some("assistant") => true,
            Some("user") | None => false,
            Some(_) => {
                return Err(DomainError::validation("scope is user or assistant."));
            }
        };
        let memory = self
            .propose(turn.actor, turn.chat, content, persona)
            .await?;
        Ok(json!({
            "proposed": memory.content(),
            "note": "It takes effect once the user accepts it.",
        }))
    }
}

/// Only while someone is there to ask for it.
fn proposes(turn: &ExtensionTurn<'_>) -> bool {
    let switches = turn.settings.switches();
    switches.memories && switches.propose_memories && turn.mode == RunMode::Interactive
}

fn spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(PROPOSE_MEMORY),
        description: "Propose a lasting fact about the user or your work to remember in later \
                      chats. Use it when the user asks you to remember something, or states a \
                      preference that will matter again. The user accepts or refuses it."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "content": {"type": "string", "description": "One short sentence."},
                "scope": {
                    "type": "string",
                    "enum": ["user", "assistant"],
                    "description": "user for everyone who works for the user, assistant for your own chats only."
                }
            },
            "required": ["content"],
            "additionalProperties": false
        }),
    }
}
