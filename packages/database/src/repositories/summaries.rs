//! `HistorySummaryRepository` on Postgres (`chat_summaries`), with the notes that are
//! written along.

use async_trait::async_trait;
use copilot_core::{
    ChatId, DomainResult, Folded, HistorySummary, HistorySummaryRepository, UserId,
};
use copilot_records::rows::SummaryRow;
use copilot_records::values::long;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

#[async_trait]
impl HistorySummaryRepository for PgStore {
    async fn get(&self, user: UserId, chat: ChatId) -> DomainResult<Option<HistorySummary>> {
        let row: Option<SummaryRow<Vec<u8>>> = sqlx::query_as(
            "SELECT source_tokens, tokens, input_tokens, output_tokens, duration_ms, created_at, \
             through_message_id, model, summary FROM chat_summaries \
             WHERE chat_id = $1 AND user_id = $2",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.chat-summaries.get.failed"))?;
        let content = self.content(user, "chat_summaries", chat.uuid());
        row.map(|row| {
            let opened = SummaryRow {
                model: content.open("model", &row.model)?,
                summary: content.open("summary", &row.summary)?,
                source_tokens: row.source_tokens,
                tokens: row.tokens,
                input_tokens: row.input_tokens,
                output_tokens: row.output_tokens,
                duration_ms: row.duration_ms,
                created_at: row.created_at,
                through_message_id: row.through_message_id,
            };
            Ok(opened.summary(user, chat))
        })
        .transpose()
    }

    async fn save(&self, folded: &Folded) -> DomainResult<bool> {
        let key = "database.chat-summaries.save.failed";
        let summary = &folded.summary;
        let content = self.content(summary.user_id, "chat_summaries", summary.chat_id.uuid());
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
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
        .bind(content.seal("model", &summary.model)?)
        .bind(content.seal("summary", &summary.text)?)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        let forgotten: Vec<Uuid> = folded.forgotten.iter().map(|id| id.uuid()).collect();
        sqlx::query(
            "DELETE FROM notes WHERE chat_id = $1 \
             AND ((starts_at >= $2 AND corrected_at IS NULL) OR (deleted AND id = ANY($3)))",
        )
        .bind(summary.chat_id.uuid())
        .bind(folded.since)
        .bind(forgotten)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        for note in &folded.notes {
            sqlx::query(
                "INSERT INTO notes (starts_at, ends_at, created_at, id, user_id, chat_id, \
                 content) VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(note.starts_at)
            .bind(note.ends_at)
            .bind(note.created_at)
            .bind(note.id.uuid())
            .bind(note.user_id.uuid())
            .bind(note.chat_id.uuid())
            .bind(&note.content)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn delete(&self, user: UserId, chat: ChatId) -> DomainResult<bool> {
        let key = "database.chat-summaries.delete.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let mut deleted = 0;
        for sql in [
            "DELETE FROM notes WHERE chat_id = $1 AND user_id = $2 AND deleted",
            "DELETE FROM chat_summaries WHERE chat_id = $1 AND user_id = $2",
        ] {
            deleted = sqlx::query(sql)
                .bind(chat.uuid())
                .bind(user.uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?
                .rows_affected();
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(deleted > 0)
    }
}
