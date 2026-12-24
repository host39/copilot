//! In-memory `ChatRepository`, `MessageRepository`, and `TurnContextRepository`.

use std::cmp::Reverse;

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};

use crate::domains::chat::{
    ApprovedTool, CallDecision, Chat, ChatCursor, ChatFork, ChatParts, ChatQuery, ChatRepository,
    ChatSummary, ContextHash, Folded, HistorySummary, HistorySummaryRepository, INTERRUPTED,
    Message, MessagePage, MessageParts, MessageRange, MessageRepository, MessageStatus, Page, Role,
    SearchHit, TurnContext, TurnContextRepository,
};
use crate::domains::file::{FileOwner, FileRepository, StoredFile, StoredFileParts};
use crate::domains::schedule::{Schedule, ScheduleParts};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, MessageId, PersonaId, ToolServerId, UserId};
use crate::testing::file::stored_bytes;
use crate::testing::schedule::parts as schedule_parts;
use crate::testing::store::{MemoryStore, Tables, duplicate};

/// Characters of message text a search snippet shows.
const SNIPPET_CHARS: usize = 100;

#[async_trait]
impl ChatRepository for MemoryStore {
    async fn list(&self, user: UserId, query: ChatQuery) -> DomainResult<Page<ChatSummary>> {
        let tables = self.tables();
        let mut chats: Vec<&Chat> = tables
            .chats
            .values()
            .filter(|chat| chat.user_id() == user)
            .filter(|chat| query.persona.is_none_or(|id| chat.persona_id() == id))
            .filter(|chat| {
                query
                    .schedule
                    .is_none_or(|id| chat.schedule_id() == Some(id))
            })
            .filter(|chat| query.pinned.is_none_or(|pinned| chat.pinned() == pinned))
            .filter(|chat| {
                query.scheduled.is_none_or(|scheduled| match scheduled {
                    true => chat.schedule_id().is_some(),
                    false => chat.schedule_id().is_none() && chat.caller_chat_id().is_none(),
                })
            })
            .filter(|chat| {
                query
                    .delegated
                    .is_none_or(|delegated| chat.caller_chat_id().is_some() == delegated)
            })
            .filter(|chat| query.main.is_none_or(|main| chat.is_main() == main))
            .filter(|chat| {
                query
                    .closed
                    .is_none_or(|closed| chat.closed_at().is_some() == closed)
            })
            .filter(|chat| {
                query.cursor.is_none_or(|cursor| {
                    (chat.updated_at(), chat.id()) < (cursor.updated_at, cursor.id)
                })
            })
            .collect();
        chats.sort_by_key(|chat| Reverse((chat.updated_at(), chat.id())));
        let more = chats.len() > query.limit as usize;
        chats.truncate(query.limit as usize);
        let next = more.then(|| {
            let last = chats.last().expect("a full page has a last chat");
            ChatCursor {
                updated_at: last.updated_at(),
                id: last.id(),
            }
        });
        let items = chats
            .into_iter()
            .map(|chat| ChatSummary {
                chat: chat.clone(),
                unread: chat.unread(),
                awaiting_approval: tables
                    .chat_messages(chat.id())
                    .rev()
                    .find(|message| message.role() == Role::Assistant)
                    .is_some_and(|message| message.status() == MessageStatus::AwaitingApproval),
                notes: tables
                    .notes
                    .values()
                    .filter(|(note, deleted)| note.chat_id == chat.id() && !deleted)
                    .count()
                    .try_into()
                    .expect("few notes"),
            })
            .collect();
        Ok(Page { items, next })
    }

    async fn get(&self, user: UserId, id: ChatId) -> DomainResult<Option<Chat>> {
        let tables = self.tables();
        Ok(tables
            .chats
            .get(&id)
            .filter(|chat| chat.user_id() == user)
            .cloned())
    }

