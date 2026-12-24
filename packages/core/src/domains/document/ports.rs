//! Ports of the document reader: the parser, and what it leaves in the database.

use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;

use crate::domains::document::embedding::ModelTag;
use crate::domains::document::entities::Document;
use crate::domains::file::{DocumentPage, ReadFailure, StoredFile};
use crate::domains::note::NoteEntry;
use crate::domains::retrieval::{FilePassage, Hit, NoteSearch, Piece};
use crate::ports::llm_gateway::ProviderTarget;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{FileId, UserId};

/// Reads the text of an untrusted document.
#[async_trait]
pub trait DocumentReader: Send + Sync {
    /// The text of every page, in order; a page without any is empty. A Word file gives one text
    /// for each heading, which it starts with ([`DocumentPage`]). An `Err` says nothing
    /// about the document: reading it later can work.
    async fn read(&self, bytes: Bytes) -> DomainResult<Result<Vec<String>, ReadFailure>>;
    /// A picture (PNG) of a page of a PDF; `None` when it cannot be drawn.
    async fn picture(&self, bytes: Bytes, page: u32) -> DomainResult<Option<Bytes>>;
}

/// Finds the documents to read, for all users, and stores what came of each.
#[async_trait]
pub trait DocumentRepository: Send + Sync {
    /// The oldest unread document of the next user after `last` (by id, around to the first)
    /// who has documents read, so no user's files hold up another's.
    async fn unread(&self, last: Option<UserId>) -> DomainResult<Option<StoredFile>>;
    /// Gives `file` what was read from another file of the same user with the same bytes;
    /// `false` when there is none.
    async fn reuse(&self, file: &StoredFile) -> DomainResult<bool>;
    /// Stores the outcome, unless the file was deleted meanwhile.
    async fn finish(
        &self,
        file: &StoredFile,
        outcome: &Result<Document, ReadFailure>,
    ) -> DomainResult<()>;
    /// Makes `file` unread again if it could not be read, and with it the same user's files with
    /// the same bytes, which would pass their failure on ([`DocumentRepository::reuse`]).
    async fn forget_failure(&self, file: &StoredFile) -> DomainResult<()>;
}

/// Finds the pages without text that no vision model was given yet, for all users.
#[async_trait]
pub trait ScanRepository: Send + Sync {
    /// The first such page of the oldest document of the next user after `last` who has documents
    /// read. One with more than `most` of them counts only once its user asked.
    async fn unscanned(
        &self,
        last: Option<UserId>,
        most: u32,
    ) -> DomainResult<Option<(StoredFile, u32)>>;
    /// A page without text of the next user after `last` that a model has read before, with its
    /// text: in another file of the user with the same bytes, or while the account was encrypted.
    async fn known_scan(
        &self,
        last: Option<UserId>,
    ) -> DomainResult<Option<(StoredFile, u32, String)>>;
    /// Stores what came of a page, empty for nothing, unless the file was deleted meanwhile. The
    /// `pieces` go after the file's others, so an answer's references stay right. `text_bytes` is
    /// the size of the document's text with this page.
    async fn finish_scan(
        &self,
        file: &StoredFile,
        page: &DocumentPage,
        pieces: &[Piece],
        text_bytes: u64,
    ) -> DomainResult<()>;
    /// The user asks for the scanned pages of `file`, however many there are.
    async fn request_scan(&self, file: &StoredFile) -> DomainResult<()>;
}

/// Turns texts into vectors through a connection of the providers file.
#[async_trait]
pub trait EmbeddingGateway: Send + Sync {
    /// One vector for each of `texts`, in their order, each `target.dimensions` long, or
    /// all equally long without it. An answer that is anything else is an error. With `within`, somebody waits: it takes no longer.
    async fn embed(
        &self,
        target: &EmbeddingTarget,
        texts: &[String],
        within: Option<Duration>,
    ) -> DomainResult<Vec<Vec<f32>>>;
}

/// Everything an adapter needs to reach an embedding model.
#[derive(Clone, Debug)]
pub struct EmbeddingTarget {
    pub provider: ProviderTarget,
    pub model: String,
    pub dimensions: Option<u32>,
}

/// The vectors of the files' pieces and of the notes. The background work covers the text files,
/// documents and notes of all users who have documents on; a search covers the given user's only.
#[async_trait]
pub trait VectorRepository: Send + Sync {
    /// Whether texts may be sent to `model`.
    async fn confirmed(&self, model: ModelTag) -> DomainResult<bool>;
    /// Makes `model` the one in use, and deletes the vectors of every other.
    async fn confirm(&self, model: ModelTag) -> DomainResult<()>;
    /// What is left to do for `model`.
    async fn work(&self, model: ModelTag) -> DomainResult<EmbeddingWork>;
    /// The oldest text file without an index of the next user after `last`.
    async fn unindexed_text(&self, last: Option<UserId>) -> DomainResult<Option<StoredFile>>;
    /// The oldest indexed file that is not finished for `model`, of the next user after `last`.
    async fn unfinished(
        &self,
        model: ModelTag,
        last: Option<UserId>,
    ) -> DomainResult<Option<StoredFile>>;
    /// Gives `file` the vectors of a finished file of the same user with the same bytes, which
    /// finishes it; `false` when there is none.
    async fn reuse_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<bool>;
    /// The next pieces of `file` that `model` has not been given.
    async fn missing(
        &self,
        model: ModelTag,
        file: &StoredFile,
        limit: usize,
    ) -> DomainResult<Vec<FilePassage>>;
    /// Stores vectors by the pieces' places, unless the file was deleted meanwhile. A piece
    /// without one was refused, and is not sent again.
    async fn store_vectors(
        &self,
        model: ModelTag,
        file: &StoredFile,
        vectors: &[(u32, Option<Vec<f32>>)],
    ) -> DomainResult<()>;
    /// Every piece of `file` was given to `model`.
    async fn finish_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<()>;
    /// Whether any piece of `files` has a vector of `model`.
    async fn any_vector(
        &self,
        model: ModelTag,
        user: UserId,
        files: &[FileId],
    ) -> DomainResult<bool>;
    /// The pieces of `files` closest to `vector`, closest first.
    async fn nearest(
        &self,
        model: ModelTag,
        user: UserId,
        files: &[FileId],
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<Hit>>;
    /// The oldest notes that `model` has not been given as they read now, of the next user after
    /// `last`.
    async fn unembedded_notes(
        &self,
        model: ModelTag,
        last: Option<UserId>,
        limit: usize,
    ) -> DomainResult<Vec<NoteEntry>>;
    /// Stores the vectors of `notes`, in their order. One corrected meanwhile counts as not given.
    /// A note without a vector was refused, and is not sent again.
    async fn store_note_vectors(
        &self,
        model: ModelTag,
        notes: &[NoteEntry],
        vectors: &[Option<Vec<f32>>],
    ) -> DomainResult<()>;
    /// Whether any note of `user` has a vector of `model`.
    async fn any_note_vector(&self, model: ModelTag, user: UserId) -> DomainResult<bool>;
    /// The notes closest to `vector`, closest first, of those that
    /// [`RetrievalRepository::search_notes`] looks through. The words of the filter do not count.
    ///
    /// [`RetrievalRepository::search_notes`]: crate::domains::retrieval::RetrievalRepository::search_notes
    async fn nearest_notes(
        &self,
        model: ModelTag,
        user: UserId,
        search: &NoteSearch<'_>,
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>>;
}

/// Files an embedding model has not seen all of, notes it has not seen, and about how many tokens
/// they hold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EmbeddingWork {
    pub files: u64,
    pub notes: u64,
    pub tokens: u64,
}
