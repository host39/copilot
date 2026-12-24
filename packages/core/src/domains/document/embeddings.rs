//! Giving the pieces of files and the notes their vectors, in the background, and searching them
//! by meaning.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;

use crate::domains::access::admin_only;
use crate::domains::document::embedding::EmbeddingModel;
use crate::domains::document::ports::{EmbeddingGateway, EmbeddingWork, VectorRepository};
use crate::domains::file::{FileRepository, StoredFile};
use crate::domains::note::NoteEntry;
use crate::domains::retrieval::{
    FilePassage, Hit, MeaningSearch, NoteSearch, RetrievalRepository, text_pieces,
};
use crate::ports::worker::{InlineWorker, Worker, offload};
use crate::shared::actor::Actor;
use crate::shared::constants::{EMBEDDING_BATCH, EMBEDDING_QUERY_SECS};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{FileId, UserId};
use crate::shared::slot::Slot;

/// A text every embedding model takes, which tells a refused text from a service in trouble.
const PROBE: &str = "Hello";

/// The embedding model, if there is one, with the vectors it gave.
pub struct Embeddings {
    model: Slot<EmbeddingModel>,
    vectors: Arc<dyn VectorRepository>,
    index: Arc<dyn RetrievalRepository>,
    files: Arc<dyn FileRepository>,
    gateway: Arc<dyn EmbeddingGateway>,
    worker: Arc<dyn Worker>,
    /// Why the last request failed, until one succeeds.
    trouble: Mutex<Option<String>>,
}

/// What an administrator sees of the embedding model.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddingStatus {
    pub service: String,
    pub model: String,
    /// Whether texts are sent. A model that has texts to catch up on waits for an administrator.
    pub confirmed: bool,
    pub work: EmbeddingWork,
    /// US dollars for the work that is left, about.
    pub cost: f64,
    pub error: Option<String>,
}

impl Embeddings {
    pub fn new(
        model: Option<EmbeddingModel>,
        vectors: Arc<dyn VectorRepository>,
        index: Arc<dyn RetrievalRepository>,
        files: Arc<dyn FileRepository>,
        gateway: Arc<dyn EmbeddingGateway>,
    ) -> Self {
        Self {
            model: Slot::new(model),
            vectors,
            index,
            files,
            gateway,
            worker: Arc::new(InlineWorker),
            trouble: Mutex::default(),
        }
    }

    /// Where long text files are cut into pieces.
    #[must_use]
    pub fn with_worker(mut self, worker: Arc<dyn Worker>) -> Self {
        self.worker = worker;
        self
    }

    /// The name of the connection that receives the texts.
    pub fn service(&self) -> Option<String> {
        self.model.get().map(|model| model.service().to_owned())
    }

    /// Uses another model from now on, or none.
    pub fn set_model(&self, model: Option<EmbeddingModel>) {
        self.model.set(model);
        self.set_trouble(None);
    }

    /// Whether `model` answers, before it is used.
    pub async fn check(&self, model: &EmbeddingModel) -> DomainResult<()> {
        let within = Duration::from_secs(EMBEDDING_QUERY_SECS);
        let probe = [PROBE.to_owned()];
        let answer = self.gateway.embed(model.target(), &probe, Some(within));
        answer.await.map(drop)
    }

    fn set_trouble(&self, trouble: Option<String>) {
        *self.trouble.lock().unwrap_or_else(PoisonError::into_inner) = trouble;
    }

    fn model(&self) -> DomainResult<Arc<EmbeddingModel>> {
        let missing = || DomainError::not_found("Embedding model", "[embedding]");
        self.model.get().ok_or_else(missing)
    }

    pub async fn status(&self, actor: &Actor) -> DomainResult<EmbeddingStatus> {
        if !actor.is_admin {
            return Err(admin_only("the embedding model"));
        }
        let model = self.model()?;
        let confirmed = self.confirmed(&model).await?;
        let work = self.vectors.work(model.tag()).await?;
        let trouble = self.trouble.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(EmbeddingStatus {
            service: model.service().to_owned(),
            model: model.name().to_owned(),
            confirmed,
            work,
            cost: model.cost(work.tokens),
            error: trouble.clone(),
        })
    }

    /// An administrator lets the texts be sent.
    pub async fn confirm(&self, actor: &Actor) -> DomainResult<EmbeddingStatus> {
        if !actor.is_admin {
            return Err(admin_only("the embedding model"));
        }
        self.vectors.confirm(self.model()?.tag()).await?;
        tracing::info!(user_id = %actor.user_id, "core.embeddings.confirmed");
        self.status(actor).await
    }

    /// A model with nothing to catch up on needs no question: the operator named it.
    async fn confirmed(&self, model: &EmbeddingModel) -> DomainResult<bool> {
        let tag = model.tag();
        if self.vectors.confirmed(tag).await? {
            return Ok(true);
        }
        let work = self.vectors.work(tag).await?;
        let idle = work.files == 0 && work.notes == 0;
        if idle {
            self.vectors.confirm(tag).await?;
        }
        Ok(idle)
    }

