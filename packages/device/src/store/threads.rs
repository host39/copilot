//! What two devices did to the same thread while they did not hear of each other
//! (docs/encryption.md). Neither may lose a message that no note covers: messages go only once a
//! summary covers them, and the summary that wins may come from a device that never saw them.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use copilot_core::{ContextHash, RecordKind};
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::store::db::{Db, Fields, list, time};
use crate::store::error::{StoreError, StoreResult};
use crate::store::messages::{UNFINISHED, context_id};
use crate::store::sync::Tables;

/// How long a question or a tool's result is taken for one that is about to be answered.
const ANSWERED_WITHIN_MINUTES: i64 = 2;
/// An answer that no longer changed for so long is not being written.
const WRITTEN_WITHIN_DAYS: i64 = 1;

const SUMMARY: &str = "chat_summaries";

/// Whether the messages that a row of `notes` is on are there. The oldest go first.
const HAS_MESSAGES: &str = "EXISTS (SELECT 1 FROM messages m \
     WHERE m.chat_id = notes.chat_id AND m.created_at = notes.starts_at) \
     AND EXISTS (SELECT 1 FROM messages m \
     WHERE m.chat_id = notes.chat_id AND m.created_at = notes.ends_at)";

/// The other rows of a thread, but for approvals, which end with it.
const CHOICES: [(&str, &str); 4] = [
    ("chat_tool_servers", "tool_server_id, enabled"),
    ("chat_access", "mode"),
    ("chat_access_chats", "readable_id"),
    ("chat_memories_off", "memory_id"),
];

/// Makes the files of the chat `?1` its assistant's, left out of the prompt.
pub(super) const KEEP_FILES: &str = "UPDATE files SET chat_id = NULL, included = false, \
     persona_id = (SELECT persona_id FROM chats WHERE id = ?1) WHERE chat_id = ?1";

#[derive(Deserialize)]
struct Thread {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    last_read_at: Option<DateTime<Utc>>,
    closed_at: Option<DateTime<Utc>>,
    ended: bool,
}

impl Thread {
    /// Whether somebody used it, open, after another device had closed it.
    fn went_on(&self, closed_at: DateTime<Utc>) -> bool {
        let used_at = self.last_read_at.max(Some(self.updated_at));
        self.closed_at.is_none() && used_at > Some(closed_at)
    }
}

/// What the server has of a thread that changed here too.
pub(super) struct Theirs<'a> {
    pub(super) tables: &'a Tables,
    /// Messages and notes of it that this device never had.
    pub(super) has_messages: bool,
    pub(super) notes: HashSet<Uuid>,
    /// Notes that only the other device has replaced.
    pub(super) replaced: HashSet<Uuid>,
}

/// What becomes of a thread that two devices changed.
pub(super) struct Met {
    id: Uuid,
    /// Whose thread stays, where the later change does not say it.
    pub(super) is_theirs: Option<bool>,
    closed_at: Option<DateTime<Utc>>,
    summary: Option<Fields>,
    /// The notes that belong to a summary that is given up, and those that it had replaced.
    given_up: HashSet<Uuid>,
    kept: HashSet<Uuid>,
    /// One of them deleted the thread and began it again.
    is_cleared: bool,
    past: Fields,
}

fn row(tables: &Tables, table: &str) -> Option<Fields> {
    tables.get(table)?.first().cloned()
}

fn thread(row: &Fields) -> StoreResult<Thread> {
    Ok(serde_json::from_value(Value::Object(row.clone()))?)
}

fn written_at(summary: &Fields) -> StoreResult<DateTime<Utc>> {
    let at = summary.get("created_at").cloned().unwrap_or_default();
    Ok(serde_json::from_value(at)?)
}

/// The numbers of deleted messages that either device kept.
fn both_pasts(here: &Fields, there: &Fields) -> Fields {
    let mut past = Fields::new();
    for column in ["past_answers", "past_calls"] {
        let mut all: Vec<Value> = Vec::new();
        for entry in [there, here]
            .into_iter()
            .filter_map(|row| row.get(column)?.as_array())
            .flatten()
        {
            if !all.contains(entry) {
                all.push(entry.clone());
            }
        }
        past.insert(column.to_owned(), Value::Array(all));
    }
    past
}