    async fn insert(&self, chat: &Chat) -> DomainResult<()> {
        let mut tables = self.tables();
        if tables.chats.contains_key(&chat.id()) {
            return Err(duplicate("chats"));
        }
        tables.check_chat_references(chat)?;
        tables.chats.insert(chat.id(), chat.clone());
        Ok(())
    }

    async fn insert_main(&self, chat: &Chat) -> DomainResult<()> {
        let mut tables = self.tables();
        tables.check_chat_references(chat)?;
        tables
            .chats
            .entry(chat.id())
            .or_insert_with(|| chat.clone());
        Ok(())
    }

    async fn insert_fork(&self, fork: &ChatFork, quota: u64) -> DomainResult<bool> {
        let user = fork.chat.user_id();
        let copies: Vec<(StoredFile, Bytes)> = {
            let tables = self.tables();
            fork.files
                .iter()
                .filter_map(|copy| {
                    let (file, bytes) = tables.files.get(&copy.from)?;
                    let parts = StoredFileParts {
                        id: copy.to,
                        user_id: file.user_id(),
                        owner: FileOwner::Chat(fork.chat.id()),
                        name: file.name().to_owned(),
                        media_type: file.media_type().to_owned(),
                        size_bytes: file.size_bytes(),
                        sha256: *file.sha256(),
                        token_estimate: file.token_estimate(),
                        page_count: file.page_count(),
                        included: file.included(),
                        reading: file.reading(),
                        created_at: file.created_at(),
                    };
                    Some((StoredFile::restore(parts), bytes.clone()))
                })
                .collect()
        };
        let added: u64 = copies.iter().map(|(file, _)| stored_bytes(file)).sum();
        if added > 0 && self.usage(user).await? + added > quota {
            return Ok(false);
        }
        ChatRepository::insert(self, &fork.chat).await?;
        let mut tables = self.tables();
        for message in &fork.messages {
            tables.append_message(user, message)?;
        }
        for (file, bytes) in copies {
            tables.files.insert(file.id(), (file, bytes));
        }
        if let Some(context) = &fork.context {
            let key = (fork.chat.id(), *context.hash.as_bytes());
            tables.turn_contexts.insert(key, (user, context.clone()));
        }
        tables.chats.insert(fork.chat.id(), fork.chat.clone());
        Ok(true)
    }

    async fn approve(
        &self,
        user: UserId,
        chat: ChatId,
        tools: &[ApprovedTool],
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        let tools: Vec<ApprovedTool> = tools
            .iter()
            .filter(|tool| {
                tables
                    .tool_servers
                    .get(&tool.server_id)
                    .is_some_and(|server| tables.usable_server(user, server))
            })
            .cloned()
            .collect();
        if let Some(stored) = tables
            .chats
            .get_mut(&chat)
            .filter(|stored| stored.user_id() == user)
        {
            for tool in tools {
                *stored = stored.clone().approving(tool);
            }
        }
        Ok(())
    }

    async fn set_title(&self, user: UserId, id: ChatId, title: &str) -> DomainResult<bool> {
        let mut tables = self.tables();
        let Some(stored) = tables
            .chats
            .get_mut(&id)
            .filter(|stored| stored.user_id() == user && stored.title().is_empty())
        else {
            return Ok(false);
        };
        *stored = Chat::restore(ChatParts {
            title: title.to_owned(),
            ..stored.to_parts()
        });
        Ok(true)
    }

    async fn clear_instructions(
        &self,
        user: UserId,
        id: ChatId,
        saved: &str,
    ) -> DomainResult<bool> {
        let mut tables = self.tables();
        let Some(stored) = tables
            .chats
            .get_mut(&id)
            .filter(|stored| stored.user_id() == user && stored.instructions() == saved)
        else {
            return Ok(false);
        };
        *stored = stored.clone().with_instructions("");
        Ok(true)
    }

