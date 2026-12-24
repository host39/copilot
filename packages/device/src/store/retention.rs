//! What the person wants removed, and the messages and threads that go.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use copilot_core::shared::constants::STATISTICS_DAYS_MAX;
use copilot_core::{
    ChatId, CoveredMessages, DomainResult, Leftovers, PastUsage, RecordKind, Removed, Retention,
    RetentionRepository, StoredChat, UserId,
};
use copilot_records::rows::{CoveredRow, RetentionRow, StoredChatRow, past_usage};
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, Fields, fields, list, time};
use crate::store::error::StoreResult;
use crate::store::threads::{self, KEEP_FILES};

/// The chat `c`, when it was last used, and whether an answer runs or waits in it.
const CHAT: &str = "SELECT c.id, c.id = c.persona_id AS \"is_main [boolean]\", \
     max(c.updated_at, COALESCE(c.last_read_at, c.updated_at)) AS used_at, c.pinned, \
     EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id \
       AND m.status IN ('streaming', 'awaiting_approval')) AS \"is_open [boolean]\"";

/// Whether the chat `c` has a message that no summary covers.
const IS_UNCOVERED: &str = "EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id \
     AND NOT EXISTS (SELECT 1 FROM chat_summaries s \
       JOIN messages through ON through.id = s.through_message_id \
       WHERE s.chat_id = c.id AND (m.seq, m.id) <= (through.seq, through.id)))";

