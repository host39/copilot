//! A memory.

use chrono::{DateTime, Utc};

use crate::shared::constants::MEMORY_MAX_CHARS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, MemoryId, PersonaId, UserId};
use crate::shared::text::text_enum;

/// Who wrote a memory.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MemorySource {
    User,
    /// A model proposed it.
    Model,
}

text_enum!(MemorySource {
    User => "user",
    Model => "model",
});

/// One fact, on one line. It reaches a model while it is accepted and on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Memory(MemoryParts);

/// The stored fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryParts {
    pub id: MemoryId,
    pub user_id: UserId,
    /// `None` for every chat of the user.
    pub persona_id: Option<PersonaId>,
    /// The chat a model proposed it in, while that chat exists.
    pub chat_id: Option<ChatId>,
    pub content: String,
    pub source: MemorySource,
    /// `false` while a proposal waits for the user.
    pub accepted: bool,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Memory {
    /// A memory the user wrote: accepted, and on.
    pub fn written(
        user_id: UserId,
        persona_id: Option<PersonaId>,
        content: &str,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        Ok(Self(MemoryParts {
            id: MemoryId::generate(),
            user_id,
            persona_id,
            chat_id: None,
            content: fact(content)?,
            source: MemorySource::User,
            accepted: true,
            enabled: true,
            created_at: now,
            updated_at: now,
        }))
    }

    /// A proposal of a model in `chat`, which waits for the user.
    pub fn proposed(
        user_id: UserId,
        persona_id: Option<PersonaId>,
        chat: ChatId,
        content: &str,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        let written = Self::written(user_id, persona_id, content, now)?;
        Ok(Self(MemoryParts {
            chat_id: Some(chat),
            source: MemorySource::Model,
            accepted: false,
            ..written.0
        }))
    }

    pub fn restore(parts: MemoryParts) -> Self {
        Self(parts)
    }

    pub fn parts(&self) -> &MemoryParts {
        &self.0
    }

    pub fn id(&self) -> MemoryId {
        self.0.id
    }

    pub fn content(&self) -> &str {
        &self.0.content
    }

    pub fn accepted(&self) -> bool {
        self.0.accepted
    }

    /// Whether models may read it.
    pub fn active(&self) -> bool {
        self.0.accepted && self.0.enabled
    }

    pub fn with_content(mut self, content: &str, now: DateTime<Utc>) -> DomainResult<Self> {
        self.0.content = fact(content)?;
        self.0.updated_at = now;
        Ok(self)
    }

    #[must_use]
    pub fn with_enabled(mut self, enabled: bool, now: DateTime<Utc>) -> Self {
        self.0.enabled = enabled;
        self.0.updated_at = now;
        self
    }

    /// The user takes a proposal over.
    #[must_use]
    pub fn accept(mut self, now: DateTime<Utc>) -> Self {
        self.0.accepted = true;
        self.0.updated_at = now;
        self
    }
}

/// One line, so a memory cannot pass for another part of the system text.
fn fact(content: &str) -> DomainResult<String> {
    let line = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = line.chars().count();
    if count == 0 {
        return Err(DomainError::validation("Write what to remember.").with_field("content"));
    }
    if count > MEMORY_MAX_CHARS {
        return Err(DomainError::validation(format!(
            "A memory has at most {MEMORY_MAX_CHARS} characters."
        ))
        .with_field("content"));
    }
    Ok(line)
}
