//! Memory use cases.

use std::sync::Arc;

use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::memory::entities::Memory;
use crate::domains::memory::ports::{ChatMemory, MemoryQuery, MemoryRepository};
use crate::domains::project::ProjectRepository;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::constants::{MEMORIES_PER_LEVEL, PROPOSALS_PER_LEVEL};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, MemoryId, ProjectId};

/// Code of a memory over the count limit of its level.
const MEMORY_LIMIT: &str = "MEMORY_LIMIT";

/// Input of [`MemoryService::create`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NewMemory {
    pub content: String,
    pub project_id: Option<ProjectId>,
}

/// Input of [`MemoryService::update`]; `None` keeps a field.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MemoryUpdate {
    pub content: Option<String>,
    pub enabled: Option<bool>,
    /// Takes a proposal over. Deleting one refuses it.
    pub accept: bool,
}

/// The caller's memories.
#[derive(Clone)]
pub struct MemoryService {
    memories: Arc<dyn MemoryRepository>,
    projects: Arc<dyn ProjectRepository>,
    chats: Arc<dyn ChatRepository>,
    clock: Arc<dyn Clock>,
}

impl MemoryService {
    pub fn new(
        memories: Arc<dyn MemoryRepository>,
        projects: Arc<dyn ProjectRepository>,
        chats: Arc<dyn ChatRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            memories,
            projects,
            chats,
            clock,
        }
    }

    pub async fn list(&self, actor: &Actor, query: &MemoryQuery) -> DomainResult<Vec<Memory>> {
        self.memories.list(actor.user_id, query).await
    }

    pub async fn create(&self, actor: &Actor, input: NewMemory) -> DomainResult<Memory> {
        if let Some(id) = input.project_id {
            self.projects
                .get(actor.user_id, id)
                .await?
                .ok_or_else(|| DomainError::not_found("Project", id.to_string()))?;
        }
        let memory = Memory::written(
            actor.user_id,
            input.project_id,
            &input.content,
            self.clock.now(),
        )?;
        self.insert(memory).await
    }

    /// What a model asks to remember in `chat`, for its project when `project` says so.
    pub async fn propose(
        &self,
        actor: &Actor,
        chat: &Chat,
        content: &str,
        project: bool,
    ) -> DomainResult<Memory> {
        let level = match (project, chat.project_id()) {
            (true, None) => {
                return Err(DomainError::validation("This chat is not in a project."));
            }
            (true, id) => id,
            (false, _) => None,
        };
        let memory = Memory::proposed(actor.user_id, level, chat.id(), content, self.clock.now())?;
        self.insert(memory).await
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: MemoryId,
        changes: MemoryUpdate,
    ) -> DomainResult<Memory> {
        let mut memory = self.get(actor, id).await?;
        let now = self.clock.now();
        if let Some(content) = &changes.content {
            memory = memory.with_content(content, now)?;
        }
        if let Some(enabled) = changes.enabled {
            memory = memory.with_enabled(enabled, now);
        }
        if changes.accept && !memory.accepted() {
            memory = memory.accept(now);
        }
        if self.memories.update(&memory, limit(&memory)).await? {
            Ok(memory)
        } else {
            Err(full(&memory))
        }
    }

    pub async fn delete(&self, actor: &Actor, id: MemoryId) -> DomainResult<()> {
        if self.memories.delete(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(DomainError::not_found("Memory", id.to_string()))
        }
    }

    /// The memories that apply to a chat, with the ones turned off there.
    pub async fn of_chat(&self, actor: &Actor, id: ChatId) -> DomainResult<Vec<ChatMemory>> {
        let chat = self
            .chats
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("Chat", id.to_string()))?;
        self.active(actor, &chat).await
    }

    /// Turns a memory on or off for one chat, from its next message on.
    pub async fn set_for_chat(
        &self,
        actor: &Actor,
        chat: ChatId,
        id: MemoryId,
        enabled: bool,
    ) -> DomainResult<Vec<ChatMemory>> {
        let applies = self.of_chat(actor, chat).await?;
        if !applies.iter().any(|entry| entry.memory.id() == id) {
            return Err(DomainError::not_found("Memory", id.to_string()));
        }
        self.memories
            .set_for_chat(actor.user_id, chat, id, enabled)
            .await?;
        self.of_chat(actor, chat).await
    }

    pub(crate) async fn active(&self, actor: &Actor, chat: &Chat) -> DomainResult<Vec<ChatMemory>> {
        self.memories
            .of_chat(actor.user_id, chat.id(), chat.project_id())
            .await
    }

    async fn get(&self, actor: &Actor, id: MemoryId) -> DomainResult<Memory> {
        self.memories
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("Memory", id.to_string()))
    }

    async fn insert(&self, memory: Memory) -> DomainResult<Memory> {
        if self.memories.insert(&memory, limit(&memory)).await? {
            Ok(memory)
        } else {
            Err(full(&memory))
        }
    }
}

fn limit(memory: &Memory) -> usize {
    if memory.accepted() {
        MEMORIES_PER_LEVEL
    } else {
        PROPOSALS_PER_LEVEL
    }
}

fn full(memory: &Memory) -> DomainError {
    let text = if memory.accepted() {
        format!("There are already {MEMORIES_PER_LEVEL} memories here. Delete one first.")
    } else {
        format!("{PROPOSALS_PER_LEVEL} proposed memories already wait for the user.")
    };
    DomainError::business_rule(text, MEMORY_LIMIT)
}

#[cfg(test)]
mod tests;