/// Compares the thread here, `here`, with the server's.
pub(super) fn meet(db: &Db<'_>, id: Uuid, here: &Tables, theirs: &Theirs<'_>) -> StoreResult<Met> {
    let missing = || StoreError::Value("chats".to_owned());
    let there = theirs.tables;
    let ours_row = row(here, "chats").ok_or_else(missing)?;
    let theirs_row = row(there, "chats").ok_or_else(missing)?;
    let (ours, other) = (thread(&ours_row)?, thread(&theirs_row)?);
    let mut met = Met {
        id,
        is_theirs: None,
        closed_at: None,
        summary: None,
        given_up: HashSet::new(),
        kept: HashSet::new(),
        is_cleared: ours.created_at != other.created_at,
        past: both_pasts(&ours_row, &theirs_row),
    };
    if ours.ended || other.ended {
        met.is_theirs = Some(other.ended);
        met.closed_at = if other.ended {
            other.closed_at
        } else {
            ours.closed_at
        };
        if let Some(closed_at) = other.closed_at.filter(|_| !ours.ended)
            && (ours.went_on(closed_at) || has_unsent(db, id)?)
        {
            copy(db, id)?;
        }
        if other.ended {
            met.kept = replaced_here(db, id)?;
        }
        return Ok(met);
    }
    match (ours.closed_at, other.closed_at) {
        // It goes on as it is where it is open. What closing it left goes.
        (None, Some(at)) if ours.went_on(at) || has_unsent(db, id)? => {
            met.keep_ours(row(here, SUMMARY), theirs);
            return Ok(met);
        }
        (Some(at), None) if other.went_on(at) || theirs.has_messages => {
            met.keep_theirs(db, row(there, SUMMARY))?;
            return Ok(met);
        }
        _ => met.closed_at = ours.closed_at.max(other.closed_at),
    }
    // Without a summary the messages are read again, which loses nothing.
    if let (Some(our), Some(their)) = (row(here, SUMMARY), row(there, SUMMARY)) {
        let (our_at, their_at) = (written_at(&our)?, written_at(&their)?);
        if our_at != their_at && (their_at > our_at || !theirs.notes.is_empty()) {
            met.keep_theirs(db, Some(their))?;
        } else {
            met.keep_ours(Some(our), theirs);
        }
    }
    // What was before is not to come back.
    if met.is_cleared {
        met.keep_theirs(db, row(there, SUMMARY))?;
    }
    Ok(met)
}

fn has_unsent(db: &Db<'_>, chat: Uuid) -> StoreResult<bool> {
    Ok(!unsent(db, chat)?.is_empty())
}

/// The messages of `chat` that no server has seen.
fn unsent(db: &Db<'_>, chat: Uuid) -> StoreResult<HashSet<Uuid>> {
    let sql = "SELECT m.id FROM messages m JOIN records r ON r.kind = ?2 AND r.id = m.id \
         WHERE m.chat_id = ?1 AND r.version = 0";
    ids(db.values(sql, params![chat.to_string(), RecordKind::Message.number()])?)
}

/// The notes of `chat` that no server has seen.
fn unsent_notes(db: &Db<'_>, chat: Uuid) -> StoreResult<HashSet<Uuid>> {
    let sql = "SELECT n.id FROM notes n JOIN records r ON r.kind = ?2 AND r.id = n.id \
         WHERE n.chat_id = ?1 AND r.version = 0";
    ids(db.values(sql, params![chat.to_string(), RecordKind::Note.number()])?)
}

/// The notes of `chat` that were replaced here, which the server does not know.
fn replaced_here(db: &Db<'_>, chat: Uuid) -> StoreResult<HashSet<Uuid>> {
    let sql = "SELECT n.id FROM notes n JOIN records r ON r.kind = ?2 AND r.id = n.id \
         WHERE n.chat_id = ?1 AND n.replaced AND r.version > 0 AND r.dirty";
    ids(db.values(sql, params![chat.to_string(), RecordKind::Note.number()])?)
}

fn ids(texts: Vec<String>) -> StoreResult<HashSet<Uuid>> {
    let parse = |text: String| text.parse().map_err(|_| StoreError::Value("id".to_owned()));
    texts.into_iter().map(parse).collect()
}

impl Met {
    fn keep_ours(&mut self, summary: Option<Fields>, theirs: &Theirs<'_>) {
        self.summary = summary;
        self.given_up.clone_from(&theirs.notes);
        self.kept.clone_from(&theirs.replaced);
    }

    fn keep_theirs(&mut self, db: &Db<'_>, summary: Option<Fields>) -> StoreResult<()> {
        self.summary = summary;
        self.given_up = unsent_notes(db, self.id)?;
        self.kept = replaced_here(db, self.id)?;
        Ok(())
    }

