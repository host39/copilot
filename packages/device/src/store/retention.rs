//! What the person wants removed, and the chats and messages that go.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, CoveredMessages, DomainResult, FileId, RecordKind, Removed, Retention,
    RetentionRepository, StoredChat, UserId,
};
use copilot_records::rows::{CoveredRow, RetentionRow, StoredChatRow};
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Fields, fields, list, time};

/// The chat `c`, when it was last used, and whether an answer runs or waits in it.
const CHAT: &str = "SELECT c.id, c.caller_chat_id, \
     max(c.updated_at, COALESCE(c.last_read_at, c.updated_at)) AS used_at, c.pinned, \
     EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id \
       AND m.status IN ('streaming', 'awaiting_approval')) AS \"is_open [boolean]\"";

#[derive(Deserialize)]
struct IdRow {
    id: Uuid,
}

#[async_trait]
impl RetentionRepository for Store {
    async fn get(&self, _user: UserId) -> DomainResult<Option<Retention>> {
        let row: Option<RetentionRow> = self
            .read("device.retention.get.failed", |db| {
                db.one("SELECT * FROM retention", [])
            })
            .await?;
        Ok(row.map(Retention::from))
    }

    async fn save_rules(&self, retention: &Retention) -> DomainResult<()> {
        let row = RetentionRow::from(retention);
        self.write("device.retention.save.failed", move |db| {
            let columns = [
                "updated_at",
                "starts_at",
                "chat_days",
                "message_days",
                "limit_mb",
            ];
            db.upsert("retention", "user_id", &fields(row)?, &columns)
        })
        .await
    }

    async fn due(
        &self,
        now: DateTime<Utc>,
        before: DateTime<Utc>,
        _limit: u32,
    ) -> DomainResult<Vec<Retention>> {
        let is_due = |retention: &Retention| {
            retention.starts_at.is_some_and(|at| at <= now)
                && retention.ran_at.is_none_or(|at| at <= before)
        };
        let stored = RetentionRepository::get(self, self.user).await?;
        if !stored.as_ref().is_some_and(is_due) || !self.is_settled().await? {
            return Ok(Vec::new());
        }
        // Another device may have used a chat that looks unused here, or done the run.
        self.exchange().await;
        let stored = RetentionRepository::get(self, self.user).await?;
        Ok(stored.into_iter().filter(is_due).collect())
    }

    async fn claim(&self, retention: &Retention, at: DateTime<Utc>) -> DomainResult<bool> {
        let read = retention.clone();
        let record = (RecordKind::Retention, self.user.uuid());
        self.claim(record, move |row| {
            let mut row = row.clone();
            row.insert("user_id".to_owned(), read.user_id.to_string().into());
            let stored: RetentionRow = serde_json::from_value(Value::Object(row))?;
            let is_same = stored.updated_at == read.updated_at && stored.ran_at == read.ran_at;
            Ok(is_same.then(|| {
                Fields::from_iter([
                    ("ran_at".to_owned(), time(at).into()),
                    ("removed_chats".to_owned(), 0.into()),
                    ("removed_messages".to_owned(), 0.into()),
                ])
            }))
        })
        .await
    }

    async fn record(&self, _user: UserId, at: DateTime<Utc>, removed: Removed) -> DomainResult<()> {
        if removed == Removed::default() {
            return Ok(());
        }
        self.write("device.retention.record.failed", move |db| {
            db.execute(
                "UPDATE retention SET removed_chats = ?2, removed_messages = ?3 WHERE ran_at = ?1",
                params![time(at), removed.chats, removed.messages],
            )?;
            Ok(())
        })
        .await
    }