    async fn update(&self, chat: &Chat) -> DomainResult<()> {
        let mut tables = self.tables();
        // Approvals only grow, and rows naming a server the user no longer has are skipped.
        let user = chat.user_id();
        let owned = |tables: &Tables, id: ToolServerId| {
            tables
                .tool_servers
                .get(&id)
                .is_some_and(|server| tables.usable_server(user, server))
        };
        let mut parts = chat.to_parts();
        if let Some(stored) = tables.chats.get(&chat.id()) {
            for tool in stored.approved_tools() {
                if !parts.approved_tools.contains(tool) {
                    parts.approved_tools.push(tool.clone());
                }
            }
        }
        parts
            .approved_tools
            .retain(|tool| owned(&tables, tool.server_id));
        parts
            .tool_overrides
            .retain(|row| owned(&tables, row.server_id));
        let chat = Chat::restore(parts);
        tables.check_chat_references(&chat)?;
        if let Some(stored) = tables.chats.get_mut(&chat.id())
            && stored.user_id() == user
        {
            *stored = Chat::restore(ChatParts {
                updated_at: stored.updated_at(),
                last_read_at: stored.last_read_at(),
                ..chat.to_parts()
            });
        }
        Ok(())
    }

    async fn delete(&self, user: UserId, id: ChatId) -> DomainResult<bool> {
        let mut tables = self.tables();
        let owned = tables
            .chats
            .get(&id)
            .is_some_and(|chat| chat.user_id() == user);
        if owned {
            tables.delete_chat(id);
        }
        Ok(owned)
    }

