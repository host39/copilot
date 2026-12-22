//! Reading documents, one at a time.

use std::sync::Arc;

use crate::domains::document::embeddings::Embeddings;
use crate::domains::document::entities::Document;
use crate::domains::document::ports::{DocumentReader, DocumentRepository};
use crate::domains::file::{FileRepository, ReadFailure, StoredFile};
use crate::ports::worker::{InlineWorker, Worker, offload};
use crate::shared::constants::DOCUMENT_MAX_BYTES;
use crate::shared::errors::DomainResult;
use crate::shared::ids::UserId;

/// Reads the documents of the users who turned it on. The composition root runs one loop over
/// [`DocumentService::next`].
#[derive(Clone)]
pub struct DocumentService {
    store: Arc<dyn DocumentRepository>,
    files: Arc<dyn FileRepository>,
    reader: Arc<dyn DocumentReader>,
    worker: Arc<dyn Worker>,
    embeddings: Option<Arc<Embeddings>>,
}

impl DocumentService {
    pub fn new(
        store: Arc<dyn DocumentRepository>,
        files: Arc<dyn FileRepository>,
        reader: Arc<dyn DocumentReader>,
    ) -> Self {
        Self {
            store,
            files,
            reader,
            worker: Arc::new(InlineWorker),
            embeddings: None,
        }
    }

    /// Where long documents are cut into pieces.
    #[must_use]
    pub fn with_worker(mut self, worker: Arc<dyn Worker>) -> Self {
        self.worker = worker;
        self
    }

    /// Gives what was read its vectors too.
    #[must_use]
    pub fn with_embeddings(mut self, embeddings: Option<Arc<Embeddings>>) -> Self {
        self.embeddings = embeddings;
        self
    }

    pub fn embeddings(&self) -> Option<&Embeddings> {
        self.embeddings.as_deref()
    }

    /// Takes the next step of the work, for the next user after `last`, and gives that user;
    /// `None` when nothing is left. Reading comes first: words can be searched without vectors.
    pub async fn next(&self, last: Option<UserId>) -> DomainResult<Option<UserId>> {
        if let Some(user) = self.read_next(last).await? {
            return Ok(Some(user));
        }
        match &self.embeddings {
            Some(embeddings) => embeddings.next(last).await,
            None => Ok(None),
        }
    }

    /// Reads one document of the next user after `last`, and gives that user; `None` when nothing
    /// is left. A document is unread until its outcome is stored, so one that a stopped server
    /// was reading is read again. An `Err` is the service's trouble, not the document's.
    async fn read_next(&self, last: Option<UserId>) -> DomainResult<Option<UserId>> {
        let Some(file) = self.store.unread(last).await? else {
            return Ok(None);
        };
        let user = file.user_id();
        if self.store.reuse(&file).await? {
            tracing::info!(file_id = %file.id(), "core.documents.reused");
            return Ok(Some(user));
        }
        let Some(outcome) = self.read(&file).await? else {
            return Ok(Some(user));
        };
        self.store.finish(&file, &outcome).await?;
        match &outcome {
            Ok(document) => tracing::info!(
                file_id = %file.id(),
                pages = ?document.page_count,
                pages_with_text = document.pages.len(),
                "core.documents.read"
            ),
            Err(failure) => tracing::info!(
                file_id = %file.id(),
                reason = failure.as_str(),
                "core.documents.unreadable"
            ),
        }
        Ok(Some(user))
    }

    /// `None` when the file was deleted.
    async fn read(&self, file: &StoredFile) -> DomainResult<Option<Result<Document, ReadFailure>>> {
        if file.size_bytes() > DOCUMENT_MAX_BYTES {
            return Ok(Some(Err(ReadFailure::TooLarge)));
        }
        let content = self.files.content(file.user_id(), file.id()).await?;
        let (Some(media), Some(bytes)) = (file.media(), content) else {
            return Ok(None);
        };
        Ok(Some(match self.reader.read(bytes).await? {
            Ok(texts) => Ok(offload(&*self.worker, move || Document::new(media, &texts)).await),
            Err(failure) => Err(failure),
        }))
    }
}

#[cfg(test)]
mod tests;
