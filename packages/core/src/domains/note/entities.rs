//! A note.

use chrono::{DateTime, Utc};

use crate::shared::constants::NOTE_MAX_CHARS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, NoteId, PersonaId, UserId};

/// What mattered in the messages of a chat from `starts_at` to `ends_at`. Only the user changes
/// it: something newer gets a new note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Note {
    pub id: NoteId,
    pub user_id: UserId,
    pub chat_id: ChatId,
    /// When the first and the last message it covers were written.
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub content: String,
    pub created_at: DateTime<Utc>,
    /// When the user last corrected it.
    pub corrected_at: Option<DateTime<Utc>>,
}

impl Note {
    /// Takes the user's words instead of the model's.
    pub fn corrected(self, content: &str, now: DateTime<Utc>) -> DomainResult<Self> {
        let content = content.trim();
        if content.is_empty() {
            return Err(DomainError::validation("Write what the note says.").with_field("content"));
        }
        if content.chars().count() > NOTE_MAX_CHARS {
            return Err(DomainError::validation(format!(
                "A note has at most {NOTE_MAX_CHARS} characters."
            ))
            .with_field("content"));
        }
        Ok(Self {
            content: content.to_owned(),
            corrected_at: Some(now),
            ..self
        })
    }
}

/// A note with the chat it comes from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteEntry {
    pub note: Note,
    pub chat_title: String,
    pub persona_id: PersonaId,
    /// The chat is gone, and only its notes are left.
    pub chat_ended: bool,
}

/// What the user changed in the notes of a chat since its summary was written. The summary says
/// the same things, so the next one is told.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NoteChanges {
    /// The corrected notes as they read now, oldest first.
    pub corrected: Vec<String>,
    /// Deleted notes. They are kept, out of sight, until a summary leaves out what they say.
    pub deleted: Vec<(NoteId, String)>,
}
