//! `RetentionRepository` on Postgres: the rules (`retention`), and the messages and threads that
//! go.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use copilot_core::shared::constants::STATISTICS_DAYS_MAX;
use copilot_core::{
    ChatId, CoveredMessages, DomainResult, Leftovers, PastUsage, Removed, Retention,
    RetentionRepository, RetentionRules, StoredChat, UserId,
};
use copilot_records::rows::{CoveredRow, RetentionRow, StoredChatRow, past_usage};
use copilot_records::values::int;
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::content::unreadable;
use crate::repositories::encryption::changeable;
use crate::repositories::store::{PgStore, failed};

const COLUMNS: &str = "r.created_at, r.updated_at, r.starts_at, r.ran_at, r.message_days, \
     r.limit_mb, r.removed_chats, r.removed_messages, r.user_id";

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

/// Whether the chat `c` has a message that no summary covers.
macro_rules! is_uncovered {
    () => {
        "EXISTS (SELECT FROM messages m WHERE m.chat_id = c.id AND m.seq > COALESCE( \
           (SELECT through.seq FROM chat_summaries s \
             JOIN messages through ON through.id = s.through_message_id \
             WHERE s.chat_id = c.id), 0))"
    };
}
/// Makes the files `f` of the chat `c` its assistant's, left out of the prompt.
macro_rules! keep_files {
    () => {
        "UPDATE files f SET persona_id = c.persona_id, chat_id = NULL, included = false \
         FROM chats c WHERE f.chat_id = c.id"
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
            "INSERT INTO retention (created_at, updated_at, starts_at, message_days, \
             limit_mb, user_id) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (user_id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             starts_at = EXCLUDED.starts_at, \
             message_days = EXCLUDED.message_days, limit_mb = EXCLUDED.limit_mb",
        )
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(row.starts_at)
        .bind(row.message_days)
        .bind(row.limit_mb)
        .bind(row.user_id)
        .execute(self.pool())
        .await
        .map_err(failed("database.retention.save.failed"))?;
        Ok(())
    }

    async fn begin(&self, now: DateTime<Utc>) -> DomainResult<()> {
        let rules = RetentionRules::usual();
        sqlx::query(concat!(
            "INSERT INTO retention (created_at, updated_at, starts_at, message_days, limit_mb, \
               user_id) \
             SELECT DISTINCT $1::timestamptz, $1::timestamptz, $1::timestamptz, $2::integer, \
               $3::integer, c.user_id FROM chats c \
             WHERE NOT EXISTS (SELECT FROM retention r WHERE r.user_id = c.user_id) AND ",
            changeable!("c"),
            " ON CONFLICT DO NOTHING"
        ))
        .bind(now)
        .bind(int(rules.message_days))
        .bind(int(rules.limit_mb))
        .execute(self.pool())
        .await
        .map_err(failed("database.retention.begin.failed"))?;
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
            "SELECT c.id, c.id = c.persona_id AS is_main, ",
            used_at!(),
            " AS used_at, c.pinned, ",
            is_open!(),
            " AS is_open, (COALESCE(m.bytes, 0) + COALESCE(t.bytes, 0))::bigint AS bytes \
             FROM chats c \
             LEFT JOIN (SELECT chat_id, sum(pg_column_size(parts) + pg_column_size(text_content) \
                 + COALESCE(pg_column_size(provider_state), 0)) AS bytes \
               FROM messages WHERE user_id = $1 GROUP BY chat_id) m ON m.chat_id = c.id \
             LEFT JOIN (SELECT chat_id, sum(pg_column_size(system) + pg_column_size(tools) \
                 + pg_column_size(files) + COALESCE(pg_column_size(summary), 0)) AS bytes \
               FROM turn_contexts WHERE user_id = $1 GROUP BY chat_id) t ON t.chat_id = c.id \
             WHERE c.user_id = $1 AND NOT c.ended"
        ))
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.retention.chats.failed"))?;
        Ok(rows.into_iter().map(StoredChat::from).collect())
    }

    async fn close_seen(
        &self,
        user: UserId,
        chat: &StoredChat,
        at: DateTime<Utc>,
    ) -> DomainResult<()> {
        let key = "database.retention.close-seen.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let closed = sqlx::query(concat!(
            "UPDATE chats c SET closed_at = $4 WHERE c.id = $1 AND c.user_id = $2 \
             AND c.closed_at IS NULL AND c.id <> c.persona_id AND NOT c.pinned AND ",
            used_at!(),
            " = $3 AND NOT ",
            is_open!()
        ))
        .bind(chat.id.uuid())
        .bind(user.uuid())
        .bind(chat.used_at)
        .bind(at)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if closed > 0 {
            sqlx::query("DELETE FROM chat_tool_approvals WHERE chat_id = $1")
                .bind(chat.id.uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        tx.commit().await.map_err(failed(key))
    }

    async fn expired(
        &self,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>> {
        let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(concat!(
            "SELECT c.user_id, c.id FROM chats c WHERE c.closed_at < $1 AND NOT c.ended AND NOT ",
            is_uncovered!(),
            " AND ",
            changeable!("c"),
            " ORDER BY c.closed_at, c.id LIMIT $2"
        ))
        .bind(before)
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.retention.expired.failed"))?;
        Ok(owned(rows))
    }

    async fn end(
        &self,
        user: UserId,
        chat: ChatId,
        before: DateTime<Utc>,
        usage: &PastUsage,
    ) -> DomainResult<bool> {
        let key = "database.retention.end.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // The row is locked before its messages are looked at, so one that is being sent is seen,
        // or waits and then finds no chat.
        let locked = sqlx::query(
            "SELECT FROM chats WHERE id = $1 AND user_id = $2 AND closed_at < $3 AND NOT ended \
             FOR UPDATE",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(before)
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        if locked.is_none() {
            return Ok(false);
        }
        let content = self.content(user, "chats", chat.uuid());
        let ended = sqlx::query(concat!(
            "UPDATE chats c SET ended = true, instructions = $2, model_id = NULL, \
             title = CASE WHEN EXISTS (SELECT FROM notes n WHERE n.chat_id = c.id \
               AND NOT n.deleted) THEN title ELSE $3 END WHERE c.id = $1 AND NOT ",
            is_uncovered!()
        ))
        .bind(chat.uuid())
        .bind(content.seal("instructions", "")?)
        .bind(content.seal("title", "")?)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if ended == 0 {
            return Ok(false);
        }
        keep_usage(self, &mut tx, user, chat, usage, key).await?;
        for sql in [
            concat!(keep_files!(), " AND c.id = $1"),
            "DELETE FROM chat_summaries WHERE chat_id = $1",
            "DELETE FROM messages WHERE chat_id = $1",
            "DELETE FROM turn_contexts WHERE chat_id = $1",
            "DELETE FROM notes WHERE chat_id = $1 AND deleted",
        ] {
            sqlx::query(sql)
                .bind(chat.uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn forget(&self, before: DateTime<Utc>) -> DomainResult<()> {
        sqlx::query(concat!(
            "DELETE FROM chats c WHERE c.ended AND c.closed_at < $1 \
             AND NOT EXISTS (SELECT FROM notes n WHERE n.chat_id = c.id) AND ",
            changeable!("c")
        ))
        .bind(before)
        .execute(self.pool())
        .await
        .map_err(failed("database.retention.forget.failed"))?;
        Ok(())
    }

    async fn covered(
        &self,
        user: UserId,
        before: DateTime<Utc>,
    ) -> DomainResult<Vec<CoveredMessages>> {
        // The notes of a closed thread go when it is opened again, so its messages stay until it ends.
        let rows: Vec<CoveredRow> = sqlx::query_as(
            "SELECT s.chat_id, question.id AS first_kept, earlier.covered \
             FROM chat_summaries s \
             JOIN chats c ON c.id = s.chat_id AND c.closed_at IS NULL \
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
        left: &Leftovers,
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
        keep_usage(self, &mut tx, user, covered.chat_id, &left.usage, key).await?;
        let files: Vec<Uuid> = left.files.iter().map(|id| id.uuid()).collect();
        sqlx::query(concat!(keep_files!(), " AND c.id = $1 AND f.id = ANY($2)"))
            .bind(covered.chat_id.uuid())
            .bind(files)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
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
            "SELECT c.user_id, c.id FROM chats c WHERE c.closed_at IS NOT NULL AND ",
            is_uncovered!(),
            " AND ",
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

/// Adds the numbers of deleted messages to those of their chat, and drops the ones nobody can ask
/// for any more.
async fn keep_usage(
    store: &PgStore,
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    chat: ChatId,
    usage: &PastUsage,
    key: &'static str,
) -> DomainResult<()> {
    let (old_answers, old_calls): (Vec<u8>, Vec<u8>) = sqlx::query_as(
        "SELECT past_answers, past_calls FROM chats WHERE id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(chat.uuid())
    .bind(user.uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(failed(key))?;
    let fields = store.content(user, "chats", chat.uuid());
    let since = store.now() - Duration::days(STATISTICS_DAYS_MAX.into());
    let merge = |column, mut new: Value, old: &[u8]| {
        let entries = new.as_array_mut().ok_or_else(unreadable)?;
        for entry in fields.open_json::<Vec<Value>>(column, old)? {
            let at = entry["at"].as_str().ok_or_else(unreadable)?;
            if at.parse::<DateTime<Utc>>().map_err(|_| unreadable())? >= since {
                entries.push(entry);
            }
        }
        fields.seal_json(column, entries)
    };
    let (answers, calls) = past_usage(usage);
    sqlx::query(
        "UPDATE chats SET past_answers = $3, past_calls = $4 WHERE id = $1 AND user_id = $2",
    )
    .bind(chat.uuid())
    .bind(user.uuid())
    .bind(merge("past_answers", answers, &old_answers)?)
    .bind(merge("past_calls", calls, &old_calls)?)
    .execute(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(())
}

fn owned(rows: Vec<(Uuid, Uuid)>) -> Vec<(UserId, ChatId)> {
    let ids = |(user, chat)| (UserId::new(user), ChatId::new(chat));
    rows.into_iter().map(ids).collect()
}
