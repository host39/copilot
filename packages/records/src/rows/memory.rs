//! Memories.

use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainError, DomainResult, Memory, MemoryId, MemoryParts, PersonaId, UserId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::text;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct MemoryRow<Content = String> {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub persona_id: Option<Uuid>,
    pub chat_id: Option<Uuid>,
    pub accepted: bool,
    pub enabled: bool,
    pub source: String,
    pub content: Content,
}

impl<Content> MemoryRow<Content> {
    pub fn try_map_content<T>(
        self,
        f: impl FnOnce(Content) -> DomainResult<T>,
    ) -> DomainResult<MemoryRow<T>> {
        Ok(MemoryRow {
            created_at: self.created_at,
            updated_at: self.updated_at,
            id: self.id,
            user_id: self.user_id,
            persona_id: self.persona_id,
            chat_id: self.chat_id,
            accepted: self.accepted,
            enabled: self.enabled,
            source: self.source,
            content: f(self.content)?,
        })
    }
}

impl TryFrom<MemoryRow> for Memory {
    type Error = DomainError;

    fn try_from(row: MemoryRow) -> DomainResult<Self> {
        Ok(Self::restore(MemoryParts {
            id: MemoryId::new(row.id),
            user_id: UserId::new(row.user_id),
            persona_id: row.persona_id.map(PersonaId::new),
            chat_id: row.chat_id.map(ChatId::new),
            content: row.content,
            source: text(&row.source, "database.memories.source.invalid")?,
            accepted: row.accepted,
            enabled: row.enabled,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

impl From<&Memory> for MemoryRow {
    fn from(memory: &Memory) -> Self {
        let parts = memory.parts();
        Self {
            created_at: parts.created_at,
            updated_at: parts.updated_at,
            id: parts.id.uuid(),
            user_id: parts.user_id.uuid(),
            persona_id: parts.persona_id.map(PersonaId::uuid),
            chat_id: parts.chat_id.map(ChatId::uuid),
            accepted: parts.accepted,
            enabled: parts.enabled,
            source: parts.source.as_str().to_owned(),
            content: parts.content.clone(),
        }
    }
}
