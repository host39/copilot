//! Search use cases.

use std::sync::Arc;

use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::file::{FileKind, FileOwner, FileRepository, StoredFile};
use crate::domains::retrieval::entities::{
    ChatAccess, ChatAccessMode, ChatFilter, ChatPassage, ChatScope, FilePassage, chunks,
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
    files: Arc<dyn FileRepository>,
    pub(crate) clock: Arc<dyn Clock>,
    worker: Arc<dyn Worker>,
}

impl RetrievalService {
    pub fn new(
        store: Arc<dyn RetrievalRepository>,
        chats: Arc<dyn ChatRepository>,
        files: Arc<dyn FileRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            chats,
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

    /// Which other chats `id` may read: the user's choice, else the default.
    pub async fn access(&self, actor: &Actor, id: ChatId) -> DomainResult<ChatAccess> {
        let chat = self
            .chats
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("Chat", id.to_string()))?;
        self.access_of(actor, &chat).await
    }

    /// Saves the user's choice; `None` goes back to the default.
    pub async fn set_access(
        &self,
        actor: &Actor,
        id: ChatId,
        access: Option<ChatAccess>,
    ) -> DomainResult<ChatAccess> {
        let access = access.map(|access| match access.mode {
            ChatAccessMode::Selected => ChatAccess {
                chats: unique(access.chats, id),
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
            .set_access(actor.user_id, id, access.as_ref())
            .await?
        {
            return Err(DomainError::not_found("Chat", id.to_string()));
        }
        self.access(actor, id).await
    }

    /// The text files `chat` can search: its own, and the project files that are not already in
    /// every prompt.
    pub(crate) async fn files(&self, actor: &Actor, chat: &Chat) -> DomainResult<Vec<StoredFile>> {
        let user = actor.user_id;
        let mut files = self.files.list(user, FileOwner::Chat(chat.id())).await?;
        if let Some(project) = chat.project_id() {
            let project = self.files.list(user, FileOwner::Project(project)).await?;
            files.extend(project.into_iter().filter(|file| !file.included()));
        }
        files.retain(|file| {
            file.media()
                .is_some_and(|media| media.kind() == FileKind::Text)
        });
        Ok(files)
    }

    /// The best pieces for `query`. A file is indexed when it is first searched, so an upload
    /// costs nothing while nobody searches.
    pub(crate) async fn search_files(
        &self,
        actor: &Actor,
        chat: &Chat,
        query: &str,
    ) -> DomainResult<Vec<FilePassage>> {
        let user = actor.user_id;
        let ids: Vec<FileId> = self
            .files(actor, chat)
            .await?
            .iter()
            .map(StoredFile::id)
            .collect();
        // One at a time: a file's bytes are in memory while it is cut.
        for id in self.store.unindexed(user, &ids).await? {
            let Some(bytes) = self.files.content(user, id).await? else {
                continue;
            };
            let pieces = offload(&*self.worker, move || {
                chunks(&String::from_utf8_lossy(&bytes))
            })
            .await;
            self.store.index(user, id, &pieces).await?;
        }
        self.store
            .search_files(user, &ids, query, FILE_PASSAGES)
            .await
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
        let saved = self.store.access(actor.user_id, chat.id()).await?;
        Ok(saved.unwrap_or_else(|| ChatAccess::default_for(chat)))
    }
}

/// The picked chats once each, without the chat itself.
fn unique(mut chats: Vec<ChatId>, own: ChatId) -> Vec<ChatId> {
    chats.sort_unstable();
    chats.dedup();
    chats.retain(|id| *id != own);
    chats
}

#[cfg(test)]
mod tests;
