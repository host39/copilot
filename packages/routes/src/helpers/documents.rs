//! Reads the users' documents and gets their vectors in the background (`FEATURE_RAG`): one loop,
//! one step at a time.

use std::sync::Arc;
use std::time::Duration;

use copilot_core::shared::constants::{DOCUMENT_CHECK_SECS, DOCUMENT_RETRY_SECS};
use copilot_core::{DocumentService, Embeddings};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// The document service with the bell that wakes its loop.
pub struct Documents {
    service: DocumentService,
    bell: Notify,
}

impl Documents {
    pub fn new(service: DocumentService) -> Self {
        Self {
            service,
            bell: Notify::new(),
        }
    }

    pub fn service(&self) -> &DocumentService {
        &self.service
    }

    pub fn embeddings(&self) -> Option<&Embeddings> {
        self.service.embeddings()
    }

    /// Something to do may have come: a file, a user who turned documents on, or an administrator
    /// who confirmed the embedding model.
    pub fn wake(&self) {
        self.bell.notify_one();
    }

    /// Reads until `shutdown` is cancelled, which also ends the process of a document in the
    /// middle; it is read again after the next start. An error, such as a database that is away,
    /// is tried again after growing waits.
    pub fn start(self: Arc<Self>, shutdown: CancellationToken) -> JoinHandle<()> {
        tokio::spawn(async move {
            tokio::select! {
                () = shutdown.cancelled() => {}
                () = self.read() => {}
            }
        })
    }

    async fn read(&self) {
        let longest = Duration::from_secs(DOCUMENT_CHECK_SECS);
        let first = Duration::from_secs(DOCUMENT_RETRY_SECS);
        let mut wait = first;
        let mut last = None;
        loop {
            match self.service.next(last).await {
                Ok(Some(user)) => {
                    last = Some(user);
                    wait = first;
                }
                Ok(None) => {
                    wait = first;
                    let _ = tokio::time::timeout(longest, self.bell.notified()).await;
                }
                Err(error) => {
                    tracing::warn!(error = %error, "api.documents.read.failed");
                    let _ = tokio::time::timeout(wait, self.bell.notified()).await;
                    wait = (wait * 2).min(longest);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Bytes;
    use copilot_core::testing::{FixedClock, MemoryStore, ScriptedReader, actor};
    use copilot_core::{
        Chat, ChatRepository, DomainError, FileLimits, FileOwner, FileRepository, FileService,
        SettingsService, SettingsUpdate,
    };

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn reads_when_woken_and_tries_again_after_an_error() {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        let reader = Arc::new(ScriptedReader::default());
        let service = DocumentService::new(store.clone(), store.clone(), reader.clone());
        let documents = Arc::new(Documents::new(service));
        let shutdown = CancellationToken::new();
        let task = documents.clone().start(shutdown.clone());

        let user = actor();
        let chat = Chat::create(
            user.user_id,
            copilot_core::PersonaId::first(user.user_id),
            copilot_core::Clock::now(&*clock),
        );
        ChatRepository::insert(&*store, &chat).await.unwrap();
        let on = SettingsUpdate {
            documents: Some(true),
            ..SettingsUpdate::default()
        };
        let settings = SettingsService::new(store.clone(), clock.clone());
        settings.update(&user, on).await.unwrap();
        reader.push(Err(DomainError::Internal {
            key: "documents.reader.start.failed".to_owned(),
            source: None,
        }));
        reader.push(Ok(Ok(vec!["Text".to_owned()])));
        let files = FileService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            clock,
            FileLimits::default(),
        );
        let pdf = Bytes::from_static(b"%PDF-1.7\n<< /Type /Page >>");
        let owner = FileOwner::Chat(chat.id());
        let file = files.upload(&user, owner, "a.pdf", pdf).await.unwrap();
        documents.wake();
        tokio::time::sleep(Duration::from_secs(DOCUMENT_RETRY_SECS + 1)).await;
        assert_eq!(reader.left(), 0);
        let read = FileRepository::get(&*store, user.user_id, file.id()).await;
        assert!(read.unwrap().unwrap().text_bytes().is_some());

        shutdown.cancel();
        task.await.unwrap();
    }
}
