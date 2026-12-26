//! The summaries of long chats.

use chrono::{DateTime, Utc};
use copilot_core::{ChatId, HistorySummary, MessageId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::long;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct SummaryRow<T = String> {
    pub source_tokens: i64,
    pub tokens: i64,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub duration_ms: i64,
    pub created_at: DateTime<Utc>,
    pub through_message_id: Uuid,
    pub model: T,
    pub summary: T,
}

impl SummaryRow {
    pub fn summary(self, user: UserId, chat: ChatId) -> HistorySummary {
        HistorySummary {
            chat_id: chat,
            user_id: user,
            through: MessageId::new(self.through_message_id),
            text: self.summary,
            model: self.model,
            tokens: self.tokens.unsigned_abs(),
            source_tokens: self.source_tokens.unsigned_abs(),
            input_tokens: self.input_tokens.map(i64::unsigned_abs),
            output_tokens: self.output_tokens.map(i64::unsigned_abs),
            duration_ms: self.duration_ms.unsigned_abs(),
            created_at: self.created_at,
        }
    }
}

impl From<&HistorySummary> for SummaryRow {
    fn from(summary: &HistorySummary) -> Self {
        Self {
            source_tokens: long(summary.source_tokens),
            tokens: long(summary.tokens),
            input_tokens: summary.input_tokens.map(long),
            output_tokens: summary.output_tokens.map(long),
            duration_ms: long(summary.duration_ms),
            created_at: summary.created_at,
            through_message_id: summary.through.uuid(),
            model: summary.model.clone(),
            summary: summary.text.clone(),
        }
    }
}
