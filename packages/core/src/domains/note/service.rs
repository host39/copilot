//! Note use cases.

use std::sync::Arc;

use crate::domains::note::entities::NoteEntry;
use crate::domains::note::ports::{NoteQuery, NoteRepository};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::constants::NOTES_PER_PAGE;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::NoteId;

/// The caller's notes.
#[derive(Clone)]
pub struct NoteService {
    notes: Arc<dyn NoteRepository>,
    clock: Arc<dyn Clock>,
}

impl NoteService {
    pub fn new(notes: Arc<dyn NoteRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { notes, clock }
    }

    /// One page, newest first, and the note the next page starts after.
    pub async fn list(
        &self,
        actor: &Actor,
        query: &NoteQuery,
    ) -> DomainResult<(Vec<NoteEntry>, Option<NoteId>)> {
        let limit = NOTES_PER_PAGE;
        let mut notes = self.notes.list(actor.user_id, query, limit + 1).await?;
        let more = notes.len() > limit as usize;
        notes.truncate(limit as usize);
        let next = notes.last().filter(|_| more).map(|entry| entry.note.id);
        Ok((notes, next))
    }

    /// Replaces the text of a note with the user's.
    pub async fn correct(
        &self,
        actor: &Actor,
        id: NoteId,
        content: &str,
    ) -> DomainResult<NoteEntry> {
        let entry = self.notes.get(actor.user_id, id).await?;
        let entry = entry.ok_or_else(|| not_found(id))?;
        let note = entry.note.corrected(content, self.clock.now())?;
        if !self.notes.update(&note).await? {
            return Err(not_found(id));
        }
        Ok(NoteEntry { note, ..entry })
    }

    pub async fn delete(&self, actor: &Actor, id: NoteId) -> DomainResult<()> {
        if self.notes.delete(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(not_found(id))
        }
    }
}

fn not_found(id: NoteId) -> DomainError {
    DomainError::not_found("Note", id.to_string())
}
