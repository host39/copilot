//! Retention persistence port.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::domains::retention::entities::{
    CoveredMessages, Leftovers, Removed, Retention, StoredChat,
};
use crate::domains::statistics::PastUsage;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, UserId};

#[async_trait]
pub trait RetentionRepository: Send + Sync {
    /// `None` when the user never chose rules and no run was due yet.
    async fn get(&self, user: UserId) -> DomainResult<Option<Retention>>;
    /// Upsert on `user_id`. What the last run did is left as it is stored.
    async fn save_rules(&self, retention: &Retention) -> DomainResult<()>;
    /// System: gives everybody who has threads and no rules the usual ones, from `now` on.
    async fn begin(&self, now: DateTime<Utc>) -> DomainResult<()>;
    /// System: those whose rules have started by `now` and that did not run since `before`, the
    /// ones that waited longest first, at most `limit`.
    async fn due(
        &self,
        now: DateTime<Utc>,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<Retention>>;
    /// System: notes a run at `at` that removed nothing yet. `false` when the rules changed or
    /// another process took the run since `retention` was read.
    async fn claim(&self, retention: &Retention, at: DateTime<Utc>) -> DomainResult<bool>;
    /// System: what the run that started at `at` removed.
    async fn record(&self, user: UserId, at: DateTime<Utc>, removed: Removed) -> DomainResult<()>;
    /// Every thread of the user that is not deleted.
    async fn chats(&self, user: UserId) -> DomainResult<Vec<StoredChat>>;
    /// Closes the thread like `ChatRepository::close`, unless it was used, pinned, or opened for
    /// an answer since it was read, or is closed.
    async fn close_seen(
        &self,
        user: UserId,
        chat: &StoredChat,
        at: DateTime<Utc>,
    ) -> DomainResult<()>;
    /// System: the threads that were closed before `before` and whose messages a summary covers
    /// all, or that have none, the first closed ones first, at most `limit`.
    async fn expired(
        &self,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>>;
    /// Deletes what is left of a thread like those of `expired` but its notes and numbers. All
    /// its files become the assistant's, left out of its prompt. `false` when it was opened again
    /// or has a message no summary covers.
    ///
    /// The row of the chat stays, unseen by every `ChatRepository` method that reads: its notes
    /// need its name, its assistant, and who may read it.
    async fn end(
        &self,
        user: UserId,
        chat: ChatId,
        before: DateTime<Utc>,
        usage: &PastUsage,
    ) -> DomainResult<bool>;
    /// System: deletes ended threads that left no notes and whose numbers nobody can ask for any
    /// more: those closed before `before`.
    async fn forget(&self, before: DateTime<Utc>) -> DomainResult<()>;
    /// For each chat with a summary, what it covers up to the last question from before `before`.
    /// Chats with nothing to remove are left out.
    async fn covered(
        &self,
        user: UserId,
        before: DateTime<Utc>,
    ) -> DomainResult<Vec<CoveredMessages>>;
    /// Deletes the messages before `covered.first_kept` while a summary still covers them, keeps
    /// their numbers, and makes those of `left.files` that the chat owns the assistant's, left out
    /// of its prompt. Does not count as using the chat. Returns how many messages.
    async fn remove_covered(
        &self,
        user: UserId,
        covered: &CoveredMessages,
        left: &Leftovers,
    ) -> DomainResult<u32>;
    /// The chats of the user with a question from before `before` that no summary covers yet and
    /// that has a later one, the longest unused first, at most `limit`. Chats an answer runs or
    /// waits in are left out.
    async fn uncovered(
        &self,
        user: UserId,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ChatId>>;
    /// System: closes the threads nobody used since `unused`, and those that worked on a task of
    /// another assistant and did not since `answered`, like `ChatRepository::close`. Pinned ones,
    /// main threads, and those an answer runs or waits in stay open. At most `limit`.
    async fn close_unused(
        &self,
        unused: DateTime<Utc>,
        answered: DateTime<Utc>,
        at: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>>;
    /// System: closed threads with a message that no summary covers, the last closed ones first,
    /// at most `limit`.
    async fn unfolded(&self, limit: u32) -> DomainResult<Vec<(UserId, ChatId)>>;
}
