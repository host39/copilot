//! Messages, the contexts of turns, and summaries of earlier messages.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    CallDecision, ChatId, ContextHash, DomainResult, FileId, Folded, HistorySummary,
    HistorySummaryRepository, INTERRUPTED, Message, MessageId, MessagePage, MessageRange,
    MessageRepository, SearchHit, TurnContext, TurnContextRepository, UserId,
};
use copilot_records::rows::{ContextRow, MessageRow, NoteRow, SummaryRow};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, fields, list, time};
use crate::store::error::StoreResult;
use crate::store::notes::save_notes;

/// Messages that are not finished: an answer that is being written, and one whose tools run, which
/// is stored as complete until their results follow (a schedule's report can come between). Another device never gets them.
pub(super) const UNFINISHED: &str = "(m.status = 'streaming' OR (m.status = 'complete' \
     AND m.role = 'assistant' AND EXISTS (SELECT 1 FROM json_each(m.parts) part \
       WHERE json_extract(part.value, '$.type') = 'tool_call') \
     AND NOT EXISTS (SELECT 1 FROM messages later WHERE later.chat_id = m.chat_id \
       AND (later.seq, later.id) > (m.seq, m.id) AND later.role <> 'user')))";

/// What a stored message has next to the entity's row.
#[derive(Serialize)]
pub(super) struct MessageFields {
    #[serde(flatten)]
    row: MessageRow,
    text_content: String,
}

