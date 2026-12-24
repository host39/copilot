//! Search use cases.

use std::sync::Arc;

use futures_util::future::try_join3;

use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::file::{
    FileKind, FileOwner, FileRepository, MediaType, ReadFailure, Reading, StoredFile,
};
use crate::domains::note::NoteEntry;
use crate::domains::project::ProjectRepository;
use crate::domains::retrieval::citation::{parse, tag};
use crate::domains::retrieval::entities::{
    ChatAccess, ChatAccessMode, ChatFilter, ChatPassage, ChatScope, FilePassage, Hit, NoteSearch,
    ReadFrom, Reader, text_pieces,
};
use crate::domains::retrieval::ports::{MeaningSearch, RetrievalRepository};
use crate::ports::clock::Clock;
use crate::ports::worker::{InlineWorker, Worker, offload};
use crate::shared::actor::Actor;
use crate::shared::constants::{
    CHAT_PASSAGES, FILE_CANDIDATES, FILE_PASSAGES, NOTE_PASSAGES, READABLE_CHATS_MAX,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, UserId};

/// Searches a chat's files and the chats it may read.
#[derive(Clone)]
pub struct RetrievalService {
    store: Arc<dyn RetrievalRepository>,
    chats: Arc<dyn ChatRepository>,
    projects: Arc<dyn ProjectRepository>,
    files: Arc<dyn FileRepository>,
    pub(crate) clock: Arc<dyn Clock>,
    worker: Arc<dyn Worker>,
    meanings: Option<Arc<dyn MeaningSearch>>,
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
            meanings: None,
        }
    }

    /// Where long files are cut into pieces.
    #[must_use]
    pub fn with_worker(mut self, worker: Arc<dyn Worker>) -> Self {
        self.worker = worker;
        self
    }

    /// Searches files by meaning too, for users who have documents on.
    #[must_use]
    pub fn with_meanings(mut self, meanings: Option<Arc<dyn MeaningSearch>>) -> Self {
        self.meanings = meanings;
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
        let mut files = self.all_files(actor, chat).await?;
        files.retain(|file| {
            let sent = matches!(file.owner(), FileOwner::Project(_)) && file.included();
            !sent
                && match file.media().map(MediaType::kind) {
                    Some(FileKind::Text) => true,
                    Some(FileKind::Pdf | FileKind::Word) => documents,
                    _ => false,
                }
        });
        Ok(files)
    }

    /// Every file of `chat` and its project.
    pub(crate) async fn all_files(
        &self,
        actor: &Actor,
        chat: &Chat,
    ) -> DomainResult<Vec<StoredFile>> {
        let user = actor.user_id;
        let mut files = self.files.list(user, FileOwner::Chat(chat.id())).await?;
        if let Some(project) = chat.project_id() {
            files.extend(self.files.list(user, FileOwner::Project(project)).await?);
        }
        Ok(files)
    }

    /// One passage of a file, which the user opened from an answer.
    pub async fn passage(
        &self,
        actor: &Actor,
        file: FileId,
        part: u32,
    ) -> DomainResult<FilePassage> {
        let user = actor.user_id;
        let start = ReadFrom::Part(part);
        let found = self.store.read_file(user, file, start, 1).await?;
        found
            .into_iter()
            .find(|passage| passage.part == part)
            .ok_or_else(|| DomainError::not_found("Passage", format!("{file}/{part}")))
    }

    /// Reads on in a file of `chat` from the piece of `reference`, or from another page of the
    /// same file. The second value says whether the file goes on.
    pub(crate) async fn read_pages(
        &self,
        actor: &Actor,
        chat: &Chat,
        reference: &str,
        page: Option<u32>,
    ) -> DomainResult<(Vec<(StoredFile, FilePassage)>, bool)> {
        let unknown = || DomainError::validation("ref is not one a search gave.");
        let (wanted, part) = parse(reference).ok_or_else(unknown)?;
        let files = self.files(actor, chat, true).await?;
        let file = files
            .into_iter()
            .find(|file| tag(file) == wanted)
            .ok_or_else(unknown)?;
        let start = page.map_or(ReadFrom::Part(part), ReadFrom::Page);
        let mut found = self
            .store
            .read_file(actor.user_id, file.id(), start, FILE_PASSAGES + 1)
            .await?;
        if found.is_empty() {
            return Err(DomainError::validation("There is no text at that place."));
        }
        let more = found.len() > FILE_PASSAGES as usize;
        found.truncate(FILE_PASSAGES as usize);
        let found = found.into_iter().map(|passage| (file.clone(), passage));
        Ok((found.collect(), more))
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
        let meanings = self.meanings.as_ref().filter(|_| documents);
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
        let limit = meanings.map_or(FILE_PASSAGES, |_| FILE_CANDIDATES);
        let mut hits = self.store.search_files(user, &ids, query, limit).await?;
        if let Some(meanings) = meanings {
            match meanings.nearest(user, &ids, query, limit).await {
                Ok(nearest) => hits = merged(hits, nearest),
                // The words alone still answer.
                Err(error) => tracing::warn!(error = %error, "core.retrieval.meanings.failed"),
            }
            hits.truncate(FILE_PASSAGES as usize);
        }
        let passages = hits
            .into_iter()
            .filter_map(|Hit { passage, .. }| {
                let file = files.iter().find(|file| file.id() == passage.file_id)?;
                Some((file.clone(), passage))
            })
            .collect();
        Ok(Found { passages, unread })
    }

    pub(crate) async fn scope(
        &self,
        actor: &Actor,
        chat: &Chat,
    ) -> DomainResult<Option<ChatScope>> {
        Ok(self.access_of(actor, chat).await?.scope(chat))
    }

    /// Whether a search of chats could find anything.
    pub(crate) async fn may_search_chats(&self, actor: &Actor, chat: &Chat) -> DomainResult<bool> {
        Ok(self.scope(actor, chat).await?.is_some()
            || self.store.has_notes(actor.user_id, chat.id()).await?)
    }

    /// Messages of the chats that `chat` may read, and notes of those and of its own.
    pub(crate) async fn search_chats(
        &self,
        actor: &Actor,
        chat: &Chat,
        filter: &ChatFilter,
        documents: bool,
    ) -> DomainResult<(Vec<ChatPassage>, Vec<NoteEntry>)> {
        let (user, scope) = (actor.user_id, self.scope(actor, chat).await?);
        if scope.is_none() && !self.store.has_notes(user, chat.id()).await? {
            return Err(DomainError::validation(
                "This chat may not read other chats.",
            ));
        }
        let messages = async {
            match &scope {
                Some(scope) => {
                    self.store
                        .search_chats(user, chat.id(), scope, filter, CHAT_PASSAGES)
                        .await
                }
                None => Ok(Vec::new()),
            }
        };
        let search = NoteSearch {
            reader: chat.id(),
            scope: scope.as_ref(),
            filter,
        };
        let notes = self.store.search_notes(user, &search, NOTE_PASSAGES);
        let nearest = self.nearest_notes(user, &search, documents);
        let (messages, notes, nearest) = try_join3(messages, notes, nearest).await?;
        Ok((messages, taking_turns(notes, nearest)))
    }

    /// The notes that say what is asked for in other words, for users who have documents on.
    async fn nearest_notes(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
        documents: bool,
    ) -> DomainResult<Vec<NoteEntry>> {
        let (Some(meanings), Some(query), true) = (&self.meanings, &search.filter.query, documents)
        else {
            return Ok(Vec::new());
        };
        let nearest = meanings.nearest_notes(user, search, query, NOTE_PASSAGES);
        Ok(nearest.await.unwrap_or_else(|error| {
            // The words alone still answer.
            tracing::warn!(error = %error, "core.retrieval.meanings.failed");
            Vec::new()
        }))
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

/// One list of the notes found by meaning and by word, in turns: how well the two match cannot be
/// compared, so the best of each comes first.
fn taking_turns(words: Vec<NoteEntry>, nearest: Vec<NoteEntry>) -> Vec<NoteEntry> {
    let (mut words, mut nearest) = (words.into_iter(), nearest.into_iter());
    let mut notes: Vec<NoteEntry> = Vec::new();
    loop {
        let pair = [nearest.next(), words.next()];
        if pair.iter().all(Option::is_none) {
            break;
        }
        for entry in pair.into_iter().flatten() {
            if notes.iter().all(|known| known.note.id != entry.note.id) {
                notes.push(entry);
            }
        }
    }
    notes.truncate(NOTE_PASSAGES as usize);
    notes
}

/// One list, best first, from what the words and the meaning found. A question in other words
/// still shares some like "the" with many passages, so the places in the two lists say little: a
/// passage gets its share of the question's words, plus how close it is among the closest.
fn merged(words: Vec<Hit>, nearest: Vec<Hit>) -> Vec<Hit> {
    let closest = nearest.first().map_or(0.0, |hit| hit.score);
    let farthest = nearest.last().map_or(0.0, |hit| hit.score);
    let mut hits = words;
    for mut hit in nearest {
        hit.score = if closest > farthest {
            (hit.score - farthest) / (closest - farthest)
        } else {
            1.0
        };
        let place = |passage: &FilePassage| (passage.file_id, passage.part);
        let known = hits
            .iter_mut()
            .find(|other| place(&other.passage) == place(&hit.passage));
        match known {
            Some(known) => known.score += hit.score,
            None => hits.push(hit),
        }
    }
    hits.sort_by(|left, right| right.score.total_cmp(&left.score));
    hits
}

/// What a search of files gives.
pub(crate) struct Found {
    pub(crate) passages: Vec<(StoredFile, FilePassage)>,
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
