//! Ports of the document reader: the parser, and what it leaves in the database.

use async_trait::async_trait;
use bytes::Bytes;

use crate::domains::document::entities::Document;
use crate::domains::file::{ReadFailure, StoredFile};
use crate::ports::llm_gateway::ProviderTarget;
use crate::shared::errors::DomainResult;
use crate::shared::ids::UserId;

/// Reads the text of an untrusted document.
#[async_trait]
pub trait DocumentReader: Send + Sync {
    /// The text of every page, in order; a page without any is empty. A Word file gives one text
    /// for each heading, which it starts with ([`DocumentPage`](crate::DocumentPage)). An `Err` says nothing
    /// about the document: reading it later can work.
    async fn read(&self, bytes: Bytes) -> DomainResult<Result<Vec<String>, ReadFailure>>;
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
}

/// Turns texts into vectors through a connection of the providers file.
#[async_trait]
pub trait EmbeddingGateway: Send + Sync {
    /// One vector for each of `texts`, in their order, each `target.dimensions` long. An answer
    /// that is anything else is an error.
    async fn embed(
        &self,
        target: &EmbeddingTarget,
        texts: &[String],
    ) -> DomainResult<Vec<Vec<f32>>>;
}

/// Everything an adapter needs to reach an embedding model.
#[derive(Clone, Debug)]
pub struct EmbeddingTarget {
    pub provider: ProviderTarget,
    pub model: String,
    pub dimensions: u32,
}
