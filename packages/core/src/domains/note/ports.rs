//! Note persistence port. Every method reads and writes the given user's rows only. New notes are
//! stored together with a summary (`HistorySummaryRepository::save`).

use async_trait::async_trait;

use crate::domains::note::entities::{Note, NoteChanges, NoteEntry};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, NoteId, PersonaId, UserId};

/// Which notes to list; the filters combine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NoteQuery {
    pub persona: Option<PersonaId>,
    pub chat: Option<ChatId>,
    /// Text the note contains, in any case.
    pub text: Option<String>,
    /// Only notes written before this one: the last of the previous page.
    pub before: Option<NoteId>,
}

#[async_trait]
pub trait NoteRepository: Send + Sync {
    /// Newest first (`id DESC`), at most `limit`.
    async fn list(
        &self,
        user: UserId,
        query: &NoteQuery,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>>;
    async fn get(&self, user: UserId, id: NoteId) -> DomainResult<Option<NoteEntry>>;
    /// Writes the content and `corrected_at`. `false` when the note is gone.
    async fn update(&self, note: &Note) -> DomainResult<bool>;
    /// `false` when the user has no such note. While its chat has a summary, the note is only
    /// hidden, and counts as [`NoteChanges::deleted`] until the next summary.
    async fn delete(&self, user: UserId, id: NoteId) -> DomainResult<bool>;
    /// What changed in the notes of `chat` since its summary was written; nothing without one.
    async fn changes(&self, user: UserId, chat: ChatId) -> DomainResult<NoteChanges>;
}
