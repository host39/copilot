//! What a chat may ask of other assistants and agents.

use std::sync::Arc;

use crate::domains::chat::{Chat, ChatRepository, MessageRepository};
use crate::domains::persona::{Persona, PersonaService};
use crate::domains::tool::ToolService;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::errors::{DomainError, DomainResult};

/// The caller's specialists, and the tools that hand work to them.
#[derive(Clone)]
pub struct SpecialistService {
    pub(crate) personas: PersonaService,
    pub(crate) tools: ToolService,
    pub(crate) chats: Arc<dyn ChatRepository>,
    pub(crate) messages: Arc<dyn MessageRepository>,
    pub(crate) clock: Arc<dyn Clock>,
}

impl SpecialistService {
    pub fn new(
        personas: PersonaService,
        tools: ToolService,
        chats: Arc<dyn ChatRepository>,
        messages: Arc<dyn MessageRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            personas,
            tools,
            chats,
            messages,
            clock,
        }
    }

    /// Whose chat this is, and the personas it may ask, by name.
    pub(crate) async fn around(
        &self,
        actor: &Actor,
        chat: &Chat,
    ) -> DomainResult<(Persona, Vec<Persona>)> {
        let mut all = self.personas.list(actor).await?;
        all.sort_by(|one, other| (one.name(), one.id()).cmp(&(other.name(), other.id())));
        let caller = all
            .iter()
            .find(|persona| persona.id() == chat.persona_id())
            .cloned()
            .ok_or_else(|| {
                DomainError::not_found("Assistant or agent", chat.persona_id().to_string())
            })?;
        let reached = all
            .into_iter()
            .filter(|persona| persona.answers(&caller))
            .collect();
        Ok((caller, reached))
    }
}

#[cfg(test)]
mod tests;
