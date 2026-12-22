//! Search use cases.

use std::sync::Arc;

use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::file::{
    FileKind, FileOwner, FileRepository, MediaType, ReadFailure, Reading, StoredFile,
};
use crate::domains::project::ProjectRepository;
use crate::domains::retrieval::entities::{
    ChatAccess, ChatAccessMode, ChatFilter, ChatPassage, ChatScope, FilePassage, Reader,
    text_pieces,
};
use crate::domains::retrieval::ports::RetrievalRepository;
use crate::ports::clock::Clock;
use crate::ports::worker::{InlineWorker, Worker, offload};
use crate::shared::actor::Actor;
use crate::shared::constants::{CHAT_PASSAGES, FILE_PASSAGES, READABLE_CHATS_MAX};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId};

/// Searches a chat's files and the chats it may read.
#[derive(Clone)]
pub struct RetrievalService {
    store: Arc<dyn RetrievalRepository>,
    chats: Arc<dyn ChatRepository>,
    projects: Arc<dyn ProjectRepository>,
    files: Arc<dyn FileRepository>,
    pub(crate) clock: Arc<dyn Clock>,
    worker: Arc<dyn Worker>,
}

impl RetrievalService {
    pub fn new(
        store: Arc<dyn RetrievalRepository>,
        chats: Arc<dyn ChatRepository>,
        projects: Arc<dyn ProjectRepository>,
        files: Arc<dyn FileRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            chats,
            projects,
            files,
            clock,
            worker: Arc::new(InlineWorker),
        }
    }

    /// Where long files are cut into pieces.
    #[must_use]
    pub fn with_worker(mut self, worker: Arc<dyn Worker>) -> Self {
        self.worker = worker;
        self
    }

    /// Which other chats `reader` may read: the user's choice, else its project's, else the
    /// default.
    pub async fn access(&self, actor: &Actor, reader: Reader) -> DomainResult<ChatAccess> {
        let user = actor.user_id;
        match reader {
            Reader::Chat(id) => {
                let chat = self.chats.get(user, id).await?;
                let chat = chat.ok_or_else(|| not_found(reader))?;
                self.access_of(actor, &chat).await
            }
            Reader::Project(id) => {
                let project = self.projects.get(user, id).await?;
                project.ok_or_else(|| not_found(reader))?;
                let saved = self.store.access(user, reader).await?;
                Ok(saved.unwrap_or_else(|| ChatAccess::default_in(Some(id))))
            }
        }
    }

    /// Saves the user's choice; `None` goes back to the default.
    pub async fn set_access(
        &self,
        actor: &Actor,
        reader: Reader,
        access: Option<ChatAccess>,
    ) -> DomainResult<ChatAccess> {
        let access = access.map(|access| match access.mode {
            ChatAccessMode::Selected => ChatAccess {
                chats: unique(access.chats, reader),
                ..access
            },
            _ => ChatAccess {
                chats: Vec::new(),
                ..access
            },
        });
        if access
            .as_ref()
            .is_some_and(|access| access.chats.len() > READABLE_CHATS_MAX)
        {
            return Err(DomainError::validation(format!(
                "Pick at most {READABLE_CHATS_MAX} chats."
            ))
            .with_field("chatIds"));
        }
        if !self
            .store
            .set_access(actor.user_id, reader, access.as_ref())
            .await?
        {
            return Err(not_found(reader));
        }
        self.access(actor, reader).await
    }

    /// The files `chat` can search: its own, and the project files that are not already in every
    /// prompt. Text files, and with `documents` those Copilot reads the text of.
    pub(crate) async fn files(
        &self,
        actor: &Actor,
        chat: &Chat,
        documents: bool,
    ) -> DomainResult<Vec<StoredFile>> {
        let user = actor.user_id;
        let mut files = self.files.list(user, FileOwner::Chat(chat.id())).await?;
        if let Some(project) = chat.project_id() {
            let project = self.files.list(user, FileOwner::Project(project)).await?;
            files.extend(project.into_iter().filter(|file| !file.included()));
        }
        files.retain(|file| match file.media().map(MediaType::kind) {
            Some(FileKind::Text) => true,
            Some(FileKind::Pdf | FileKind::Word) => documents,
            _ => false,
        });
        Ok(files)
    }

    /// The best pieces for `query`, and the documents whose text it cannot find. A text file is
    /// indexed when it is first searched, so an upload costs nothing while nobody searches.
    pub(crate) async fn search_files(
        &self,
        actor: &Actor,
        chat: &Chat,
        query: &str,
        documents: bool,
    ) -> DomainResult<Found> {
        let user = actor.user_id;
        let files = self.files(actor, chat, documents).await?;
        let (texts, documents): (Vec<&StoredFile>, Vec<&StoredFile>) = files
            .iter()
            .partition(|file| file.media().map(MediaType::kind) == Some(FileKind::Text));
        let mut ids: Vec<FileId> = texts.into_iter().map(StoredFile::id).collect();
        // One at a time: a file's bytes are in memory while it is cut.
        for id in self.store.unindexed(user, &ids).await? {
            let Some(bytes) = self.files.content(user, id).await? else {
                continue;
            };
            let pieces = offload(&*self.worker, move || {
                text_pieces(&String::from_utf8_lossy(&bytes))
            })
            .await;
            self.store.index(user, id, &pieces).await?;
        }
        let mut unread = Vec::new();
        for file in documents {
            match unread_reason(file) {
                Some(reason) => unread.push((file.name().to_owned(), reason)),
                None => ids.push(file.id()),
            }
        }
        let passages = self
            .store
            .search_files(user, &ids, query, FILE_PASSAGES)
            .await?;
        Ok(Found { passages, unread })
    }

    pub(crate) async fn scope(
        &self,
        actor: &Actor,
        chat: &Chat,
    ) -> DomainResult<Option<ChatScope>> {
        Ok(self.access_of(actor, chat).await?.scope(chat))
    }

    pub(crate) async fn search_chats(
        &self,
        actor: &Actor,
        chat: &Chat,
        filter: &ChatFilter,
    ) -> DomainResult<Vec<ChatPassage>> {
        let Some(scope) = self.scope(actor, chat).await? else {
            return Err(DomainError::validation(
                "This chat may not read other chats.",
            ));
        };
        self.store
            .search_chats(actor.user_id, chat.id(), &scope, filter, CHAT_PASSAGES)
            .await
    }

    async fn access_of(&self, actor: &Actor, chat: &Chat) -> DomainResult<ChatAccess> {
        let user = actor.user_id;
        let mut saved = self.store.access(user, Reader::Chat(chat.id())).await?;
        if let (None, Some(project)) = (&saved, chat.project_id()) {
            saved = self.store.access(user, Reader::Project(project)).await?;
        }
        Ok(saved.unwrap_or_else(|| ChatAccess::default_in(chat.project_id())))
    }
}