    /// Takes one step for the next user after `last`, and gives that user; `None` when nothing
    /// is left. Every step is stored, so a restart goes on where it stopped.
    pub(crate) async fn next(&self, last: Option<UserId>) -> DomainResult<Option<UserId>> {
        let Some(model) = self.model.get() else {
            return Ok(None);
        };
        if !self.confirmed(&model).await? {
            return Ok(None);
        }
        // Notes are few and short, so they never wait for the files.
        let notes = self
            .vectors
            .unembedded_notes(model.tag(), last, EMBEDDING_BATCH);
        let notes = notes.await?;
        if let Some(first) = notes.first() {
            let texts: Vec<String> = notes.iter().map(|entry| sent_note(&model, entry)).collect();
            let vectors = self.vectors_of(&model, &texts).await?;
            let stored = self
                .vectors
                .store_note_vectors(model.tag(), &notes, &vectors);
            stored.await?;
            return Ok(Some(first.note.user_id));
        }
        if let Some(file) = self.vectors.unindexed_text(last).await? {
            self.index(&file).await?;
            return Ok(Some(file.user_id()));
        }
        let tag = model.tag();
        let Some(file) = self.vectors.unfinished(tag, last).await? else {
            return Ok(None);
        };
        let user = file.user_id();
        if self.vectors.reuse_vectors(tag, &file).await? {
            return Ok(Some(user));
        }
        let pieces = self.vectors.missing(tag, &file, EMBEDDING_BATCH).await?;
        if pieces.is_empty() {
            self.vectors.finish_vectors(tag, &file).await?;
            tracing::info!(file_id = %file.id(), "core.embeddings.finished");
            return Ok(Some(user));
        }
        let texts: Vec<String> = pieces.iter().map(|piece| sent(&model, piece)).collect();
        let vectors = self.vectors_of(&model, &texts).await?;
        let parts = pieces.iter().map(|piece| piece.part);
        let vectors: Vec<(u32, Option<Vec<f32>>)> = parts.zip(vectors).collect();
        self.vectors.store_vectors(tag, &file, &vectors).await?;
        Ok(Some(user))
    }

    /// The vectors of `texts`, in their order; a text the service refuses has none.
    async fn vectors_of(
        &self,
        model: &EmbeddingModel,
        texts: &[String],
    ) -> DomainResult<Vec<Option<Vec<f32>>>> {
        match self.embed(model, texts, None).await {
            Ok(vectors) => Ok(vectors.into_iter().map(Some).collect()),
            Err(error) => self.one_by_one(model, texts, error).await,
        }
    }

    /// Finds the texts for which a batch failed with `error`, and leaves them without a vector:
    /// tried again and again, one would hold up the texts of every user. Gives the error when the
    /// service answers nothing at all.
    async fn one_by_one(
        &self,
        model: &EmbeddingModel,
        texts: &[String],
        error: DomainError,
    ) -> DomainResult<Vec<Option<Vec<f32>>>> {
        let probe = [PROBE.to_owned()];
        if self.embed(model, &probe, None).await.is_err() {
            return Err(error);
        }
        let mut vectors = Vec::with_capacity(texts.len());
        for text in texts {
            match self.embed(model, std::slice::from_ref(text), None).await {
                Ok(vector) => vectors.extend(vector.into_iter().map(Some)),
                Err(error) => {
                    if self.embed(model, &probe, None).await.is_err() {
                        return Err(error);
                    }
                    vectors.push(None);
                }
            }
        }
        let refused = vectors.iter().filter(|vector| vector.is_none()).count();
        if refused > 0 {
            tracing::warn!(refused, "core.embeddings.refused");
        }
        Ok(vectors)
    }

    async fn index(&self, file: &StoredFile) -> DomainResult<()> {
        let user = file.user_id();
        let Some(bytes) = self.files.content(user, file.id()).await? else {
            return Ok(());
        };
        let pieces = offload(&*self.worker, move || {
            text_pieces(&String::from_utf8_lossy(&bytes))
        })
        .await;
        self.index.index(user, file.id(), &pieces).await
    }

    async fn embed(
        &self,
        model: &EmbeddingModel,
        texts: &[String],
        within: Option<Duration>,
    ) -> DomainResult<Vec<Vec<f32>>> {
        let answer = self.gateway.embed(model.target(), texts, within).await;
        let trouble = match &answer {
            Ok(_) => None,
            // Only these are written for people.
            Err(error @ DomainError::Upstream { .. }) => Some(error.to_string()),
            Err(_) => Some("The request failed. The log says why.".to_owned()),
        };
        self.set_trouble(trouble);
        answer
    }

    /// The vector of a question somebody waits with.
    async fn asked(&self, model: &EmbeddingModel, query: &str) -> DomainResult<Option<Vec<f32>>> {
        let within = Duration::from_secs(EMBEDDING_QUERY_SECS);
        let query = [model.query(query)];
        Ok(self.embed(model, &query, Some(within)).await?.pop())
    }
}

/// What `model` gets of a piece.
fn sent(model: &EmbeddingModel, piece: &FilePassage) -> String {
    match &piece.heading {
        Some(heading) => {
            let title = format!("{}, {heading}", piece.name);
            model.document(&title, &piece.text)
        }
        None => model.document(&piece.name, &piece.text),
    }
}

/// What `model` gets of a note.
fn sent_note(model: &EmbeddingModel, entry: &NoteEntry) -> String {
    model.document(&entry.chat_title, &entry.note.content)
}

#[async_trait]
impl MeaningSearch for Embeddings {
    async fn nearest(
        &self,
        user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        let Some(model) = self.model.get() else {
            return Ok(Vec::new());
        };
        let tag = model.tag();
        if !self.vectors.any_vector(tag, user, files).await? {
            return Ok(Vec::new());
        }
        let Some(vector) = self.asked(&model, query).await? else {
            return Ok(Vec::new());
        };
        self.vectors.nearest(tag, user, files, &vector, limit).await
    }

    async fn nearest_notes(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let Some(model) = self.model.get() else {
            return Ok(Vec::new());
        };
        let tag = model.tag();
        if !self.vectors.any_note_vector(tag, user).await? {
            return Ok(Vec::new());
        }
        let Some(vector) = self.asked(&model, query).await? else {
            return Ok(Vec::new());
        };
        self.vectors
            .nearest_notes(tag, user, search, &vector, limit)
            .await
    }
}

#[cfg(test)]
mod tests;
