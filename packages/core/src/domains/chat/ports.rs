//! Chat, message, and turn snapshot persistence ports.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::domains::chat::context::{ContextHash, TurnContext};
use crate::domains::chat::entities::{ApprovedTool, Chat};
use crate::domains::chat::fork::ChatFork;
use crate::domains::chat::message::{CallDecision, Message, Role};
use crate::domains::chat::summary::{Folded, HistorySummary};
use crate::shared::constants::{DEFAULT_PAGE_SIZE, MESSAGE_TURNS};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, FileId, MessageId, PersonaId, ScheduleId, UserId};

#[async_trait]
pub trait ChatRepository: Send + Sync {
    /// Most recently updated first (`updated_at DESC, id DESC`), from `query.cursor` on, at most
    /// `query.limit` chats, each with its unread and awaiting-approval flags.
    async fn list(&self, user: UserId, query: ChatQuery) -> DomainResult<Page<ChatSummary>>;
    async fn get(&self, user: UserId, id: ChatId) -> DomainResult<Option<Chat>>;
    /// With its `chat_tool_servers` and `chat_tool_approvals` rows, in one transaction.
    async fn insert(&self, chat: &Chat) -> DomainResult<()>;
    /// Adds the main thread of an assistant ([`Chat::main`]), unless it is there. On a device it
    /// gives way to the one another device already used.
    async fn insert_main(&self, chat: &Chat) -> DomainResult<()>;
    /// The forked chat with its messages, snapshot, and file copies, in one transaction, only
    /// when the user's files, the copies included, stay within `quota` bytes; `false`, with
    /// nothing stored, when they do not fit. A source file that is gone is not copied.
    async fn insert_fork(&self, fork: &ChatFork, quota: u64) -> DomainResult<bool>;
    /// Writes the chat's settings, replaces its `chat_tool_servers` rows, and adds its
    /// `chat_tool_approvals` rows, in one transaction. Approvals only grow here (only deleting a
    /// server removes them), so a chat read before another request approved a tool keeps that
    /// approval. Rows naming a server the user no longer has are skipped. `updated_at` and
    /// `last_read_at` are not written here: message writes move `updated_at`, and `mark_read`
    /// sets `last_read_at`.
    async fn update(&self, chat: &Chat) -> DomainResult<()>;
    /// Sets the title of an untitled chat (`title = ''`) and writes nothing else, so settings
    /// saved since the chat was read stay. `false` when the chat already has a title.
    async fn set_title(&self, user: UserId, id: ChatId, title: &str) -> DomainResult<bool>;
    /// Clears the chat's instructions while they still read `saved`, and writes nothing else.
    /// `false` when they changed since (nothing is written).
    async fn clear_instructions(&self, user: UserId, id: ChatId, saved: &str)
    -> DomainResult<bool>;
    /// "Approve for this chat": adds `chat_tool_approvals` rows only, skipping rows the chat
    /// already has and servers the user no longer has. Writes nothing else, so a rename, pin, or
    /// settings change saved since the chat was read stays.
    async fn approve(&self, user: UserId, chat: ChatId, tools: &[ApprovedTool])
    -> DomainResult<()>;
    /// Cascades to its messages, snapshots, attachments, and join rows; schedules created from
    /// it keep existing (`source_chat_id` becomes null). `false` when the user has no such chat.
    async fn delete(&self, user: UserId, id: ChatId) -> DomainResult<bool>;
    /// Closes the thread at `at` and ends its approvals. `false` when it is closed, is a main
    /// thread, or has an answer that runs or waits for approval.
    async fn close(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool>;
    /// Opens a closed thread again, read at `at`. The summary and the notes written since it
    /// closed go, except notes the user corrected, because the messages are there again. `false`
    /// when it is not closed.
    async fn reopen(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool>;
    /// Sets `last_read_at = at`.
    async fn mark_read(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<()>;
}

/// Every write here also sets the chat's `updated_at` to the message's `updated_at` (or the
/// repository's clock for deletes), which drives the recent list and the unread dot. Deleting
/// messages from one on (`replace_tail`, `delete_after`) deletes the notes that cover any of them.
#[async_trait]
pub trait MessageRepository: Send + Sync {
    /// The chat's messages, ordered by `seq`.
    async fn history(&self, user: UserId, chat: ChatId) -> DomainResult<Vec<Message>>;
    /// The part of them that `range` names, ordered by `seq`.
    async fn page(
        &self,
        user: UserId,
        chat: ChatId,
        range: MessageRange,
    ) -> DomainResult<MessagePage>;
    /// Inserts the message (next `seq`) and bumps the chat, in one transaction.
    async fn append(&self, user: UserId, message: &Message) -> DomainResult<()>;
    /// Writes the message's status, parts, and results; its model and connection never change
    /// after [`append`](Self::append).
    async fn update(&self, user: UserId, message: &Message) -> DomainResult<()>;
    /// Edit and resend, in one transaction: deletes `from` and every later message of the
    /// chat, and those of `orphans` the chat still owns (files only the deleted messages
    /// named), then appends `message`.
    async fn replace_tail(
        &self,
        user: UserId,
        chat: ChatId,
        from: MessageId,
        message: &Message,
        orphans: &[FileId],
    ) -> DomainResult<()>;
    /// Deletes every message of the chat after `after`, and those of `orphans` the chat still
    /// owns, in one transaction; returns how many messages.
    async fn delete_after(
        &self,
        user: UserId,
        chat: ChatId,
        after: MessageId,
        orphans: &[FileId],
    ) -> DomainResult<u64>;
    /// One guarded update, applied only while the message is `awaiting_approval`: each listed
    /// pending call becomes `approved` or `denied` and the message becomes `complete`
    /// (`Message::decided` is the reference). `false` when the message was not awaiting
    /// approval, so each decision applies once.
    async fn decide(
        &self,
        user: UserId,
        message: MessageId,
        decisions: &[CallDecision],
    ) -> DomainResult<bool>;
    /// Chats whose title or message text matches, best first.
    async fn search(&self, user: UserId, query: &str, limit: u32) -> DomainResult<Vec<SearchHit>>;
    /// System, at startup: every `streaming` message becomes `error` with the text
    /// `INTERRUPTED`, and so does a `complete` answer with tool calls that only messages of the
    /// user's role follow (the process stopped while its calls ran, before their `tool` message), so
    /// Retry answers both. Returns how many.
    async fn recover(&self, now: DateTime<Utc>) -> DomainResult<u64>;
}

#[async_trait]
pub trait TurnContextRepository: Send + Sync {
    /// Inserts the snapshot unless the chat already has one with this hash.
    async fn save(&self, user: UserId, chat: ChatId, context: &TurnContext) -> DomainResult<()>;
    async fn get(
        &self,
        user: UserId,
        chat: ChatId,
        hash: &ContextHash,
    ) -> DomainResult<Option<TurnContext>>;
}

/// The summary of a chat's earlier messages, at most one per chat.
#[async_trait]
pub trait HistorySummaryRepository: Send + Sync {
    async fn get(&self, user: UserId, chat: ChatId) -> DomainResult<Option<HistorySummary>>;

    /// Replaces the chat's summary and adds the notes, in one transaction. `false`, with nothing
    /// written, when the chat no longer has the message the summary goes up to.
    async fn save(&self, folded: &Folded) -> DomainResult<bool>;

    /// Deletes the summary, and the notes that were only kept for the next one
    /// (`NoteChanges::deleted`). `false` when the user's chat has none.
    async fn delete(&self, user: UserId, chat: ChatId) -> DomainResult<bool>;
}

/// Which chats to list; the filters combine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatQuery {
    pub persona: Option<PersonaId>,
    /// The runs of one schedule.
    pub schedule: Option<ScheduleId>,
    pub pinned: Option<bool>,
    /// Only chats created by a schedule run (`Some(true)`, the Scheduled list) or only those the
    /// user started (`Some(false)`, Recent chats), which leaves out specialists' chats too.
    pub scheduled: Option<bool>,
    /// Only the chats specialists answer tasks in (`Some(true)`, the Activity page), or all others.
    pub delegated: Option<bool>,
    /// Only main threads, or only the others.
    pub main: Option<bool>,
    /// Only closed threads, or only the others.
    pub closed: Option<bool>,
    /// Continue after this chat (the `next` of the previous page).
    pub cursor: Option<ChatCursor>,
    pub limit: u32,
}

impl Default for ChatQuery {
    fn default() -> Self {
        Self {
            persona: None,
            schedule: None,
            pinned: None,
            scheduled: None,
            delegated: None,
            main: None,
            closed: None,
            cursor: None,
            limit: DEFAULT_PAGE_SIZE,
        }
    }
}

/// A position in the chat list: the last chat of a page.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ChatCursor {
    pub updated_at: DateTime<Utc>,
    pub id: ChatId,
}

/// A part of a chat's messages. It starts with a question, so no answer is cut from its own.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MessageRange {
    /// Only messages before this one; none when the chat no longer has it.
    pub before: Option<MessageId>,
    /// From the turn of this one on. Without it, or when the chat no longer has it, the newest
    /// [`MESSAGE_TURNS`] turns.
    pub from: Option<MessageId>,
}

