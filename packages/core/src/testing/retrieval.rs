//! In-memory `RetrievalRepository`. A word matches when the text contains it, in any case; the
//! ranking is the database's to test.

use async_trait::async_trait;

use crate::domains::chat::{MessageStatus, Part, Role};
use crate::domains::file::StoredFile;
use crate::domains::note::NoteEntry;
use crate::domains::retrieval::{
    ChatAccess, ChatFilter, ChatPassage, ChatScope, FilePassage, Hit, NoteSearch, Piece, ReadFrom,
    Reader, RetrievalRepository,
};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, FileId, UserId};
use crate::testing::store::{MemoryStore, Tables};

fn owns(tables: &Tables, user: UserId, reader: Reader) -> bool {
    match reader {
        Reader::Chat(id) => tables.chats.get(&id).map(|row| row.user_id()),
        Reader::Project(id) => tables.projects.get(&id).map(|row| row.user_id()),
    }
    .is_some_and(|owner| owner == user)
}

fn matches(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .any(|word| text.contains(word))
}

pub(crate) fn passage(file: &StoredFile, part: u32, piece: &Piece) -> FilePassage {
    FilePassage {
        file_id: file.id(),
        name: file.name().to_owned(),
        part,
        page: piece.page,
        heading: piece.heading.clone(),
        text: piece.text.clone(),
        scanned: piece.scanned,
    }
}

#[async_trait]
impl RetrievalRepository for MemoryStore {
    async fn access(&self, user: UserId, reader: Reader) -> DomainResult<Option<ChatAccess>> {
        let tables = self.tables();
        let owned = owns(&tables, user, reader);
        Ok(tables.chat_access.get(&reader).filter(|_| owned).cloned())
    }

    async fn set_access(
        &self,
        user: UserId,
        reader: Reader,
        access: Option<&ChatAccess>,
    ) -> DomainResult<bool> {
        let mut tables = self.tables();
        let picked = access.map(|access| access.chats.as_slice());
        let owned = picked
            .unwrap_or_default()
            .iter()
            .map(|id| Reader::Chat(*id))
            .chain([reader])
            .all(|reader| owns(&tables, user, reader));
        if owned {
            match access {
                Some(access) => tables.chat_access.insert(reader, access.clone()),
                None => tables.chat_access.remove(&reader),
            };
        }
        Ok(owned)
    }

    async fn unindexed(&self, _user: UserId, files: &[FileId]) -> DomainResult<Vec<FileId>> {
        let tables = self.tables();
        Ok(files
            .iter()
            .filter(|id| !tables.file_chunks.contains_key(id))
            .copied()
            .collect())
    }

    async fn index(&self, _user: UserId, file: FileId, pieces: &[Piece]) -> DomainResult<()> {
        self.tables().file_chunks.insert(file, pieces.to_vec());
        Ok(())
    }

    async fn search_files(
        &self,
        user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        let tables = self.tables();
        let mut found = Vec::new();
        for id in files {
            let Some((file, _)) = tables
                .files
                .get(id)
                .filter(|(row, _)| row.user_id() == user)
            else {
                continue;
            };
            let pieces = tables.file_chunks.get(id).into_iter().flatten();
            for (part, piece) in (1..).zip(pieces) {
                if matches(&piece.text, query) {
                    let passage = passage(file, part, piece);
                    found.push(Hit {
                        passage,
                        score: 1.0,
                    });
                }
            }
        }
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn read_file(
        &self,
        user: UserId,
        file: FileId,
        start: ReadFrom,
        limit: u32,
    ) -> DomainResult<Vec<FilePassage>> {
        let tables = self.tables();
        let Some((stored, _)) = tables
            .files
            .get(&file)
            .filter(|(row, _)| row.user_id() == user)
        else {
            return Ok(Vec::new());
        };
        let pieces = tables.file_chunks.get(&file).into_iter().flatten();
        let mut pieces: Vec<(u32, &Piece)> = (1..).zip(pieces).collect();
        pieces.sort_by_key(|(part, piece)| (piece.page, *part));
        Ok(pieces
            .into_iter()
            .skip_while(|(part, piece)| match start {
                ReadFrom::Part(from) => *part != from,
                ReadFrom::Page(page) => piece.page != Some(page),
            })
            .take(limit as usize)
            .map(|(part, piece)| passage(stored, part, piece))
            .collect())
    }

    async fn search_chats(
        &self,
        user: UserId,
        reader: ChatId,
        scope: &ChatScope,
        filter: &ChatFilter,
        limit: u32,
    ) -> DomainResult<Vec<ChatPassage>> {
        let tables = self.tables();
        Ok(tables
            .messages
            .values()
            .rev()
            .filter_map(|message| {
                let chat = tables.chats.get(&message.chat_id())?;
                let in_scope = match scope {
                    ChatScope::Account => true,
                    ChatScope::Project(id) => chat.project_id() == Some(*id),
                    ChatScope::Chats(ids) => ids.contains(&chat.id()),
                };
                let text: Vec<&str> = message
                    .parts()
                    .iter()
                    .filter_map(|part| match part {
                        Part::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                let text = text.join("\n");
                let found = in_scope
                    && chat.user_id() == user
                    && chat.id() != reader
                    && message.role() != Role::Tool
                    && message.status() == MessageStatus::Complete
                    && !text.is_empty()
                    && filter.chat.is_none_or(|id| id == chat.id())
                    && filter.after.is_none_or(|at| message.created_at() >= at)
                    && filter.before.is_none_or(|at| message.created_at() < at)
                    && filter
                        .query
                        .as_ref()
                        .is_none_or(|query| matches(&text, query));
                found.then(|| ChatPassage {
                    chat_id: chat.id(),
                    chat_title: chat.title().to_owned(),
                    message_id: message.id(),
                    role: message.role(),
                    at: message.created_at(),
                    text,
                })
            })
            .take(limit as usize)
            .collect())
    }

    async fn search_notes(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let tables = self.tables();
        let notes = tables.notes_in(user, search).filter(|entry| {
            let query = search.filter.query.as_ref();
            query.is_none_or(|query| matches(&entry.note.content, query))
        });
        Ok(notes.take(limit as usize).collect())
    }

    async fn has_notes(&self, user: UserId, chat: ChatId) -> DomainResult<bool> {
        let tables = self.tables();
        let mut notes = tables.notes_of(user);
        Ok(notes.any(|entry| entry.note.chat_id == chat))
    }
}

impl Tables {
    /// The notes `search` looks through, whatever their words.
    pub(crate) fn notes_in(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
    ) -> impl Iterator<Item = NoteEntry> {
        let NoteSearch {
            reader,
            scope,
            filter,
        } = *search;
        self.notes_of(user).filter(move |entry| {
            let note = &entry.note;
            let in_scope = match scope {
                None => false,
                Some(ChatScope::Account) => true,
                Some(ChatScope::Project(id)) => entry.project_id == Some(*id),
                Some(ChatScope::Chats(ids)) => ids.contains(&note.chat_id),
            };
            (in_scope || note.chat_id == reader)
                && filter.chat.is_none_or(|id| id == note.chat_id)
                && filter.after.is_none_or(|at| note.ends_at >= at)
                && filter.before.is_none_or(|at| note.starts_at < at)
        })
    }
}
