//! Memory persistence port. Every method reads and writes the given user's rows only.

use async_trait::async_trait;

use crate::domains::memory::entities::Memory;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, MemoryId, ProjectId, UserId};

/// Which memories to list; the filters combine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MemoryQuery {
    /// `Some(None)` lists the user's own level, `Some(Some(id))` one project's.
    pub project: Option<Option<ProjectId>>,
    pub accepted: Option<bool>,
    /// Text the memory contains, in any case.
    pub text: Option<String>,
}

/// A memory that applies to a chat.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatMemory {
    pub memory: Memory,
    /// `false` when the user turned it off for this chat.
    pub enabled: bool,
}

#[async_trait]
pub trait MemoryRepository: Send + Sync {
    /// Newest first.
    async fn list(&self, user: UserId, query: &MemoryQuery) -> DomainResult<Vec<Memory>>;
    async fn get(&self, user: UserId, id: MemoryId) -> DomainResult<Option<Memory>>;
    /// Writes nothing and gives `false` when the memory's level already holds `limit` memories
    /// of the same state (accepted, or waiting).
    async fn insert(&self, memory: &Memory, limit: usize) -> DomainResult<bool>;
    /// Like [`insert`](Self::insert), `limit` counts the other memories of its level and state.
    async fn update(&self, memory: &Memory, limit: usize) -> DomainResult<bool>;
    async fn delete(&self, user: UserId, id: MemoryId) -> DomainResult<bool>;
    /// The active memories of the user and of the chat's project, oldest first.
    async fn of_chat(
        &self,
        user: UserId,
        chat: ChatId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ChatMemory>>;
    /// Turns a memory on or off for one chat.
    async fn set_for_chat(
        &self,
        user: UserId,
        chat: ChatId,
        memory: MemoryId,
        enabled: bool,
    ) -> DomainResult<()>;
}