/// What a search of files gives.
pub(crate) struct Found {
    pub(crate) passages: Vec<FilePassage>,
    /// The documents no search can find text in, by name, and why.
    pub(crate) unread: Vec<(String, &'static str)>,
}

/// Why the text of a document is not there to search; `None` when it is.
fn unread_reason(file: &StoredFile) -> Option<&'static str> {
    match file.reading() {
        None => Some("Copilot is still reading it. Try again in a moment."),
        Some(Reading::Failed(ReadFailure::Damaged)) => Some("The file is damaged."),
        Some(Reading::Failed(ReadFailure::Encrypted)) => Some("The file needs a password."),
        Some(Reading::Failed(ReadFailure::TooLarge)) => Some("The file is too large to read."),
        Some(Reading::Failed(ReadFailure::TooComplex)) => Some("The file is too complex to read."),
        Some(Reading::Ready { blank_pages: 0, .. }) if file.text_bytes().is_none() => {
            Some("It has no text.")
        }
        Some(Reading::Ready { .. }) if file.text_bytes().is_none() => {
            Some("Its pages have no text. They may be scans.")
        }
        Some(Reading::Ready { .. }) => None,
    }
}

/// The picked chats once each, without the chat itself.
fn unique(mut chats: Vec<ChatId>, reader: Reader) -> Vec<ChatId> {
    chats.sort_unstable();
    chats.dedup();
    chats.retain(|id| Reader::Chat(*id) != reader);
    chats
}

/// The error of a picked chat that is not the user's too: it says no more than that.
fn not_found(reader: Reader) -> DomainError {
    match reader {
        Reader::Chat(id) => DomainError::not_found("Chat", id.to_string()),
        Reader::Project(id) => DomainError::not_found("Project", id.to_string()),
    }
}

#[cfg(test)]
mod tests;
