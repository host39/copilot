//! Retrieval persistence port. Every method reads and writes the given user's rows only.

use async_trait::async_trait;

use crate::domains::retrieval::entities::{
    ChatAccess, ChatFilter, ChatPassage, ChatScope, FilePassage, Piece, ReadFrom, Reader,
};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, FileId, UserId};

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
    /// The pieces of `files` with any word of `query`, best first.
    async fn search_files(
        &self,
        user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<FilePassage>>;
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
}
