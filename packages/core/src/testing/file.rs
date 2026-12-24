//! In-memory `FileRepository`.

use async_trait::async_trait;
use bytes::Bytes;

use crate::domains::file::{DocumentPage, FileOwner, FileRepository, StoredFile};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{FileId, PersonaId, UserId};
use crate::testing::store::{MemoryStore, Tables, duplicate};

/// What `file` takes of its user's storage: its bytes, and the text read from it.
pub(crate) fn stored_bytes(file: &StoredFile) -> u64 {
    file.size_bytes() + file.text_bytes().unwrap_or_default()
}

#[async_trait]
impl FileRepository for MemoryStore {
    async fn list(&self, user: UserId, owner: FileOwner) -> DomainResult<Vec<StoredFile>> {
        let tables = self.tables();
        let mut files: Vec<StoredFile> = tables
            .files
            .values()
            .map(|(file, _)| file)
            .filter(|file| file.user_id() == user && file.owner() == owner)
            .cloned()
            .collect();
        files.sort_by_key(|file| (file.created_at(), file.id()));
        Ok(files)
    }

    async fn get(&self, user: UserId, id: FileId) -> DomainResult<Option<StoredFile>> {
        let tables = self.tables();
        Ok(tables
            .files
            .get(&id)
            .map(|(file, _)| file)
            .filter(|file| file.user_id() == user)
            .cloned())
    }

    async fn create(&self, file: &StoredFile, bytes: Bytes, quota: u64) -> DomainResult<bool> {
        let mut tables = self.tables();
        if tables.files.contains_key(&file.id()) {
            return Err(duplicate("files"));
        }
        tables.check_owner(file.user_id(), file.owner())?;
        let used: u64 = tables
            .files
            .values()
            .filter(|(stored, _)| stored.user_id() == file.user_id())
            .map(|(stored, _)| stored_bytes(stored))
            .sum();
        if used.saturating_add(file.size_bytes()) > quota {
            return Ok(false);
        }
        tables.files.insert(file.id(), (file.clone(), bytes));
        Ok(true)
    }

    async fn content(&self, user: UserId, id: FileId) -> DomainResult<Option<Bytes>> {
        let tables = self.tables();
        Ok(tables
            .files
            .get(&id)
            .filter(|(file, _)| file.user_id() == user)
            .map(|(_, bytes)| bytes.clone()))
    }

    async fn update(&self, file: &StoredFile) -> DomainResult<()> {
        let mut tables = self.tables();
        if let Some((stored, _)) = tables.files.get_mut(&file.id())
            && stored.user_id() == file.user_id()
        {
            *stored = file.clone();
        }
        Ok(())
    }

    async fn move_to(&self, user: UserId, ids: &[FileId], persona: PersonaId) -> DomainResult<()> {
        let mut tables = self.tables();
        tables.check_owner(user, FileOwner::Persona(persona))?;
        for id in ids {
            if let Some((stored, _)) = tables.files.get_mut(id)
                && stored.user_id() == user
            {
                *stored = stored.clone().moved(persona);
            }
        }
        Ok(())
    }

    async fn delete(&self, user: UserId, id: FileId) -> DomainResult<bool> {
        let mut tables = self.tables();
        let owned = tables
            .files
            .get(&id)
            .is_some_and(|(file, _)| file.user_id() == user);
        if owned {
            tables.files.remove(&id);
            tables.document_pages.remove(&id);
        }
        Ok(owned)
    }

    async fn pages(&self, user: UserId, id: FileId) -> DomainResult<Vec<DocumentPage>> {
        let tables = self.tables();
        let owned = tables
            .files
            .get(&id)
            .is_some_and(|(file, _)| file.user_id() == user);
        Ok(tables
            .document_pages
            .get(&id)
            .filter(|_| owned)
            .into_iter()
            .flatten()
            .filter(|page| !page.text.is_empty())
            .cloned()
            .collect())
    }

    async fn usage(&self, user: UserId) -> DomainResult<u64> {
        let tables = self.tables();
        Ok(tables
            .files
            .values()
            .filter(|(file, _)| file.user_id() == user)
            .map(|(file, _)| stored_bytes(file))
            .sum())
    }
}

impl Tables {
    /// The composite foreign keys `(persona_id, user_id)` and `(chat_id, user_id)`.
    fn check_owner(&self, user: UserId, owner: FileOwner) -> DomainResult<()> {
        let exists = match owner {
            FileOwner::Persona(persona) => self
                .personas
                .get(&persona)
                .is_some_and(|stored| stored.user_id() == user),
            FileOwner::Chat(chat) => self
                .chats
                .get(&chat)
                .is_some_and(|stored| stored.user_id() == user),
        };
        if exists {
            Ok(())
        } else {
            Err(DomainError::Internal {
                key: "testing.files.foreign-key.owner".to_owned(),
                source: None,
            })
        }
    }
}
