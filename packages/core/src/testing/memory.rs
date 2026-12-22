//! In-memory `MemoryRepository`.

use async_trait::async_trait;

use crate::domains::memory::{ChatMemory, Memory, MemoryQuery, MemoryRepository};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, MemoryId, ProjectId, UserId};
use crate::testing::store::{MemoryStore, Tables};

#[async_trait]
impl MemoryRepository for MemoryStore {
    async fn list(&self, user: UserId, query: &MemoryQuery) -> DomainResult<Vec<Memory>> {
        let text = query.text.as_ref().map(|text| text.to_lowercase());
        Ok(self
            .tables()
            .memories
            .values()
            .rev()
            .filter(|memory| {
                let parts = memory.parts();
                parts.user_id == user
                    && query.project.is_none_or(|level| level == parts.project_id)
                    && query.accepted.is_none_or(|state| state == parts.accepted)
                    && text
                        .as_ref()
                        .is_none_or(|text| parts.content.to_lowercase().contains(text))
            })
            .cloned()
            .collect())
    }

    async fn get(&self, user: UserId, id: MemoryId) -> DomainResult<Option<Memory>> {
        let tables = self.tables();
        let found = tables.memories.get(&id);
        Ok(found.filter(|row| row.parts().user_id == user).cloned())
    }

    async fn insert(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        Ok(self.tables().keep(memory, limit))
    }

    async fn update(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        Ok(self.tables().keep(memory, limit))
    }

    async fn delete(&self, user: UserId, id: MemoryId) -> DomainResult<bool> {
        let owned = MemoryRepository::get(self, user, id).await?.is_some();
        if owned {
            self.tables().memories.remove(&id);
        }
        Ok(owned)
    }

    async fn of_chat(
        &self,
        user: UserId,
        chat: ChatId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ChatMemory>> {
        let tables = self.tables();
        Ok(tables
            .memories
            .values()
            .filter(|memory| {
                let level = memory.parts().project_id;
                memory.parts().user_id == user
                    && memory.active()
                    && (level.is_none() || level == project)
            })
            .map(|memory| ChatMemory {
                memory: memory.clone(),
                enabled: !tables.memories_off.contains(&(chat, memory.id())),
            })
            .collect())
    }

    async fn set_for_chat(
        &self,
        _user: UserId,
        chat: ChatId,
        memory: MemoryId,
        enabled: bool,
    ) -> DomainResult<()> {
        let off = &mut self.tables().memories_off;
        if enabled {
            off.remove(&(chat, memory));
        } else {
            off.insert((chat, memory));
        }
        Ok(())
    }
}

impl Tables {
    fn keep(&mut self, memory: &Memory, limit: usize) -> bool {
        let parts = memory.parts();
        let others = self
            .memories
            .values()
            .filter(|other| {
                let other = other.parts();
                other.id != parts.id
                    && (other.user_id, other.project_id, other.accepted)
                        == (parts.user_id, parts.project_id, parts.accepted)
            })
            .count();
        if others < limit {
            self.memories.insert(parts.id, memory.clone());
        }
        others < limit
    }
}
