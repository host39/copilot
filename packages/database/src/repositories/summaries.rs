//! `HistorySummaryRepository` on Postgres (`chat_summaries`).

use async_trait::async_trait;
use copilot_core::{ChatId, DomainResult, HistorySummary, HistorySummaryRepository, UserId};
use copilot_records::rows::SummaryRow;
use copilot_records::values::long;

use crate::repositories::store::{PgStore, failed};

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
        Ok(row.map(|row| row.summary(user, chat)))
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
        .bind(long(summary.source_tokens))
        .bind(long(summary.tokens))
        .bind(summary.input_tokens.map(long))
        .bind(summary.output_tokens.map(long))
        .bind(long(summary.duration_ms))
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