    /// Writes what was decided over the thread that won. Nothing changes that is so already, or
    /// the devices would send it to each other forever.
    pub(super) fn settle(mut self, db: &Db<'_>) -> StoreResult<()> {
        let id = self.id.to_string();
        let given_up = if self.is_cleared {
            "DELETE FROM notes WHERE corrected_at IS NULL \
             AND id IN (SELECT value FROM json_each(?1))"
        } else {
            "UPDATE notes SET replaced = 1 WHERE corrected_at IS NULL AND NOT deleted \
             AND NOT replaced AND id IN (SELECT value FROM json_each(?1))"
        };
        db.execute(given_up, [list(&self.given_up)])?;
        let kept = "UPDATE notes SET replaced = 0 WHERE replaced \
             AND id IN (SELECT value FROM json_each(?1))";
        db.execute(kept, [list(&self.kept)])?;
        let sql = "SELECT * FROM chats WHERE id = ?1 AND NOT ended";
        let Some(stored) = db.one::<Fields>(sql, [&id])? else {
            return Ok(());
        };
        let mut row = std::mem::take(&mut self.past);
        let closed_at = self.closed_at.map(time).map_or(Value::Null, Value::String);
        row.insert("closed_at".to_owned(), closed_at);
        row.retain(|name, value| stored.get(name) != Some(value));
        if !row.is_empty() {
            let columns: Vec<String> = row.keys().cloned().collect();
            let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
            row.insert("id".to_owned(), id.clone().into());
            db.update("chats", "id", &row, &columns)?;
        }
        if self.closed_at.is_some() {
            db.execute("DELETE FROM chat_tool_approvals WHERE chat_id = ?1", [&id])?;
        }
        self.settle_summary(db, &id)?;
        Ok(())
    }

    fn settle_summary(&mut self, db: &Db<'_>, id: &str) -> StoreResult<()> {
        let sql = "SELECT * FROM chat_summaries WHERE chat_id = ?1";
        let stored = db.one::<Fields>(sql, [id])?;
        let at = |row: &Option<Fields>| row.as_ref().map(written_at).transpose();
        if at(&stored)? == at(&self.summary)? {
            return Ok(());
        }
        db.execute("DELETE FROM chat_summaries WHERE chat_id = ?1", [id])?;
        let Some(mut summary) = self.summary.take() else {
            return Ok(());
        };
        let through = summary.get("through_message_id").and_then(Value::as_str);
        let sql = "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1)";
        if db.value(sql, [through])? == Some(true) {
            summary.insert("chat_id".to_owned(), id.into());
            db.insert(SUMMARY, &summary)?;
        }
        Ok(())
    }
}

/// Gives up the summary and the notes that closing `chat` at `closed_at` left.
pub(super) fn undo_close(db: &Db<'_>, chat: &str, closed_at: DateTime<Utc>) -> StoreResult<()> {
    for sql in [
        "UPDATE notes SET replaced = 1 WHERE chat_id = ?1 AND created_at >= ?2 \
         AND corrected_at IS NULL AND NOT deleted AND NOT replaced",
        "DELETE FROM chat_summaries WHERE chat_id = ?1 AND created_at >= ?2",
    ] {
        db.execute(sql, [chat, &time(closed_at)])?;
    }
    Ok(())
}

/// Before messages of `chat` go: once the summary covers all that a replaced note is on, no other
/// note needs it any more.
pub(super) fn delete_replaced(db: &Db<'_>, chat: &str) -> StoreResult<()> {
    let sql = format!(
        "DELETE FROM notes WHERE chat_id = ?1 AND replaced AND {HAS_MESSAGES} \
         AND NOT EXISTS (SELECT 1 FROM messages last JOIN chat_summaries s ON s.chat_id = ?1 \
           JOIN messages through ON through.id = s.through_message_id \
           WHERE last.chat_id = ?1 AND last.created_at = notes.ends_at \
           AND (last.seq, last.id) > (through.seq, through.id))"
    );
    db.execute(&sql, [chat])?;
    Ok(())
}

/// One device replaced a note while another one deleted messages that it is on. It counts again.
pub(super) fn restore_replaced(db: &Db<'_>) -> StoreResult<()> {
    let sql = format!("UPDATE notes SET replaced = 0 WHERE replaced AND NOT ({HAS_MESSAGES})");
    db.execute(&sql, [])?;
    Ok(())
}

