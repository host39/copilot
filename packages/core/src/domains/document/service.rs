//! Reading documents, one at a time.

use std::sync::{Arc, Mutex, PoisonError};

use crate::domains::document::embeddings::Embeddings;
use crate::domains::document::entities::Document;
use crate::domains::document::ports::{DocumentReader, DocumentRepository};
use crate::domains::document::scan::Scans;
use crate::domains::file::{FileRepository, ReadFailure, Reading, StoredFile};
use crate::ports::worker::{InlineWorker, Worker, offload};
use crate::shared::actor::Actor;
use crate::shared::constants::DOCUMENT_MAX_BYTES;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{FileId, UserId};

/// Reads the documents of the users who turned it on. The composition root runs one loop over
/// [`DocumentService::next`].
#[derive(Clone)]
pub struct DocumentService {
    store: Arc<dyn DocumentRepository>,
    files: Arc<dyn FileRepository>,
    reader: Arc<dyn DocumentReader>,
    worker: Arc<dyn Worker>,
    embeddings: Option<Arc<Embeddings>>,
    scans: Option<Arc<Scans>>,
    /// The file that is being read now.
    current: Arc<Mutex<Option<FileId>>>,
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
            scans: None,
            current: Arc::default(),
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

    /// Has the pages without text read from pictures too.
    #[must_use]
    pub fn with_scans(mut self, scans: Option<Arc<Scans>>) -> Self {
        self.scans = scans;
        self
    }

    pub fn scans(&self) -> Option<&Scans> {
        self.scans.as_deref()
    }

    pub fn embeddings(&self) -> Option<&Embeddings> {
        self.embeddings.as_deref()
    }

    /// Whether `file` is being read right now.
    pub fn is_reading(&self, file: FileId) -> bool {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) == Some(file)
    }

    pub async fn get(&self, actor: &Actor, id: FileId) -> DomainResult<StoredFile> {
        let file = self.files.get(actor.user_id, id).await?;
        file.ok_or_else(|| DomainError::not_found("File", id.to_string()))
    }

    /// Has a document that could not be read read again; any other file stays as it is.
    pub async fn retry(&self, actor: &Actor, id: FileId) -> DomainResult<StoredFile> {
        let file = self.get(actor, id).await?;
        if !matches!(file.reading(), Some(Reading::Failed(_))) {
            return Ok(file);
        }
        self.store.forget_failure(&file).await?;
        self.get(actor, id).await
    }

    /// Has the scanned pages of a document read that waits for its user.
    pub async fn scan(&self, actor: &Actor, id: FileId) -> DomainResult<StoredFile> {
        let file = self.get(actor, id).await?;
        let Some(scans) = &self.scans else {
            return Err(DomainError::validation(
                "This server has no model that reads scanned pages.",
            ));
        };
        scans.request(&file).await?;
        self.get(actor, id).await
    }

    fn set_current(&self, file: Option<FileId>) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = file;
    }

    /// Takes the next step of the work, for the next user after `last`, and gives that user;
    /// `None` when nothing is left. Reading comes first: words can be searched without vectors.
    /// Scanned pages come last, because each can take minutes.
    pub async fn next(&self, last: Option<UserId>) -> DomainResult<Option<UserId>> {
        if let Some(user) = self.read_next(last).await? {
            return Ok(Some(user));
        }
        if let Some(embeddings) = &self.embeddings
            && let Some(user) = embeddings.next(last).await?
        {
            return Ok(Some(user));
        }
        match &self.scans {
            Some(scans) => scans.next(last).await,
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
        self.set_current(Some(file.id()));
        let outcome = self.read(&file).await;
        self.set_current(None);
        let Some(outcome) = outcome? else {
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
