//! Statistics persistence port.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::domains::statistics::entities::{AnswerGroup, FullChat, ToolCalls};
use crate::shared::errors::DomainResult;
use crate::shared::ids::UserId;

/// `answers` and `tool_calls` count deleted messages too, by the numbers they left
/// ([`crate::PastUsage`]).
#[async_trait]
pub trait StatisticsRepository: Send + Sync {
    /// The ended answers since `since`, one group for each model, persona, and whether another
    /// chat asked.
    async fn answers(&self, user: UserId, since: DateTime<Utc>) -> DomainResult<Vec<AnswerGroup>>;
    /// The tools called since `since`, the ones that failed most first, at most `limit`.
    async fn tool_calls(
        &self,
        user: UserId,
        since: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ToolCalls>>;
    /// The chats whose last answer, since `since`, took at least `percent` of its model's
    /// context window, the fullest first, at most `limit`.
    async fn full_chats(
        &self,
        user: UserId,
        since: DateTime<Utc>,
        percent: u32,
        limit: u32,
    ) -> DomainResult<Vec<FullChat>>;
}