/// The chats in which an answer is being written here. What another device did to their messages
/// waits, so that a turn stays in one piece.
pub(super) fn answering(db: &Db<'_>) -> StoreResult<HashSet<Uuid>> {
    let now = Utc::now();
    let sql = format!(
        "SELECT m.chat_id FROM messages m WHERE m.updated_at > ?1 AND {UNFINISHED} UNION \
         SELECT m.chat_id FROM messages m WHERE m.created_at BETWEEN ?2 AND ?3 \
         AND m.role <> 'assistant' AND NOT EXISTS (SELECT 1 FROM messages later \
           WHERE later.chat_id = m.chat_id AND (later.seq, later.id) > (m.seq, m.id) \
           AND NOT EXISTS (SELECT 1 FROM json_each(later.parts) part \
             WHERE json_extract(part.value, '$.type') = 'report')) \
         AND NOT EXISTS (SELECT 1 FROM json_each(m.parts) part \
           WHERE json_extract(part.value, '$.type') = 'report')"
    );
    let soon = Duration::minutes(ANSWERED_WITHIN_MINUTES);
    let written = now - Duration::days(WRITTEN_WITHIN_DAYS);
    ids(db.values(&sql, [time(written), time(now - soon), time(now + soon)])?)
}

/// The messages that the summary of a chat covers, the last one also by itself.
pub(super) struct Covered {
    through: Option<String>,
    messages: HashSet<Uuid>,
}

pub(super) fn covered(db: &Db<'_>, chat: Uuid) -> StoreResult<Covered> {
    let chat = chat.to_string();
    let sql = "SELECT through_message_id FROM chat_summaries WHERE chat_id = ?1";
    let messages = "SELECT m.id FROM messages m JOIN chat_summaries s ON s.chat_id = m.chat_id \
         JOIN messages through ON through.id = s.through_message_id \
         WHERE m.chat_id = ?1 AND (m.seq, m.id) <= (through.seq, through.id)";
    Ok(Covered {
        through: db.value(sql, [&chat])?,
        messages: ids(db.values(messages, [&chat])?)?,
    })
}

/// Whoever wrote the summary of `chat` did not know every message before its end. The others go
/// behind it, so that the next summary reads them. `before` is what it covered until now.
pub(super) fn put_unread_last(db: &Db<'_>, chat: Uuid, before: &Covered) -> StoreResult<()> {
    let now = covered(db, chat)?;
    if now.through.is_none() {
        return Ok(());
    }
    let unread: HashSet<Uuid> = if now.through == before.through {
        now.messages.difference(&before.messages).copied().collect()
    } else if has_moved(db, chat)? {
        // It went by another order than the one here. Without it everything is read again.
        let sql = "DELETE FROM chat_summaries WHERE chat_id = ?1";
        db.execute(sql, [chat.to_string()])?;
        return Ok(());
    } else {
        let unsent = unsent(db, chat)?;
        if now.messages.is_disjoint(&unsent) {
            return Ok(());
        }
        unsent
    };
    let chat = chat.to_string();
    let sql = "SELECT id FROM messages WHERE chat_id = ?1 \
         AND id IN (SELECT value FROM json_each(?2)) ORDER BY seq, id";
    for id in db.values::<String>(sql, [&chat, &list(unread)])? {
        db.execute(
            "UPDATE messages SET seq = \
             (SELECT max(seq) + 1 FROM messages WHERE chat_id = ?1) WHERE id = ?2",
            [&chat, &id],
        )?;
    }
    Ok(())
}

/// Whether messages of `chat` that the server has changed here, such as their place.
fn has_moved(db: &Db<'_>, chat: Uuid) -> StoreResult<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM messages m JOIN records r ON r.kind = ?2 \
         AND r.id = m.id WHERE m.chat_id = ?1 AND r.version > 0 AND r.dirty)";
    let params = params![chat.to_string(), RecordKind::Message.number()];
    Ok(db.value(sql, params)?.unwrap_or(false))
}

