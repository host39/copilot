//! `RetentionRepository` on Postgres: the rules (`retention`), and the chats and messages they
//! remove.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, CoveredMessages, DomainResult, FileId, Removed, Retention, RetentionRepository,
    StoredChat, UserId,
};
use copilot_records::rows::{CoveredRow, RetentionRow, StoredChatRow};
use uuid::Uuid;

use crate::repositories::chats::drop_orphans;
use crate::repositories::encryption::changeable;
use crate::repositories::store::{PgStore, failed};

const COLUMNS: &str = "r.created_at, r.updated_at, r.starts_at, r.ran_at, r.chat_days, \
     r.message_days, r.limit_mb, r.removed_chats, r.removed_messages, r.user_id";

/// When the chat `c` was last used, and whether an answer runs or waits in it.
macro_rules! used_at {
    () => {
        "GREATEST(c.updated_at, c.last_read_at)"
    };
}
macro_rules! is_open {
    () => {
        "EXISTS (SELECT FROM messages m WHERE m.chat_id = c.id \
           AND m.status IN ('streaming', 'awaiting_approval'))"
    };
}

#[async_trait]
impl RetentionRepository for PgStore {
    async fn get(&self, user: UserId) -> DomainResult<Option<Retention>> {
        let sql = format!("SELECT {COLUMNS} FROM retention r WHERE r.user_id = $1");
        let row: Option<RetentionRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.retention.get.failed"))?;
        Ok(row.map(Retention::from))
    }

    async fn save_rules(&self, retention: &Retention) -> DomainResult<()> {
        let row = RetentionRow::from(retention);
        sqlx::query(
            "INSERT INTO retention (created_at, updated_at, starts_at, chat_days, message_days, \
             limit_mb, user_id) VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (user_id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             starts_at = EXCLUDED.starts_at, chat_days = EXCLUDED.chat_days, \
             message_days = EXCLUDED.message_days, limit_mb = EXCLUDED.limit_mb",
        )
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(row.starts_at)
        .bind(row.chat_days)
        .bind(row.message_days)
        .bind(row.limit_mb)
        .bind(row.user_id)
        .execute(self.pool())
        .await
        .map_err(failed("database.retention.save.failed"))?;
        Ok(())
    }