    async fn chats(&self, _user: UserId) -> DomainResult<Vec<StoredChat>> {
        let rows: Vec<StoredChatRow> = self
            .read("device.retention.chats.failed", |db| {
                let sql = format!(
                    "{CHAT}, \
                     (SELECT COALESCE(sum(length(m.parts) + length(m.text_content) \
                       + COALESCE(length(m.provider_state), 0)), 0) \
                       FROM messages m WHERE m.chat_id = c.id) \
                     + (SELECT COALESCE(sum(length(t.system) + length(t.tools) + length(t.files) \
                       + COALESCE(length(t.summary), 0)), 0) \
                       FROM turn_contexts t WHERE t.chat_id = c.id) \
                     + (SELECT COALESCE(sum(f.size_bytes + COALESCE(f.text_bytes, 0)), 0) \
                       FROM files f WHERE f.chat_id = c.id) AS bytes \
                     FROM chats c"
                );
                db.all(&sql, [])
            })
            .await?;
        Ok(rows.into_iter().map(StoredChat::from).collect())
    }

    async fn remove_chats(&self, _user: UserId, chats: &[StoredChat]) -> DomainResult<bool> {
        let chats = chats.to_vec();
        self.write("device.retention.remove-chats.failed", move |db| {
            let ids = list(chats.iter().map(|chat| chat.id));
            let sql = format!(
                "{CHAT}, 0 AS bytes FROM chats c WHERE c.id IN (SELECT value FROM json_each(?1))"
            );
            let stored: Vec<StoredChatRow> = db.all(&sql, [&ids])?;
            let is_unchanged = |stored: StoredChat| {
                let seen = chats.iter().find(|chat| chat.id == stored.id);
                !stored.pinned
                    && !stored.is_open
                    && seen.is_some_and(|seen| seen.used_at == stored.used_at)
            };
            let is_same = stored.len() == chats.len()
                && stored.into_iter().map(StoredChat::from).all(is_unchanged);
            if is_same {
                let sql = "DELETE FROM chats WHERE id IN (SELECT value FROM json_each(?1))";
                db.execute(sql, [&ids])?;
            }
            Ok(is_same)
        })
        .await
    }

    async fn covered(
        &self,
        _user: UserId,
        before: DateTime<Utc>,
    ) -> DomainResult<Vec<CoveredMessages>> {
        let rows: Vec<CoveredRow> = self
            .read("device.retention.covered.failed", move |db| {
                db.all(
                    "WITH questions AS (SELECT s.chat_id, (SELECT m.id FROM messages m \
                         WHERE m.chat_id = s.chat_id AND m.role = 'user' \
                         AND (m.seq, m.id) <= (through.seq, through.id) AND m.created_at < ?1 \
                         ORDER BY m.seq DESC, m.id DESC LIMIT 1) AS first_kept \
                       FROM chat_summaries s \
                       JOIN messages through ON through.id = s.through_message_id), \
                     counted AS (SELECT q.chat_id, q.first_kept, (SELECT count(*) \
                         FROM messages m WHERE m.chat_id = q.chat_id \
                         AND (m.seq, m.id) < (first.seq, first.id)) AS covered \
                       FROM questions q JOIN messages first ON first.id = q.first_kept) \
                     SELECT chat_id, first_kept, covered FROM counted WHERE covered > 0",
                    [time(before)],
                )
            })
            .await?;
        Ok(rows.into_iter().map(CoveredMessages::from).collect())
    }

    async fn remove_covered(
        &self,
        _user: UserId,
        covered: &CoveredMessages,
        orphans: &[FileId],
    ) -> DomainResult<u32> {
        let (chat, first) = (covered.chat_id.to_string(), covered.first_kept.to_string());
        let orphans = list(orphans);
        self.write("device.retention.remove-covered.failed", move |db| {
            let deleted = db.execute(
                "DELETE FROM messages WHERE chat_id = ?1 AND (seq, id) < \
                 (SELECT first.seq, first.id FROM chat_summaries s \
                   JOIN messages through ON through.id = s.through_message_id \
                   JOIN messages first ON first.id = ?2 AND first.chat_id = s.chat_id \
                   WHERE s.chat_id = ?1 AND (first.seq, first.id) <= (through.seq, through.id))",
                [&chat, &first],
            )?;
            if deleted > 0 {
                db.execute(
                    "DELETE FROM files WHERE chat_id = ?1 \
                     AND id IN (SELECT value FROM json_each(?2))",
                    [&chat, &orphans],
                )?;
            }
            Ok(u32::try_from(deleted).unwrap_or(u32::MAX))
        })
        .await
    }

