//! The notes of chats.

use chrono::{DateTime, Utc};
use copilot_core::{ChatId, Note, NoteEntry, NoteId, PersonaId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct NoteRow {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub corrected_at: Option<DateTime<Utc>>,
    pub id: Uuid,
    pub chat_id: Uuid,
    pub deleted: bool,
    pub content: String,
}

impl NoteRow {
    pub fn note(self, user: UserId) -> Note {
        Note {
            id: NoteId::new(self.id),
            user_id: user,
            chat_id: ChatId::new(self.chat_id),
            starts_at: self.starts_at,
            ends_at: self.ends_at,
            content: self.content,
            created_at: self.created_at,
            corrected_at: self.corrected_at,
        }
    }
}

impl From<&Note> for NoteRow {
    fn from(note: &Note) -> Self {
        Self {
            starts_at: note.starts_at,
            ends_at: note.ends_at,
            created_at: note.created_at,
            corrected_at: note.corrected_at,
            id: note.id.uuid(),
            chat_id: note.chat_id.uuid(),
            deleted: false,
            content: note.content.clone(),
        }
    }
}

/// A note with its chat.
#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct NoteEntryRow<Title = String> {
    #[serde(flatten)]
    #[cfg_attr(feature = "sqlx", sqlx(flatten))]
    pub note: NoteRow,
    pub chat_title: Title,
    pub persona_id: Uuid,
    pub chat_ended: bool,
}

impl NoteEntryRow {
    pub fn entry(self, user: UserId) -> NoteEntry {
        NoteEntry {
            note: self.note.note(user),
            chat_title: self.chat_title,
            persona_id: PersonaId::new(self.persona_id),
            chat_ended: self.chat_ended,
        }
    }
}