impl From<&Message> for MessageFields {
    fn from(message: &Message) -> Self {
        Self {
            row: MessageRow::from(message),
            text_content: message.text_content(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct ContextFields {
    created_at: DateTime<Utc>,
    id: Uuid,
    chat_id: Uuid,
    #[serde(flatten)]
    row: ContextRow,
}

impl ContextFields {
    pub(super) fn new(chat: ChatId, context: &TurnContext, now: DateTime<Utc>) -> Self {
        Self {
            created_at: now,
            id: context_id(chat, &context.hash),
            chat_id: chat.uuid(),
            row: ContextRow::from(context),
        }
    }
}

/// Two devices that save the same context write the same record.
pub(super) fn context_id(chat: ChatId, hash: &ContextHash) -> Uuid {
    let mut digest = Sha256::new();
    digest.update(chat.uuid().as_bytes());
    digest.update(hash.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest.finalize()[..16]);
    Uuid::from_bytes(bytes)
}

/// Adds the message at the end of its chat. The place of a question is the time it was asked at,
/// and its answer follows it directly, so the turns that two devices wrote stay whole and in order.
pub(super) fn insert_message(db: &Db<'_>, message: MessageFields) -> StoreResult<()> {
    let asked = match message.row.role.as_str() {
        "user" => message.row.created_at.timestamp_micros(),
        _ => 0,
    };
    let sql = "SELECT max(COALESCE(max(seq), 0) + 1, ?2) FROM messages WHERE chat_id = ?1";
    let seq: Option<i64> = db.value(sql, params![message.row.chat_id.to_string(), asked])?;
    let mut row = fields(message)?;
    row.insert("seq".to_owned(), seq.into());
    db.insert("messages", &row)
}

pub(super) fn insert_context(db: &Db<'_>, context: ContextFields) -> StoreResult<()> {
    db.insert_new("turn_contexts", &fields(context)?)
}

/// Moves the chat to the top of the recent list.
fn touch(db: &Db<'_>, chat: &str, at: DateTime<Utc>) -> StoreResult<()> {
    let sql = "UPDATE chats SET updated_at = ?2 WHERE id = ?1";
    db.execute(sql, [chat, &time(at)])?;
    Ok(())
}

/// Deletes the messages of a chat after one of them, and it too when `including`, with the notes
/// that cover any of them. Then those of
/// `orphans` that the chat still owns: files that only deleted messages named.
fn delete_tail(
    db: &Db<'_>,
    chat: &str,
    from: MessageId,
    including: bool,
    orphans: &str,
) -> StoreResult<usize> {
    let (sign, behind) = if including { (">=", ">") } else { (">", ">=") };
    let sql = format!(
        "DELETE FROM messages WHERE chat_id = ?1 AND (seq, id) {sign} \
         (SELECT seq, id FROM messages WHERE id = ?2 AND chat_id = ?1)"
    );
    // Behind the summary may be a message that another device wrote before what is covered. No note
    // is on it.
    let gone = format!(
        "DELETE FROM notes WHERE chat_id = ?1 AND NOT EXISTS (SELECT 1 FROM chat_summaries s \
           JOIN messages through ON through.id = s.through_message_id \
           JOIN messages first ON first.id = ?2 WHERE s.chat_id = ?1 \
           AND (first.seq, first.id) {behind} (through.seq, through.id)) AND ends_at >= \
         (SELECT min(created_at) FROM messages WHERE chat_id = ?1 AND (seq, id) {sign} \
           (SELECT seq, id FROM messages WHERE id = ?2 AND chat_id = ?1))"
    );
    db.execute(&gone, [chat, &from.to_string()])?;
    let deleted = db.execute(&sql, [chat, &from.to_string()])?;
    if deleted > 0 {
        db.execute(
            "DELETE FROM files WHERE chat_id = ?1 AND id IN (SELECT value FROM json_each(?2))",
            [chat, orphans],
        )?;
    }
    Ok(deleted)
}

/// Every word of a search as FTS5 text, each as a prefix. The index splits a word further where it
/// has to, for example at a hyphen, and then looks for the pieces side by side.
fn words(query: &str) -> Vec<String> {
    let words = query.split_whitespace();
    let words = words.filter(|word| word.chars().any(char::is_alphanumeric));
    words
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
        .collect()
}

/// Finds text with any of the words.
pub(super) fn any_word(query: &str) -> Option<String> {
    let words = words(query);
    (!words.is_empty()).then(|| words.join(" OR "))
}

#[derive(Deserialize)]
struct SearchRow {
    chat_id: Uuid,
    chat_title: String,
    message_id: Option<Uuid>,
    snippet: String,
}

impl From<SearchRow> for SearchHit {
    fn from(row: SearchRow) -> Self {
        let words: Vec<&str> = row.snippet.split_whitespace().collect();
        Self {
            chat_id: ChatId::new(row.chat_id),
            chat_title: row.chat_title,
            message_id: row.message_id.map(MessageId::new),
            snippet: words.join(" "),
        }
    }
}

#[async_trait]
impl MessageRepository for Store {
    async fn history(&self, _user: UserId, chat: ChatId) -> DomainResult<Vec<Message>> {
        let rows: Vec<MessageRow> = self
            .read("device.messages.history.failed", move |db| {
                let sql = "SELECT * FROM messages WHERE chat_id = ?1 ORDER BY seq, id";
                db.all(sql, [chat.to_string()])
            })
            .await?;
        rows.into_iter().map(Message::try_from).collect()
    }

    async fn page(
        &self,
        user: UserId,
        chat: ChatId,
        range: MessageRange,
    ) -> DomainResult<MessagePage> {
        Ok(range.of(self.history(user, chat).await?))
    }

    async fn append(&self, _user: UserId, message: &Message) -> DomainResult<()> {
        let (chat, at) = (message.chat_id().to_string(), message.updated_at());
        let message = MessageFields::from(message);
        self.write("device.messages.append.failed", move |db| {
            insert_message(db, message)?;
            touch(db, &chat, at)
        })
        .await
    }

    async fn update(&self, _user: UserId, message: &Message) -> DomainResult<()> {
        let (chat, at) = (message.chat_id().to_string(), message.updated_at());
        let message = MessageFields::from(message);
        self.write("device.messages.update.failed", move |db| {
            let columns = [
                "updated_at",
                "status",
                "finish_reason",
                "context_hash",
                "parts",
                "provider_state",
                "usage",
                "details",
                "error",
                "text_content",
            ];
            if db.update("messages", "id", &fields(message)?, &columns)? {
                touch(db, &chat, at)?;
            }
            Ok(())
        })
        .await
    }

    async fn replace_tail(
        &self,
        _user: UserId,
        chat: ChatId,
        from: MessageId,
        message: &Message,
        orphans: &[FileId],
    ) -> DomainResult<()> {
        let (at, orphans) = (message.updated_at(), list(orphans));
        let message = MessageFields::from(message);
        self.write("device.messages.replace-tail.failed", move |db| {
            let chat = chat.to_string();
            delete_tail(db, &chat, from, true, &orphans)?;
            insert_message(db, message)?;
            touch(db, &chat, at)
        })
        .await
    }

    async fn delete_after(
        &self,
        _user: UserId,
        chat: ChatId,
        after: MessageId,
        orphans: &[FileId],
    ) -> DomainResult<u64> {
        let (now, orphans) = (self.clock.now(), list(orphans));
        self.write("device.messages.delete-after.failed", move |db| {
            let chat = chat.to_string();
            let deleted = delete_tail(db, &chat, after, false, &orphans)?;
            if deleted > 0 {
                touch(db, &chat, now)?;
            }
            Ok(deleted as u64)
        })
        .await
    }

    async fn decide(
        &self,
        _user: UserId,
        message: MessageId,
        decisions: &[CallDecision],
    ) -> DomainResult<bool> {
        let (now, decisions) = (self.clock.now(), decisions.to_vec());
        self.write("device.messages.decide.failed", move |db| {
            let sql = "SELECT * FROM messages WHERE id = ?1 AND status = 'awaiting_approval'";
            let Some(row) = db.one::<MessageRow>(sql, [message.to_string()])? else {
                return Ok(false);
            };
            let decided = Message::try_from(row)?.decided(&decisions, now);
            let columns = ["updated_at", "status", "parts", "text_content"];
            let row = fields(MessageFields::from(&decided))?;
            db.update("messages", "id", &row, &columns)?;
            touch(db, &decided.chat_id().to_string(), decided.updated_at())?;
            Ok(true)
        })
        .await
    }

    async fn search(&self, _user: UserId, query: &str, limit: u32) -> DomainResult<Vec<SearchHit>> {
        let words: Vec<String> = words(query).iter().map(|word| format!("{word}*")).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let query = words.join(" ");
        let rows = self
            .read("device.messages.search.failed", move |db| {
                let mut rows: Vec<SearchRow> = db.all(
                    "SELECT c.id AS chat_id, c.title AS chat_title, NULL AS message_id, \
                     c.title AS snippet FROM chat_words w JOIN chats c ON c.no = w.rowid \
                     WHERE chat_words MATCH ?1 AND NOT c.ended ORDER BY c.updated_at DESC, c.id DESC LIMIT ?2",
                    params![query, limit],
                )?;
                let left = i64::from(limit) - rows.len() as i64;
                rows.extend(db.all::<SearchRow>(
                    "SELECT c.id AS chat_id, c.title AS chat_title, m.id AS message_id, \
                     snippet(message_words, 0, '', '', '', 24) AS snippet \
                     FROM message_words w JOIN messages m ON m.no = w.rowid \
                     JOIN chats c ON c.id = m.chat_id WHERE message_words MATCH ?1 \
                     ORDER BY bm25(message_words), m.created_at DESC, m.id DESC LIMIT ?2",
                    params![query, left],
                )?);
                Ok(rows)
            })
            .await?;
        Ok(rows.into_iter().map(SearchHit::from).collect())
    }

    async fn recover(&self, now: DateTime<Utc>) -> DomainResult<u64> {
        self.write("device.messages.recover.failed", move |db| {
            let sql = format!(
                "UPDATE messages SET status = 'error', error = ?1, updated_at = ?2 \
                 WHERE no IN (SELECT m.no FROM messages m WHERE {UNFINISHED})"
            );
            Ok(db.execute(&sql, [INTERRUPTED, &time(now)])? as u64)
        })
        .await
    }
}

#[async_trait]
impl TurnContextRepository for Store {
    async fn save(&self, _user: UserId, chat: ChatId, context: &TurnContext) -> DomainResult<()> {
        let context = ContextFields::new(chat, context, self.clock.now());
        self.write("device.turn-contexts.save.failed", move |db| {
            insert_context(db, context)
        })
        .await
    }

    async fn get(
        &self,
        _user: UserId,
        chat: ChatId,
        hash: &ContextHash,
    ) -> DomainResult<Option<TurnContext>> {
        let id = context_id(chat, hash);
        let row: Option<ContextRow> = self
            .read("device.turn-contexts.get.failed", move |db| {
                db.one(
                    "SELECT * FROM turn_contexts WHERE id = ?1",
                    [id.to_string()],
                )
            })
            .await?;
        row.map(TurnContext::try_from).transpose()
    }
}

#[async_trait]
impl HistorySummaryRepository for Store {
    async fn get(&self, user: UserId, chat: ChatId) -> DomainResult<Option<HistorySummary>> {
        let row: Option<SummaryRow> = self
            .read("device.chat-summaries.get.failed", move |db| {
                let sql = "SELECT * FROM chat_summaries WHERE chat_id = ?1";
                db.one(sql, [chat.to_string()])
            })
            .await?;
        Ok(row.map(|row| row.summary(user, chat)))
    }

    async fn save(&self, folded: &Folded) -> DomainResult<bool> {
        let summary = &folded.summary;
        let (chat, row) = (summary.chat_id.to_string(), SummaryRow::from(summary));
        let notes: Vec<NoteRow> = folded.notes.iter().map(NoteRow::from).collect();
        let (since, forgotten) = (folded.since, list(&folded.forgotten));
        self.write("device.chat-summaries.save.failed", move |db| {
            // A summary of a message that was deleted meanwhile is not stored.
            let sql = "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1 AND chat_id = ?2)";
            let through = row.through_message_id.to_string();
            if db.value(sql, [&through, &chat])? != Some(true) {
                return Ok(false);
            }
            // Neither is one that began without the summary another device sent meanwhile.
            let sql = "SELECT EXISTS (SELECT 1 FROM chat_summaries WHERE chat_id = ?1)";
            if since.is_some() && db.value(sql, [&chat])? == Some(true) {
                return Ok(false);
            }
            let sql = "DELETE FROM chat_summaries WHERE chat_id = ?1";
            db.execute(sql, [&chat])?;
            let mut row = fields(row)?;
            row.insert("chat_id".to_owned(), chat.clone().into());
            db.insert("chat_summaries", &row)?;
            save_notes(db, &chat, notes, since, &forgotten)?;
            Ok(true)
        })
        .await
    }

    async fn delete(&self, _user: UserId, chat: ChatId) -> DomainResult<bool> {
        self.write("device.chat-summaries.delete.failed", move |db| {
            let chat = chat.to_string();
            db.execute("DELETE FROM notes WHERE chat_id = ?1 AND deleted", [&chat])?;
            let sql = "DELETE FROM chat_summaries WHERE chat_id = ?1";
            Ok(db.execute(sql, [&chat])? > 0)
        })
        .await
    }
}
