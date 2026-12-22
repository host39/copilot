//! `HistorySummaryRepository` on Postgres (`chat_summaries`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainResult, HistorySummary, HistorySummaryRepository, MessageId, UserId,
};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

#[derive(sqlx::FromRow)]
struct SummaryRow {
    source_tokens: i64,
    tokens: i64,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    duration_ms: i64,
    created_at: DateTime<Utc>,
    through_message_id: Uuid,
    model: String,
    summary: String,
}

#[async_trait]
impl HistorySummaryRepository for PgStore {
    async fn get(&self, user: UserId, chat: ChatId) -> DomainResult<Option<HistorySummary>> {
        let row: Option<SummaryRow> = sqlx::query_as(
            "SELECT source_tokens, tokens, input_tokens, output_tokens, duration_ms, created_at, \
             through_message_id, model, summary FROM chat_summaries \
             WHERE chat_id = $1 AND user_id = $2",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.chat-summaries.get.failed"))?;
        Ok(row.map(|row| HistorySummary {
            chat_id: chat,
            user_id: user,
            through: MessageId::new(row.through_message_id),
            text: row.summary,
            model: row.model,
            tokens: row.tokens.unsigned_abs(),
            source_tokens: row.source_tokens.unsigned_abs(),
            input_tokens: row.input_tokens.map(i64::unsigned_abs),
            output_tokens: row.output_tokens.map(i64::unsigned_abs),
            duration_ms: row.duration_ms.unsigned_abs(),
            created_at: row.created_at,
        }))
    }

    async fn save(&self, summary: &HistorySummary) -> DomainResult<bool> {
        // Reads the message in the same statement: a summary of another chat's message, or of
        // one deleted meanwhile, is never stored.
        let done = sqlx::query(
            "INSERT INTO chat_summaries (source_tokens, tokens, input_tokens, output_tokens, \
             duration_ms, created_at, chat_id, user_id, through_message_id, model, summary) \
             SELECT $1, $2, $3, $4, $5, $6, m.chat_id, m.user_id, m.id, $10, $11 FROM messages m \
             WHERE m.chat_id = $7 AND m.user_id = $8 AND m.id = $9 FOR KEY SHARE \
             ON CONFLICT (chat_id) DO UPDATE SET source_tokens = EXCLUDED.source_tokens, \
             tokens = EXCLUDED.tokens, input_tokens = EXCLUDED.input_tokens, \
             output_tokens = EXCLUDED.output_tokens, duration_ms = EXCLUDED.duration_ms, \
             created_at = EXCLUDED.created_at, through_message_id = EXCLUDED.through_message_id, \
             model = EXCLUDED.model, summary = EXCLUDED.summary",
        )
        .bind(stored(summary.source_tokens))
        .bind(stored(summary.tokens))
        .bind(summary.input_tokens.map(stored))
        .bind(summary.output_tokens.map(stored))
        .bind(stored(summary.duration_ms))
        .bind(summary.created_at)
        .bind(summary.chat_id.uuid())
        .bind(summary.user_id.uuid())
        .bind(summary.through.uuid())
        .bind(&summary.model)
        .bind(&summary.text)
        .execute(self.pool())
        .await
        .map_err(failed("database.chat-summaries.save.failed"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn delete(&self, user: UserId, chat: ChatId) -> DomainResult<bool> {
        let done = sqlx::query("DELETE FROM chat_summaries WHERE chat_id = $1 AND user_id = $2")
            .bind(chat.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.chat-summaries.delete.failed"))?;
        Ok(done.rows_affected() > 0)
    }
}

fn stored(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}
