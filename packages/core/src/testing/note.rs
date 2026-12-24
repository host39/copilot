//! In-memory `NoteRepository`.

use async_trait::async_trait;

use crate::domains::note::{Note, NoteChanges, NoteEntry, NoteQuery, NoteRepository};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, NoteId, UserId};
use crate::testing::store::{MemoryStore, Tables};

impl Tables {
    /// The notes of `user` that are not deleted, newest first.
    pub(crate) fn notes_of(&self, user: UserId) -> impl Iterator<Item = NoteEntry> {
        let notes = self.notes.values().rev();
        notes.filter_map(move |(note, deleted)| {
            let chat = self.chats.get(&note.chat_id)?;
            (note.user_id == user && !deleted).then(|| NoteEntry {
                note: note.clone(),
                chat_title: chat.title().to_owned(),
                persona_id: chat.persona_id(),
                chat_ended: false,
            })
        })
    }
}

impl MemoryStore {
    /// Stores a note as a compaction does.
    pub fn add_note(&self, note: Note) {
        self.tables().notes.insert(note.id, (note, false));
    }
}

#[async_trait]
impl NoteRepository for MemoryStore {
    async fn list(
        &self,
        user: UserId,
        query: &NoteQuery,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let text = query.text.as_ref().map(|text| text.to_lowercase());
        let is_listed = |entry: &NoteEntry| {
            let content = entry.note.content.to_lowercase();
            query.persona.is_none_or(|id| entry.persona_id == id)
                && query.chat.is_none_or(|id| entry.note.chat_id == id)
                && query.before.is_none_or(|id| entry.note.id < id)
                && text.as_ref().is_none_or(|text| content.contains(text))
        };
        let tables = self.tables();
        let notes = tables.notes_of(user).filter(is_listed);
        Ok(notes.take(limit as usize).collect())
    }

    async fn get(&self, user: UserId, id: NoteId) -> DomainResult<Option<NoteEntry>> {
        Ok(self
            .tables()
            .notes_of(user)
            .find(|entry| entry.note.id == id))
    }

    async fn update(&self, note: &Note) -> DomainResult<bool> {
        let mut tables = self.tables();
        let stored = tables.notes.get_mut(&note.id);
        let stored = stored.filter(|(old, deleted)| old.user_id == note.user_id && !*deleted);
        let is_there = stored.is_some();
        if let Some((stored, _)) = stored {
            stored.content.clone_from(&note.content);
            stored.corrected_at = note.corrected_at;
        }
        Ok(is_there)
    }

    async fn delete(&self, user: UserId, id: NoteId) -> DomainResult<bool> {
        let Some(entry) = NoteRepository::get(self, user, id).await? else {
            return Ok(false);
        };
        let mut tables = self.tables();
        if tables.chat_summaries.contains_key(&entry.note.chat_id) {
            tables.notes.insert(id, (entry.note, true));
        } else {
            tables.notes.remove(&id);
        }
        Ok(true)
    }

    async fn changes(&self, user: UserId, chat: ChatId) -> DomainResult<NoteChanges> {
        let tables = self.tables();
        let mut changes = NoteChanges::default();
        let Some(summary) = tables.chat_summaries.get(&chat) else {
            return Ok(changes);
        };
        for (note, deleted) in tables.notes.values() {
            if note.chat_id != chat || note.user_id != user {
                continue;
            }
            if *deleted {
                changes.deleted.push((note.id, note.content.clone()));
            } else if note.corrected_at.is_some_and(|at| at > summary.created_at) {
                changes.corrected.push(note.content.clone());
            }
        }
        Ok(changes)
    }
}