/// Deletes what an ended thread still has but for its notes, and keeps its files.
pub(super) fn clear_ended(db: &Db<'_>) -> StoreResult<()> {
    let sql = "SELECT c.id FROM chats c WHERE c.ended AND ( \
         EXISTS (SELECT 1 FROM messages x WHERE x.chat_id = c.id) \
         OR EXISTS (SELECT 1 FROM turn_contexts x WHERE x.chat_id = c.id) \
         OR EXISTS (SELECT 1 FROM files x WHERE x.chat_id = c.id) \
         OR EXISTS (SELECT 1 FROM notes x WHERE x.chat_id = c.id AND x.deleted))";
    for chat in db.values::<String>(sql, [])? {
        delete_replaced(db, &chat)?;
        for sql in [
            KEEP_FILES,
            "DELETE FROM chat_summaries WHERE chat_id = ?1",
            "DELETE FROM messages WHERE chat_id = ?1",
            "DELETE FROM turn_contexts WHERE chat_id = ?1",
            "DELETE FROM notes WHERE chat_id = ?1 AND deleted",
        ] {
            db.execute(sql, [&chat])?;
        }
    }
    Ok(())
}

/// Makes an open thread of its own from one that ended on another device while the person went on
/// here. The notes stay with the one that ended.
pub(super) fn copy(db: &Db<'_>, chat: Uuid) -> StoreResult<()> {
    let (old, new) = (chat.to_string(), Uuid::now_v7());
    let sql = "SELECT * FROM chats WHERE id = ?1";
    let Some(mut row) = db.one::<Fields>(sql, [&old])? else {
        return Ok(());
    };
    row.remove("no");
    row.insert("id".to_owned(), new.to_string().into());
    row.insert("closed_at".to_owned(), Value::Null);
    row.insert("ended".to_owned(), false.into());
    for column in ["past_answers", "past_calls"] {
        row.insert(column.to_owned(), Value::Array(Vec::new()));
    }
    db.insert("chats", &row)?;
    for (table, columns) in CHOICES {
        let sql = format!(
            "INSERT INTO {table} (chat_id, {columns}) SELECT ?2, {columns} FROM {table} \
             WHERE chat_id = ?1"
        );
        db.execute(&sql, [&old, &new.to_string()])?;
    }
    let messages = copy_messages(db, &old, new)?;
    copy_contexts(db, &old, new, &messages)?;
    let sql = "SELECT * FROM chat_summaries WHERE chat_id = ?1";
    if let Some(mut summary) = db.one::<Fields>(sql, [&old])? {
        summary.insert("chat_id".to_owned(), new.to_string().into());
        rename(&mut summary, "through_message_id", &messages);
        db.insert(SUMMARY, &summary)?;
    }
    let sql = "UPDATE files SET chat_id = ?2 WHERE chat_id = ?1";
    db.execute(sql, [&old, &new.to_string()])?;
    Ok(())
}

/// The new ids by the old ones.
fn copy_messages(db: &Db<'_>, old: &str, new: Uuid) -> StoreResult<HashMap<String, String>> {
    let mut copies = HashMap::new();
    let sql = "SELECT * FROM messages WHERE chat_id = ?1 ORDER BY seq, id";
    for mut row in db.all::<Fields>(sql, [old])? {
        let id = Uuid::now_v7().to_string();
        if let Some(Value::String(from)) = row.insert("id".to_owned(), id.clone().into()) {
            copies.insert(from, id);
        }
        row.remove("no");
        row.insert("chat_id".to_owned(), new.to_string().into());
        db.insert("messages", &row)?;
    }
    Ok(copies)
}

fn copy_contexts(
    db: &Db<'_>,
    old: &str,
    new: Uuid,
    messages: &HashMap<String, String>,
) -> StoreResult<()> {
    let contexts: Vec<Fields> = db.all("SELECT * FROM turn_contexts WHERE chat_id = ?1", [old])?;
    let hashes: Vec<Vec<u8>> =
        db.values("SELECT hash FROM turn_contexts WHERE chat_id = ?1", [old])?;
    for (mut row, hash) in contexts.into_iter().zip(hashes) {
        let invalid = || StoreError::Value("hash".to_owned());
        let hash = ContextHash::restore(&hash).ok_or_else(invalid)?;
        let id = context_id(copilot_core::ChatId::new(new), &hash);
        row.insert("id".to_owned(), id.to_string().into());
        row.insert("chat_id".to_owned(), new.to_string().into());
        rename(&mut row, "window_start_id", messages);
        db.insert("turn_contexts", &row)?;
    }
    Ok(())
}

fn rename(row: &mut Fields, column: &str, names: &HashMap<String, String>) {
    let name = row.get(column).and_then(Value::as_str);
    let name = name.and_then(|name| names.get(name)).cloned();
    row.insert(column.to_owned(), name.into());
}
