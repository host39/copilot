//! Persona persistence port.

use async_trait::async_trait;

use crate::domains::persona::entities::Persona;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{PersonaId, UserId};

#[async_trait]
pub trait PersonaRepository: Send + Sync {
    /// Every persona of the user, most recently updated first.
    async fn list(&self, user: UserId) -> DomainResult<Vec<Persona>>;
    async fn get(&self, user: UserId, id: PersonaId) -> DomainResult<Option<Persona>>;
    /// With its `persona_tool_servers` rows, in one transaction.
    async fn insert(&self, persona: &Persona) -> DomainResult<()>;
    /// Adds the assistant an account starts with ([`Persona::first`]), unless its id is taken. On
    /// a device it gives way to the one another device already changed.
    async fn insert_first(&self, persona: &Persona) -> DomainResult<()>;
    /// Replaces the `persona_tool_servers` rows and names the main thread after the persona, in one
    /// transaction.
    async fn update(&self, persona: &Persona) -> DomainResult<()>;
    /// Cascades to the persona's chats, files, and schedules, and to agents that belong to it.
    /// `false` when the user has no such persona.
    async fn delete(&self, user: UserId, id: PersonaId) -> DomainResult<bool>;
}
