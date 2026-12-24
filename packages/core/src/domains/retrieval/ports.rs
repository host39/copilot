//! Retrieval persistence port. Every method reads and writes the given user's rows only.

use async_trait::async_trait;

use crate::domains::note::NoteEntry;
use crate::domains::retrieval::entities::{
    ChatAccess, ChatFilter, ChatPassage, ChatScope, FilePassage, Hit, NoteSearch, Piece, ReadFrom,
    Reader,
};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, FileId, UserId};

/// Finds passages and notes that say the same in other words.
#[async_trait]
pub trait MeaningSearch: Send + Sync {
    /// The pieces of `files` closest in meaning to `query`, closest first, with the cosine of
    /// the angle as their score. Pieces without a vector are left out.
    async fn nearest(
        &self,
        user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<Hit>>;
    /// The notes closest in meaning to `query`, closest first, of those that
    /// [`RetrievalRepository::search_notes`] looks through.
    async fn nearest_notes(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>>;
}

#[async_trait]
pub trait RetrievalRepository: Send + Sync {
    /// `None` when the user never chose for this chat or project.
    async fn access(&self, user: UserId, reader: Reader) -> DomainResult<Option<ChatAccess>>;
    /// `None` goes back to the default. `false`, with nothing written, when the user has no
    /// such chat or project, or a picked chat is not theirs.
    async fn set_access(
        &self,
        user: UserId,
        reader: Reader,
        access: Option<&ChatAccess>,
    ) -> DomainResult<bool>;
    /// Those of `files` that have no index yet.
    async fn unindexed(&self, user: UserId, files: &[FileId]) -> DomainResult<Vec<FileId>>;
    /// Stores a file's pieces. Files never change, and deleting one deletes them.
    async fn index(&self, user: UserId, file: FileId, pieces: &[Piece]) -> DomainResult<()>;
    /// The pieces of `files` with any word of `query`, best first. The score is the share of the
    /// query they have, from 0 to 1, where a word counts more the fewer pieces have it: words
    /// like "the" count for almost nothing in every language.
    async fn search_files(
        &self,
        user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<Hit>>;
    /// The pieces of `file` in order, from `start` on.
    async fn read_file(
        &self,
        user: UserId,
        file: FileId,
        start: ReadFrom,
        limit: u32,
    ) -> DomainResult<Vec<FilePassage>>;
    /// Finished messages with text in the chats of `scope`, never in `reader` itself.
    async fn search_chats(
        &self,
        user: UserId,
        reader: ChatId,
        scope: &ChatScope,
        filter: &ChatFilter,
        limit: u32,
    ) -> DomainResult<Vec<ChatPassage>>;
    /// Notes of the chats of `scope`, and of `reader` itself, whose older messages are no longer
    /// in its requests. A note is in a period when it covers any of it.
    async fn search_notes(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>>;
    /// Whether `chat` itself has a note.
    async fn has_notes(&self, user: UserId, chat: ChatId) -> DomainResult<bool>;
}