    async fn close(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool> {
        let mut tables = self.tables();
        let is_open = tables.chat_messages(id).any(|message| {
            matches!(
                message.status(),
                MessageStatus::Streaming | MessageStatus::AwaitingApproval
            )
        });
        let chat = tables.chats.get_mut(&id).filter(|chat| {
            chat.user_id() == user && !is_open && !chat.is_main() && chat.closed_at().is_none()
        });
        let Some(chat) = chat else {
            return Ok(false);
        };
        *chat = Chat::restore(ChatParts {
            closed_at: Some(at),
            approved_tools: Vec::new(),
            ..chat.to_parts()
        });
        Ok(true)
    }

    async fn reopen(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool> {
        let mut tables = self.tables();
        let chat = tables.chats.get_mut(&id);
        let Some(chat) = chat.filter(|chat| chat.user_id() == user) else {
            return Ok(false);
        };
        let Some(closed_at) = chat.closed_at() else {
            return Ok(false);
        };
        *chat = Chat::restore(ChatParts {
            closed_at: None,
            last_read_at: Some(at),
            ..chat.to_parts()
        });
        tables.notes.retain(|_, (note, _)| {
            note.chat_id != id || note.created_at < closed_at || note.corrected_at.is_some()
        });
        tables
            .chat_summaries
            .retain(|chat, summary| *chat != id || summary.created_at < closed_at);
        Ok(true)
    }

    async fn mark_read(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<()> {
        let mut tables = self.tables();
        if let Some(chat) = tables.chats.get_mut(&id)
            && chat.user_id() == user
        {
            *chat = Chat::restore(ChatParts {
                last_read_at: Some(at),
                ..chat.to_parts()
            });
        }
        Ok(())
    }
}

#[async_trait]
impl MessageRepository for MemoryStore {
    async fn history(&self, user: UserId, chat: ChatId) -> DomainResult<Vec<Message>> {
        let tables = self.tables();
        Ok(tables
            .chat_messages(chat)
            .filter(|message| message.user_id() == user)
            .cloned()
            .collect())
    }

    async fn page(
        &self,
        user: UserId,
        chat: ChatId,
        range: MessageRange,
    ) -> DomainResult<MessagePage> {
        Ok(range.of(self.history(user, chat).await?))
    }

    async fn append(&self, user: UserId, message: &Message) -> DomainResult<()> {
        let mut tables = self.tables();
        tables.append_message(user, message)
    }

    async fn update(&self, user: UserId, message: &Message) -> DomainResult<()> {
        let mut tables = self.tables();
        let found = tables
            .messages
            .values_mut()
            .find(|stored| stored.id() == message.id() && stored.user_id() == user);
        if let Some(stored) = found {
            *stored = message.clone();
            tables.touch_chat(message.chat_id(), message.updated_at());
        }
        Ok(())
    }

    async fn replace_tail(
        &self,
        user: UserId,
        chat: ChatId,
        from: MessageId,
        message: &Message,
        orphans: &[FileId],
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        if let Some(seq) = tables.seq(user, chat, from) {
            tables.drop_notes(chat, seq);
            tables
                .messages
                .retain(|stored_seq, stored| stored.chat_id() != chat || *stored_seq < seq);
            tables.drop_orphans(user, chat, orphans);
        }
        tables.append_message(user, message)
    }

    async fn delete_after(
        &self,
        user: UserId,
        chat: ChatId,
        after: MessageId,
        orphans: &[FileId],
    ) -> DomainResult<u64> {
        let now = self.now();
        let mut tables = self.tables();
        let Some(seq) = tables.seq(user, chat, after) else {
            return Ok(0);
        };
        let before = tables.messages.len();
        tables.drop_notes(chat, seq + 1);
        tables
            .messages
            .retain(|stored_seq, stored| stored.chat_id() != chat || *stored_seq <= seq);
        tables.drop_orphans(user, chat, orphans);
        let deleted = (before - tables.messages.len()) as u64;
        if deleted > 0 {
            tables.touch_chat(chat, now);
        }
        Ok(deleted)
    }

    async fn decide(
        &self,
        user: UserId,
        message: MessageId,
        decisions: &[CallDecision],
    ) -> DomainResult<bool> {
        let now = self.now();
        let mut tables = self.tables();
        let found = tables.messages.values_mut().find(|stored| {
            stored.id() == message
                && stored.user_id() == user
                && stored.status() == MessageStatus::AwaitingApproval
        });
        let Some(stored) = found else {
            return Ok(false);
        };
        *stored = stored.clone().decided(decisions, now);
        let chat = stored.chat_id();
        tables.touch_chat(chat, now);
        Ok(true)
    }

    async fn search(&self, user: UserId, query: &str, limit: u32) -> DomainResult<Vec<SearchHit>> {
        let tables = self.tables();
        let needle = query.to_lowercase();
        let mut chats: Vec<&Chat> = tables
            .chats
            .values()
            .filter(|chat| chat.user_id() == user)
            .collect();
        chats.sort_by_key(|chat| Reverse((chat.updated_at(), chat.id())));
        let mut hits = Vec::new();
        for chat in chats {
            if chat.title().to_lowercase().contains(&needle) {
                hits.push(SearchHit {
                    chat_id: chat.id(),
                    chat_title: chat.title().to_owned(),
                    message_id: None,
                    snippet: chat.title().to_owned(),
                });
            }
            for message in tables.chat_messages(chat.id()) {
                let text = message.text_content();
                if text.to_lowercase().contains(&needle) {
                    hits.push(SearchHit {
                        chat_id: chat.id(),
                        chat_title: chat.title().to_owned(),
                        message_id: Some(message.id()),
                        snippet: text.chars().take(SNIPPET_CHARS).collect(),
                    });
                }
            }
        }
        hits.truncate(limit as usize);
        Ok(hits)
    }

    async fn recover(&self, now: DateTime<Utc>) -> DomainResult<u64> {
        let mut tables = self.tables();
        let mut last = std::collections::HashMap::new();
        let answers = tables.messages.iter();
        for (seq, message) in answers.filter(|(_, item)| item.role() != Role::User) {
            last.insert(message.chat_id(), *seq);
        }
        let mut count = 0;
        for (seq, message) in tables.messages.iter_mut() {
            let stopped_round = message.status() == MessageStatus::Complete
                && message.role() == Role::Assistant
                && message.calls().next().is_some()
                && last.get(&message.chat_id()) == Some(seq);
            if message.status() == MessageStatus::Streaming || stopped_round {
                *message = Message::restore(MessageParts {
                    status: MessageStatus::Error,
                    error: Some(INTERRUPTED.to_owned()),
                    updated_at: now,
                    ..message.to_parts()
                });
                count += 1;
            }
        }
        Ok(count)
    }
}

#[async_trait]
impl TurnContextRepository for MemoryStore {
    async fn save(&self, user: UserId, chat: ChatId, context: &TurnContext) -> DomainResult<()> {
        let mut tables = self.tables();
        if !tables
            .chats
            .get(&chat)
            .is_some_and(|stored| stored.user_id() == user)
        {
            return Err(foreign_key("turn-contexts"));
        }
        tables
            .turn_contexts
            .entry((chat, *context.hash.as_bytes()))
            .or_insert_with(|| (user, context.clone()));
        Ok(())
    }

    async fn get(
        &self,
        user: UserId,
        chat: ChatId,
        hash: &ContextHash,
    ) -> DomainResult<Option<TurnContext>> {
        let tables = self.tables();
        Ok(tables
            .turn_contexts
            .get(&(chat, *hash.as_bytes()))
            .filter(|(owner, _)| *owner == user)
            .map(|(_, context)| context.clone()))
    }
}

#[async_trait]
impl HistorySummaryRepository for MemoryStore {
    /// None once the message it goes up to is gone, as the foreign key cascades.
    async fn get(&self, user: UserId, chat: ChatId) -> DomainResult<Option<HistorySummary>> {
        let tables = self.tables();
        Ok(tables
            .chat_summaries
            .get(&chat)
            .filter(|summary| {
                summary.user_id == user && tables.seq(user, chat, summary.through).is_some()
            })
            .cloned())
    }

    async fn save(&self, folded: &Folded) -> DomainResult<bool> {
        let mut tables = self.tables();
        let (user, chat) = (folded.summary.user_id, folded.summary.chat_id);
        if tables.seq(user, chat, folded.summary.through).is_none() {
            return Ok(false);
        }
        tables.chat_summaries.insert(chat, folded.summary.clone());
        tables.notes.retain(|id, (note, _)| {
            let is_replaced = folded.since.is_some_and(|since| note.starts_at >= since)
                && note.corrected_at.is_none();
            note.chat_id != chat || !(is_replaced || folded.forgotten.contains(id))
        });
        for note in &folded.notes {
            tables.notes.insert(note.id, (note.clone(), false));
        }
        Ok(true)
    }

    async fn delete(&self, user: UserId, chat: ChatId) -> DomainResult<bool> {
        let found = HistorySummaryRepository::get(self, user, chat)
            .await?
            .is_some();
        let mut tables = self.tables();
        tables.chat_summaries.remove(&chat);
        tables
            .notes
            .retain(|_, (note, deleted)| note.chat_id != chat || !*deleted);
        Ok(found)
    }
}

impl Tables {
    /// A chat's messages in `seq` order.
    pub(crate) fn chat_messages(&self, chat: ChatId) -> impl DoubleEndedIterator<Item = &Message> {
        self.messages
            .values()
            .filter(move |message| message.chat_id() == chat)
    }

    fn seq(&self, user: UserId, chat: ChatId, id: MessageId) -> Option<u64> {
        self.messages
            .iter()
            .find(|(_, message)| {
                message.id() == id && message.chat_id() == chat && message.user_id() == user
            })
            .map(|(seq, _)| *seq)
    }

    /// The next `seq`, the foreign key to the chat, and the chat's `updated_at`.
    fn append_message(&mut self, user: UserId, message: &Message) -> DomainResult<()> {
        let owned = self
            .chats
            .get(&message.chat_id())
            .is_some_and(|chat| chat.user_id() == user && message.user_id() == user);
        if !owned {
            return Err(foreign_key("messages"));
        }
        if self
            .messages
            .values()
            .any(|stored| stored.id() == message.id())
        {
            return Err(duplicate("messages"));
        }
        self.next_seq += 1;
        self.messages.insert(self.next_seq, message.clone());
        self.touch_chat(message.chat_id(), message.updated_at());
        Ok(())
    }

    /// Deletes the notes that cover a message of `chat` from `seq` on.
    fn drop_notes(&mut self, chat: ChatId, seq: u64) {
        let mut gone = self.messages.range(seq..).map(|(_, message)| message);
        let first = gone.find(|message| message.chat_id() == chat);
        if let Some(at) = first.map(Message::created_at) {
            self.notes
                .retain(|_, (note, _)| note.chat_id != chat || note.ends_at < at);
        }
    }

    /// Deletes the files of `ids` that `chat` of `user` still owns.
    fn drop_orphans(&mut self, user: UserId, chat: ChatId, ids: &[FileId]) {
        self.files.retain(|id, (file, _)| {
            !(ids.contains(id) && file.user_id() == user && file.owner() == FileOwner::Chat(chat))
        });
    }

    /// A message write moves the chat's `updated_at`.
    fn touch_chat(&mut self, id: ChatId, at: DateTime<Utc>) {
        if let Some(chat) = self.chats.get_mut(&id) {
            *chat = Chat::restore(ChatParts {
                updated_at: at,
                ..chat.to_parts()
            });
        }
    }

    /// The composite foreign keys of a chat: persona, model, schedule, and tool servers.
    fn check_chat_references(&self, chat: &Chat) -> DomainResult<()> {
        let user = chat.user_id();
        let persona_ok = self
            .personas
            .get(&chat.persona_id())
            .map_or(chat.persona_id() == PersonaId::first(user), |row| {
                row.user_id() == user
            });
        let model_ok = chat
            .model_id()
            .is_none_or(|id| self.models.contains_key(&id));
        let schedule_ok = chat.schedule_id().is_none_or(|id| {
            self.schedules
                .get(&id)
                .is_some_and(|row| row.user_id() == user)
        });
        let owned = |id| {
            self.tool_servers
                .get(id)
                .is_some_and(|server| server.user_id() == user || server.shared())
        };
        let servers_ok = chat
            .tool_overrides()
            .iter()
            .all(|row| owned(&row.server_id))
            && chat
                .approved_tools()
                .iter()
                .all(|tool| owned(&tool.server_id));
        if persona_ok && model_ok && schedule_ok && servers_ok {
            Ok(())
        } else {
            Err(foreign_key("chats"))
        }
    }

    /// Deletes a chat and what cascades with it: messages, snapshots, and attachments; its
    /// schedules lose `source_chat_id`.
    pub(crate) fn delete_chat(&mut self, id: ChatId) {
        self.chats.remove(&id);
        self.messages.retain(|_, message| message.chat_id() != id);
        self.turn_contexts.retain(|(chat, _), _| *chat != id);
        self.chat_summaries.remove(&id);
        self.notes.retain(|_, (note, _)| note.chat_id != id);
        self.files
            .retain(|_, (file, _)| file.owner() != FileOwner::Chat(id));
        for chat in self.chats.values_mut() {
            let parts = chat.to_parts();
            *chat = Chat::restore(ChatParts {
                forked_from_id: parts.forked_from_id.filter(|source| *source != id),
                caller_chat_id: parts.caller_chat_id.filter(|caller| *caller != id),
                ..parts
            });
        }
        for schedule in self.schedules.values_mut() {
            if schedule.source_chat_id() == Some(id) {
                *schedule = Schedule::restore(ScheduleParts {
                    source_chat_id: None,
                    ..schedule_parts(schedule)
                });
            }
        }
    }
}

fn foreign_key(table: &str) -> DomainError {
    DomainError::Internal {
        key: format!("testing.{table}.foreign-key"),
        source: None,
    }
}