    async fn uncovered(
        &self,
        _user: UserId,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ChatId>> {
        self.read("device.retention.uncovered.failed", move |db| {
            let rows: Vec<IdRow> = db.all(
                "SELECT c.id FROM chats c \
                 LEFT JOIN chat_summaries s ON s.chat_id = c.id \
                 LEFT JOIN messages through ON through.id = s.through_message_id \
                 WHERE EXISTS (SELECT 1 FROM messages m \
                   WHERE m.chat_id = c.id AND m.role = 'user' AND m.created_at < ?1 \
                   AND (through.id IS NULL OR (m.seq, m.id) > (through.seq, through.id)) \
                   AND EXISTS (SELECT 1 FROM messages later WHERE later.chat_id = c.id \
                     AND later.role = 'user' AND (later.seq, later.id) > (m.seq, m.id))) \
                 AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id \
                   AND m.status IN ('streaming', 'awaiting_approval')) \
                 ORDER BY c.updated_at, c.id LIMIT ?2",
                params![time(before), limit],
            )?;
            Ok(rows.into_iter().map(|row| ChatId::new(row.id)).collect())
        })
        .await
    }
    async fn close_unused(
        &self,
        unused: DateTime<Utc>,
        answered: DateTime<Utc>,
        at: DateTime<Utc>,
        _limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>> {
        if !self.is_settled().await? {
            return Ok(Vec::new());
        }
        // Another device may have used a thread that looks unused here.
        self.exchange().await;
        let user = self.user;
        self.write("device.retention.close-unused.failed", move |db| {
            let sql = "SELECT c.id FROM chats c WHERE c.closed_at IS NULL AND c.id <> c.persona_id \
                       AND NOT c.pinned AND NOT EXISTS (SELECT 1 FROM messages m \
                         WHERE m.chat_id = c.id AND m.status IN ('streaming', 'awaiting_approval')) \
                       AND max(c.updated_at, COALESCE(c.last_read_at, c.updated_at)) \
                         < CASE WHEN c.caller_chat_id IS NULL THEN ?1 ELSE ?2 END";
            let rows: Vec<IdRow> = db.all(sql, [time(unused), time(answered)])?;
            let ids = list(rows.iter().map(|row| ChatId::new(row.id)));
            db.execute(
                "UPDATE chats SET closed_at = ?2 WHERE id IN (SELECT value FROM json_each(?1))",
                [&ids, &time(at)],
            )?;
            db.execute(
                "DELETE FROM chat_tool_approvals \
                 WHERE chat_id IN (SELECT value FROM json_each(?1))",
                [&ids],
            )?;
            Ok(rows
                .into_iter()
                .map(|row| (user, ChatId::new(row.id)))
                .collect())
        })
        .await
    }

    async fn unfolded(&self, limit: u32) -> DomainResult<Vec<(UserId, ChatId)>> {
        if !self.is_settled().await? {
            return Ok(Vec::new());
        }
        let rows: Vec<IdRow> = self
            .read("device.retention.unfolded.failed", move |db| {
                db.all(
                    "SELECT c.id FROM chats c \
                     LEFT JOIN chat_summaries s ON s.chat_id = c.id \
                     LEFT JOIN messages through ON through.id = s.through_message_id \
                     WHERE c.closed_at IS NOT NULL AND EXISTS (SELECT 1 FROM messages m \
                       WHERE m.chat_id = c.id AND (through.id IS NULL \
                         OR (m.seq, m.id) > (through.seq, through.id))) \
                     ORDER BY c.closed_at DESC, c.id LIMIT ?1",
                    [limit],
                )
            })
            .await?;
        let chats = rows.into_iter().map(|row| (self.user, ChatId::new(row.id)));
        Ok(chats.collect())
    }
}