impl MessageRange {
    /// The part of `history`, a chat's messages ordered by `seq`: what
    /// [`MessageRepository::page`] answers.
    pub fn of(&self, mut history: Vec<Message>) -> MessagePage {
        let place = |items: &[Message], id| items.iter().position(|item| item.id() == id);
        if let Some(before) = self.before {
            history.truncate(place(&history, before).unwrap_or(0));
        }
        let mut turns = (0..history.len()).filter(|index| history[*index].role() == Role::User);
        let start = match self.from.and_then(|from| place(&history, from)) {
            Some(from) => turns.rfind(|turn| *turn <= from),
            None => turns.nth_back(MESSAGE_TURNS - 1),
        };
        let start = start.unwrap_or(0);
        MessagePage {
            items: history.split_off(start),
            earlier: start > 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MessagePage {
    pub items: Vec<Message>,
    /// The chat has messages before these.
    pub earlier: bool,
}

/// One page of a list; `next` is set when more items follow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<ChatCursor>,
}

/// A chat row of the sidebar.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatSummary {
    pub chat: Chat,
    /// Changed since the user last opened it.
    pub unread: bool,
    /// Its latest assistant message waits for a tool decision.
    pub awaiting_approval: bool,
    /// How many notes were taken from its messages.
    pub notes: u32,
}

/// A search result: a chat title match (`message_id` is `None`) or a message match.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchHit {
    pub chat_id: ChatId,
    pub chat_title: String,
    pub message_id: Option<MessageId>,
    pub snippet: String,
}