/// The numbers of a chat's deleted messages with `usage` added, without the ones nobody can ask for
/// any more.
fn past(
    db: &Db<'_>,
    chat: &str,
    now: DateTime<Utc>,
    (answers, calls): &(Value, Value),
) -> StoreResult<Fields> {
    let since = time(now - Duration::days(STATISTICS_DAYS_MAX.into()));
    let mut past = Fields::new();
    for (column, new) in [("past_answers", answers), ("past_calls", calls)] {
        let sql = format!(
            "SELECT (SELECT json_group_array(json(past.value)) FROM ( \
               SELECT value FROM json_each({column}) WHERE value->>'at' >= ?3 \
               UNION ALL SELECT value FROM json_each(?2)) past) FROM chats WHERE id = ?1"
        );
        let all: Option<String> = db.value(&sql, [chat, &new.to_string(), &since])?;
        let all = serde_json::from_str(all.as_deref().unwrap_or("[]"))?;
        past.insert(column.to_owned(), all);
    }
    Ok(past)
}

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
            let columns = ["updated_at", "starts_at", "message_days", "limit_mb"];
            db.upsert("retention", "user_id", &fields(row)?, &columns)
        })
        .await
    }

    async fn begin(&self, now: DateTime<Utc>) -> DomainResult<()> {
        let stored = RetentionRepository::get(self, self.user).await?;
        if stored.is_some() || !self.is_settled().await? {
            return Ok(());
        }
        // Another device may have rules already.
        self.exchange().await;
        let row = RetentionRow::from(&Retention::usual(self.user, now));
        self.write("device.retention.begin.failed", move |db| {
            if db.value::<i64>("SELECT count(*) FROM chats", [])? == Some(0) {
                return Ok(());
            }
            let user = row.user_id;
            db.insert_new("retention", &fields(row)?)?;
            // Rules the person chose elsewhere win.
            db.give_way(RecordKind::Retention, user)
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
                       FROM turn_contexts t WHERE t.chat_id = c.id) AS bytes \
                     FROM chats c WHERE NOT c.ended"
                );
                db.all(&sql, [])
            })
            .await?;
        Ok(rows.into_iter().map(StoredChat::from).collect())
    }

    async fn close_seen(
        &self,
        _user: UserId,
        chat: &StoredChat,
        at: DateTime<Utc>,
    ) -> DomainResult<()> {
        let seen = chat.clone();
        self.write("device.retention.close-seen.failed", move |db| {
            let id = seen.id.to_string();
            let sql =
                format!("{CHAT}, 0 AS bytes FROM chats c WHERE c.id = ?1 AND c.closed_at IS NULL");
            let stored: Option<StoredChatRow> = db.one(&sql, [&id])?;
            let closes = stored.map(StoredChat::from).is_some_and(|stored| {
                !stored.is_main
                    && !stored.pinned
                    && !stored.is_open
                    && stored.used_at == seen.used_at
            });
            if closes {
                let sql = "UPDATE chats SET closed_at = ?2 WHERE id = ?1";
                db.execute(sql, [&id, &time(at)])?;
                db.execute("DELETE FROM chat_tool_approvals WHERE chat_id = ?1", [&id])?;
            }
            Ok(())
        })
        .await
    }

    async fn expired(
        &self,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>> {
        if !self.is_settled().await? || self.ending(before, limit).await?.is_empty() {
            return Ok(Vec::new());
        }
        // Another device may have opened one again.
        self.exchange().await;
        self.ending(before, limit).await
    }

    async fn end(
        &self,
        _user: UserId,
        chat: ChatId,
        before: DateTime<Utc>,
        usage: &PastUsage,
    ) -> DomainResult<bool> {
        let (now, usage) = (self.clock.now(), past_usage(usage));
        let id = chat.to_string();
        let ending = self.read("device.retention.end.failed", move |db| {
            let sql = format!(
                "SELECT c.closed_at, iif(EXISTS (SELECT 1 FROM notes n WHERE n.chat_id = c.id \
                   AND NOT n.deleted AND NOT n.replaced), c.title, '') AS title FROM chats c \
                 WHERE c.id = ?1 AND c.closed_at < ?2 AND NOT c.ended AND NOT {IS_UNCOVERED}"
            );
            let Some(mut row) = db.one::<Fields>(&sql, [&id, &time(before)])? else {
                return Ok(None);
            };
            row.remove("user_id");
            row.extend(past(db, &id, now, &usage)?);
            row.insert("ended".to_owned(), true.into());
            row.insert("instructions".to_owned(), "".into());
            row.insert("model_id".to_owned(), Value::Null);
            Ok(Some(row))
        });
        let Some(ended) = ending.await? else {
            return Ok(false);
        };
        // Another device may have opened it again. Once the server has the end, none can.
        let (closed_at, record) = (
            ended.get("closed_at").cloned(),
            (RecordKind::Chat, chat.uuid()),
        );
        let is_taken = self.claim(record, move |row| {
            let is_same = row.get("closed_at") == closed_at.as_ref()
                && row.get("ended") == Some(&false.into());
            Ok(is_same.then_some(ended))
        });
        if !is_taken.await? {
            return Ok(false);
        }
        self.write("device.retention.end.failed", move |db| {
            // Opened again here while the server was asked.
            let sql = "SELECT id FROM chats WHERE id = ?1 AND closed_at IS NULL";
            if db.value::<String>(sql, [chat.to_string()])?.is_some() {
                threads::copy(db, chat.uuid())?;
                let sql = "UPDATE chats SET closed_at = ?2 WHERE id = ?1";
                db.execute(sql, [chat.to_string(), time(before)])?;
            }
            threads::clear_ended(db)
        })
        .await?;
        Ok(true)
    }

    async fn forget(&self, before: DateTime<Utc>) -> DomainResult<()> {
        self.write("device.retention.forget.failed", move |db| {
            // The app may have been closed before a thread had gone entirely.
            threads::clear_ended(db)?;
            let sql = "DELETE FROM chats WHERE ended AND closed_at < ?1 \
                       AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.chat_id = chats.id)";
            db.execute(sql, [time(before)])?;
            Ok(())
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
                       JOIN chats c ON c.id = s.chat_id AND c.closed_at IS NULL \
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
        left: &Leftovers,
    ) -> DomainResult<u32> {
        let (chat, first) = (covered.chat_id.to_string(), covered.first_kept.to_string());
        let (files, now) = (list(&left.files), self.clock.now());
        let usage = past_usage(&left.usage);
        self.write("device.retention.remove-covered.failed", move |db| {
            threads::delete_replaced(db, &chat)?;
            let deleted = db.execute(
                "DELETE FROM messages WHERE chat_id = ?1 AND (seq, id) < \
                 (SELECT first.seq, first.id FROM chat_summaries s \
                   JOIN messages through ON through.id = s.through_message_id \
                   JOIN messages first ON first.id = ?2 AND first.chat_id = s.chat_id \
                   WHERE s.chat_id = ?1 AND (first.seq, first.id) <= (through.seq, through.id))",
                [&chat, &first],
            )?;
            if deleted > 0 {
                let sql = format!("{KEEP_FILES} AND id IN (SELECT value FROM json_each(?2))");
                db.execute(&sql, [&chat, &files])?;
                let mut past = past(db, &chat, now, &usage)?;
                past.insert("id".to_owned(), chat.into());
                db.update("chats", "id", &past, &["past_answers", "past_calls"])?;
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
        // Another device may have written the notes already.
        self.exchange().await;
        let rows: Vec<IdRow> = self
            .read("device.retention.unfolded.failed", move |db| {
                let sql = format!(
                    "SELECT c.id FROM chats c WHERE c.closed_at IS NOT NULL AND {IS_UNCOVERED} \
                     ORDER BY c.closed_at DESC, c.id LIMIT ?1"
                );
                db.all(&sql, [limit])
            })
            .await?;
        let chats = rows.into_iter().map(|row| (self.user, ChatId::new(row.id)));
        Ok(chats.collect())
    }
}

impl Store {
    /// The closed threads whose time to be restored is over and that have their notes.
    pub(super) async fn ending(
        &self,
        before: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<(UserId, ChatId)>> {
        let rows: Vec<IdRow> = self
            .read("device.retention.expired.failed", move |db| {
                let sql = format!(
                    "SELECT c.id FROM chats c WHERE c.closed_at < ?1 AND NOT c.ended \
                     AND NOT {IS_UNCOVERED} ORDER BY c.closed_at, c.id LIMIT ?2"
                );
                db.all(&sql, params![time(before), limit])
            })
            .await?;
        let chats = rows.into_iter().map(|row| (self.user, ChatId::new(row.id)));
        Ok(chats.collect())
    }
}