    async fn due(
        &self,
        now: DateTime<Utc>,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<Retention>> {
        // While a device seals an account, nothing in it changes.
        let changeable = changeable!("r");
        let sql = format!(
            "SELECT {COLUMNS} FROM retention r WHERE r.starts_at <= $1 \
             AND (r.ran_at IS NULL OR r.ran_at <= $2) AND {changeable} \
             ORDER BY r.ran_at NULLS FIRST LIMIT $3"
        );
        let rows: Vec<RetentionRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(now)
            .bind(before)
            .bind(i64::from(limit))
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.retention.due.failed"))?;
        Ok(rows.into_iter().map(Retention::from).collect())
    }

    async fn claim(&self, retention: &Retention, at: DateTime<Utc>) -> DomainResult<bool> {
        let claimed = sqlx::query(concat!(
            "UPDATE retention r SET ran_at = $4, removed_chats = 0, removed_messages = 0 \
             WHERE r.user_id = $1 AND r.updated_at = $2 AND r.ran_at IS NOT DISTINCT FROM $3 \
             AND ",
            changeable!("r")
        ))
        .bind(retention.user_id.uuid())
        .bind(retention.updated_at)
        .bind(retention.ran_at)
        .bind(at)
        .execute(self.pool())
        .await
        .map_err(failed("database.retention.claim.failed"))?
        .rows_affected();
        Ok(claimed > 0)
    }

    async fn record(&self, user: UserId, at: DateTime<Utc>, removed: Removed) -> DomainResult<()> {
        let count = |count: u32| i32::try_from(count).unwrap_or(i32::MAX);
        sqlx::query(
            "UPDATE retention SET removed_chats = $3, removed_messages = $4 \
             WHERE user_id = $1 AND ran_at = $2",
        )
        .bind(user.uuid())
        .bind(at)
        .bind(count(removed.chats))
        .bind(count(removed.messages))
        .execute(self.pool())
        .await
        .map_err(failed("database.retention.record.failed"))?;
        Ok(())
    }

    async fn chats(&self, user: UserId) -> DomainResult<Vec<StoredChat>> {
        // `pg_column_size` reads the stored size without the value.
        let rows: Vec<StoredChatRow> = sqlx::query_as(concat!(
            "SELECT c.id, c.caller_chat_id, ",
            used_at!(),
            " AS used_at, c.pinned, ",
            is_open!(),
            " AS is_open, (COALESCE(m.bytes, 0) + COALESCE(t.bytes, 0) \
               + COALESCE(f.bytes, 0))::bigint AS bytes \
             FROM chats c \
             LEFT JOIN (SELECT chat_id, sum(pg_column_size(parts) + pg_column_size(text_content) \
                 + COALESCE(pg_column_size(provider_state), 0)) AS bytes \
               FROM messages WHERE user_id = $1 GROUP BY chat_id) m ON m.chat_id = c.id \
             LEFT JOIN (SELECT chat_id, sum(pg_column_size(system) + pg_column_size(tools) \
                 + pg_column_size(files) + COALESCE(pg_column_size(summary), 0)) AS bytes \
               FROM turn_contexts WHERE user_id = $1 GROUP BY chat_id) t ON t.chat_id = c.id \
             LEFT JOIN (SELECT chat_id, sum(size_bytes + COALESCE(text_bytes, 0)) AS bytes \
               FROM files WHERE user_id = $1 AND chat_id IS NOT NULL GROUP BY chat_id) f \
               ON f.chat_id = c.id \
             WHERE c.user_id = $1"
        ))
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.retention.chats.failed"))?;
        Ok(rows.into_iter().map(StoredChat::from).collect())
    }

    async fn remove_chats(&self, user: UserId, chats: &[StoredChat]) -> DomainResult<bool> {
        let key = "database.retention.remove-chats.failed";
        let ids: Vec<Uuid> = chats.iter().map(|chat| chat.id.uuid()).collect();
        let times: Vec<DateTime<Utc>> = chats.iter().map(|chat| chat.used_at).collect();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // Locked, so a message that is being sent waits and then finds no chat.
        let unchanged: Vec<Uuid> = sqlx::query_scalar(concat!(
            "SELECT c.id FROM chats c \
             JOIN unnest($2::uuid[], $3::timestamptz[]) AS seen (id, used_at) ON seen.id = c.id \
             WHERE c.user_id = $1 AND NOT c.pinned AND seen.used_at = ",
            used_at!(),
            " AND NOT ",
            is_open!(),
            " ORDER BY c.id FOR UPDATE OF c"
        ))
        .bind(user.uuid())
        .bind(&ids)
        .bind(&times)
        .fetch_all(&mut *tx)
        .await
        .map_err(failed(key))?;
        if unchanged.len() != ids.len() {
            return Ok(false);
        }
        sqlx::query("DELETE FROM chats WHERE user_id = $1 AND id = ANY($2)")
            .bind(user.uuid())
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn covered(
        &self,
        user: UserId,
        before: DateTime<Utc>,
    ) -> DomainResult<Vec<CoveredMessages>> {
        let rows: Vec<CoveredRow> = sqlx::query_as(
            "SELECT s.chat_id, question.id AS first_kept, earlier.covered \
             FROM chat_summaries s \
             JOIN messages through ON through.id = s.through_message_id \
             CROSS JOIN LATERAL (SELECT m.id, m.seq FROM messages m \
               WHERE m.chat_id = s.chat_id AND m.role = 'user' AND m.seq <= through.seq \
               AND m.created_at < $2 ORDER BY m.seq DESC LIMIT 1) question \
             CROSS JOIN LATERAL (SELECT count(*) AS covered FROM messages m \
               WHERE m.chat_id = s.chat_id AND m.seq < question.seq) earlier \
             WHERE s.user_id = $1 AND earlier.covered > 0",
        )
        .bind(user.uuid())
        .bind(before)
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.retention.covered.failed"))?;
        Ok(rows.into_iter().map(CoveredMessages::from).collect())
    }

    async fn remove_covered(
        &self,
        user: UserId,
        covered: &CoveredMessages,
        orphans: &[FileId],
    ) -> DomainResult<u32> {
        let key = "database.retention.remove-covered.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // The lock on the summary keeps it until the messages are gone.
        let start: Option<i64> = sqlx::query_scalar(
            "SELECT question.seq FROM chat_summaries s \
             JOIN messages through ON through.id = s.through_message_id \
             JOIN messages question ON question.id = $3 AND question.chat_id = s.chat_id \
             WHERE s.chat_id = $1 AND s.user_id = $2 AND question.seq <= through.seq \
             FOR UPDATE OF s",
        )
        .bind(covered.chat_id.uuid())
        .bind(user.uuid())
        .bind(covered.first_kept.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        let Some(start) = start else {
            return Ok(0);
        };
        let deleted =
            sqlx::query("DELETE FROM messages WHERE chat_id = $1 AND user_id = $2 AND seq < $3")
                .bind(covered.chat_id.uuid())
                .bind(user.uuid())
                .bind(start)
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?
                .rows_affected();
        drop_orphans(&mut tx, user, covered.chat_id, orphans, key).await?;
        tx.commit().await.map_err(failed(key))?;
        Ok(u32::try_from(deleted).unwrap_or(u32::MAX))
    }

    async fn uncovered(
        &self,
        user: UserId,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ChatId>> {
        let ids: Vec<Uuid> = sqlx::query_scalar(concat!(
            "SELECT c.id FROM chats c \
             LEFT JOIN chat_summaries s ON s.chat_id = c.id \
             LEFT JOIN messages through ON through.id = s.through_message_id \
             WHERE c.user_id = $1 AND EXISTS (SELECT FROM messages m \
               WHERE m.chat_id = c.id AND m.role = 'user' AND m.created_at < $2 \
               AND (through.seq IS NULL OR m.seq > through.seq) \
               AND EXISTS (SELECT FROM messages later WHERE later.chat_id = c.id \
                 AND later.role = 'user' AND later.seq > m.seq)) \
             AND NOT ",
            is_open!(),
            " ORDER BY c.updated_at, c.id LIMIT $3"
        ))
        .bind(user.uuid())
        .bind(before)
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.retention.uncovered.failed"))?;
        Ok(ids.into_iter().map(ChatId::new).collect())
    }
    async fn close_unused(
        &self,
        unused: DateTime<Utc>,
        answered: DateTime<Utc>,
        at: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>> {
        let key = "database.retention.close-unused.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let closed: Vec<(Uuid, Uuid)> = sqlx::query_as(concat!(
            "UPDATE chats SET closed_at = $3 WHERE id IN (SELECT c.id FROM chats c \
             WHERE c.closed_at IS NULL AND c.id <> c.persona_id AND NOT c.pinned AND ",
            used_at!(),
            " < CASE WHEN c.caller_chat_id IS NULL THEN $1 ELSE $2 END AND ",
            changeable!("c"),
            " AND NOT ",
            is_open!(),
            " ORDER BY c.updated_at LIMIT $4 FOR UPDATE OF c SKIP LOCKED) RETURNING user_id, id"
        ))
        .bind(unused)
        .bind(answered)
        .bind(at)
        .bind(i64::from(limit))
        .fetch_all(&mut *tx)
        .await
        .map_err(failed(key))?;
        let ids: Vec<Uuid> = closed.iter().map(|(_, chat)| *chat).collect();
        sqlx::query("DELETE FROM chat_tool_approvals WHERE chat_id = ANY($1)")
            .bind(ids)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(owned(closed))
    }

    async fn unfolded(&self, limit: u32) -> DomainResult<Vec<(UserId, ChatId)>> {
        let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(concat!(
            "SELECT c.user_id, c.id FROM chats c \
             LEFT JOIN chat_summaries s ON s.chat_id = c.id \
             LEFT JOIN messages through ON through.id = s.through_message_id \
             WHERE c.closed_at IS NOT NULL AND EXISTS (SELECT FROM messages m \
               WHERE m.chat_id = c.id AND (through.seq IS NULL OR m.seq > through.seq)) \
             AND ",
            changeable!("c"),
            " ORDER BY c.closed_at DESC, c.id LIMIT $1"
        ))
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.retention.unfolded.failed"))?;
        Ok(owned(rows))
    }
}

fn owned(rows: Vec<(Uuid, Uuid)>) -> Vec<(UserId, ChatId)> {
    let ids = |(user, chat)| (UserId::new(user), ChatId::new(chat));
    rows.into_iter().map(ids).collect()
}
