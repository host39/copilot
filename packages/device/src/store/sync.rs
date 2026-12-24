//! What goes to the server and what comes from it, still in plaintext (docs/encryption.md).

use std::collections::{BTreeMap, HashMap, HashSet};

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use copilot_core::{DomainResult, FileId, Missing, PlainRecord, RecordKind, Slug};
use rusqlite::params;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, Fields, time};
use crate::store::error::{StoreError, StoreResult};
use crate::store::messages::UNFINISHED;
use crate::store::records;
use crate::store::threads::{self, Theirs};

/// The version up to which the server's changes are here.
const VERSION: &str = "version";
/// Everything the server has was here once.
const COMPLETE: &str = "complete";
/// This device turns encryption on or off.
const TASK: &str = "task";
/// The key that every record of the server was sealed with once.
const RESEALED: &str = "resealed";
/// A request holds at most this many records, and starts no other after this many bytes.
const BATCH: usize = 500;
const BATCH_BYTES: usize = 4 * 1024 * 1024;

/// The columns of a tool server that hold what signing in gave.
const SIGN_IN: [&str; 3] = [
    "oauth_tokens_sealed",
    "oauth_expires_at",
    "oauth_refreshable",
];

/// The columns of a schedule that a run writes.
const RUN: [&str; 4] = [
    "last_run_at",
    "last_status",
    "last_error",
    "consecutive_failures",
];

/// The columns that say whether and when it runs next.
const NEXT_RUN: [&str; 3] = ["enabled", "next_run_at", "disabled_reason"];

/// The table with the text of scanned pages.
const SCANS: &str = "file_scans";

/// The rows of a record by table, without the record's id.
pub type Tables = BTreeMap<String, Vec<Fields>>;

/// What is sealed for a record.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Content {
    /// Counts the changes, so that the server cannot bring an old copy back.
    #[serde(rename = "r")]
    pub rev: i64,
    #[serde(rename = "t")]
    pub changed_at: DateTime<Utc>,
    /// Nothing once it was deleted.
    #[serde(rename = "v", default, skip_serializing_if = "Option::is_none")]
    pub tables: Option<Tables>,
}

/// A record that the server does not have like this.
#[derive(Clone, Debug)]
pub struct Outgoing {
    pub base: i64,
    pub kind: RecordKind,
    pub id: Uuid,
    /// The key of the server's copy.
    pub kid: Option<String>,
    pub content: Content,
}

/// A record from the server, opened.
#[derive(Clone, Debug)]
pub struct Incoming {
    pub version: i64,
    pub kind: RecordKind,
    pub id: Uuid,
    pub kid: String,
    pub content: Content,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Standing {
    pub version: i64,
    pub complete: bool,
    /// Records to send.
    pub waiting: u64,
}

/// What only the server can do for the database of a device.
#[async_trait]
pub trait Server: Send + Sync {
    /// The opened content of a file; `None` when the server has none.
    async fn content(&self, id: FileId) -> DomainResult<Option<Bytes>>;
    /// Sends one record right away. The answer is its key and version; `None` when another device
    /// has changed it, or when the server cannot be reached.
    async fn claim(&self, record: Outgoing) -> DomainResult<Option<(String, i64)>>;
}

/// What this device has started and must end.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Task {
    /// Fetch the plaintext, from the beginning.
    Start,
    TurnOn,
    TurnOff,
}

/// A row of `records`.
struct Known {
    version: i64,
    rev: i64,
    dirty: bool,
    changed_at: DateTime<Utc>,
}

/// A row of `incoming` without its tables.
struct Staged {
    kind: RecordKind,
    id: Uuid,
    version: i64,
    rev: i64,
    changed_at: DateTime<Utc>,
    kid: Option<String>,
    deleted: bool,
}

fn state<T: DeserializeOwned>(db: &Db<'_>, name: &str) -> StoreResult<Option<T>> {
    let value: Option<String> = db.value("SELECT value FROM sync_state WHERE name = ?1", [name])?;
    Ok(value.as_deref().map(serde_json::from_str).transpose()?)
}

fn set_state(db: &Db<'_>, name: &str, value: &impl Serialize) -> StoreResult<()> {
    let sql = "INSERT INTO sync_state (name, value) VALUES (?1, ?2) \
         ON CONFLICT (name) DO UPDATE SET value = excluded.value";
    db.execute(sql, [name, &serde_json::to_string(value)?])?;
    Ok(())
}

/// Runs `work` without marking what it changes.
fn quietly<T>(db: &Db<'_>, work: impl FnOnce() -> StoreResult<T>) -> StoreResult<T> {
    db.execute("INSERT INTO quiet (id) VALUES (1)", [])?;
    let result = work()?;
    db.execute("DELETE FROM quiet", [])?;
    Ok(result)
}

fn is_live(db: &Db<'_>, kind: RecordKind, id: Uuid) -> StoreResult<bool> {
    let (table, column) = records::main(kind);
    let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE {column} = ?1)");
    Ok(db.value(&sql, [id.to_string()])?.unwrap_or(false))
}

fn delete(db: &Db<'_>, kind: RecordKind, id: Uuid) -> StoreResult<()> {
    let (table, column) = records::main(kind);
    let sql = format!("DELETE FROM {table} WHERE {column} = ?1");
    db.execute(&sql, [id.to_string()])?;
    Ok(())
}

/// The rows of a record; `None` when it was deleted.
fn tables(db: &Db<'_>, kind: RecordKind, id: Uuid) -> StoreResult<Option<Tables>> {
    let mut tables = Tables::new();
    for part in records::parts(kind) {
        let columns: Vec<String> = part
            .columns
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect();
        let sql = format!(
            "SELECT {} FROM {} WHERE {} = ?1",
            columns.join(", "),
            part.table,
            part.id
        );
        let mut rows: Vec<Fields> = db.all(&sql, [id.to_string()])?;
        for row in &mut rows {
            row.remove("user_id");
        }
        if !rows.is_empty() {
            tables.insert(part.table.to_owned(), rows);
        }
    }
    Ok(tables.contains_key(records::main(kind).0).then_some(tables))
}

fn write_tables(db: &Db<'_>, kind: RecordKind, id: Uuid, mut tables: Tables) -> StoreResult<()> {
    for (index, part) in records::parts(kind).iter().enumerate() {
        let rows = tables.remove(part.table).unwrap_or_default();
        if index > 0 {
            let sql = format!("DELETE FROM {} WHERE {} = ?1", part.table, part.id);
            db.execute(&sql, [id.to_string()])?;
        }
        for mut row in rows {
            row.insert(part.id.to_owned(), id.to_string().into());
            if index == 0 {
                // Replacing the row would delete what refers to it.
                db.upsert(part.table, part.id, &row, part.columns)?;
            } else {
                db.insert(part.table, &row)?;
            }
        }
    }
    Ok(())
}

fn pending(db: &Db<'_>, kid: &str) -> StoreResult<Vec<Outgoing>> {
    #[derive(Deserialize)]
    struct Row {
        changed_at: DateTime<Utc>,
        version: i64,
        rev: i64,
        kind: i64,
        id: Uuid,
        key_id: Option<String>,
    }
    // What the other records name comes first. Notes wait until the server has their chat, because it
    // may have a summary there that these notes do not belong to.
    let sql = format!(
        "SELECT changed_at, version, rev, kind, id, key_id FROM records r \
         WHERE (dirty OR (version > 0 AND key_id IS NOT ?1)) AND NOT (kind = {} AND EXISTS \
           (SELECT 1 FROM messages m WHERE m.id = r.id AND {UNFINISHED})) \
         AND NOT (kind = {} AND EXISTS (SELECT 1 FROM notes n \
           JOIN records chat ON chat.kind = {} AND chat.id = n.chat_id AND chat.dirty \
           WHERE n.id = r.id)) \
         ORDER BY kind, id LIMIT {BATCH}",
        RecordKind::Message.number(),
        RecordKind::Note.number(),
        RecordKind::Chat.number()
    );
    let mut bytes = 0;
    let mut batch = Vec::new();
    for row in db.all::<Row>(&sql, [kid])? {
        let kind = records::kind(row.kind).ok_or_else(|| StoreError::Value("kind".to_owned()))?;
        let tables = tables(db, kind, row.id)?;
        // The content of a file may be on the server although its record is not.
        if tables.is_none() && row.version == 0 && kind != RecordKind::File {
            db.execute(
                "DELETE FROM records WHERE kind = ?1 AND id = ?2",
                params![row.kind, row.id.to_string()],
            )?;
            continue;
        }
        bytes += serde_json::to_string(&tables)?.len();
        if bytes > BATCH_BYTES && !batch.is_empty() {
            break;
        }
        batch.push(Outgoing {
            base: row.version,
            kind,
            id: row.id,
            kid: row.key_id,
            content: Content {
                rev: row.rev,
                changed_at: row.changed_at,
                tables,
            },
        });
    }
    Ok(batch)
}

/// Remembers the versions the server gave. It gave none to a record that it has another version of.
fn sent(
    db: &Db<'_>,
    kid: &str,
    records: &[(RecordKind, Uuid, i64)],
    versions: &[Option<i64>],
) -> StoreResult<()> {
    for ((kind, id, rev), version) in records.iter().zip(versions) {
        db.execute(
            "UPDATE records SET version = ?1, key_id = ?2, dirty = rev <> ?3 \
             WHERE kind = ?4 AND id = ?5 AND ?1 IS NOT NULL",
            params![version, kid, rev, kind.number(), id.to_string()],
        )?;
    }
    // Without changes of others in between there is nothing to fetch.
    let last: i64 = state(db, VERSION)?.unwrap_or(0);
    let is_next = versions.iter().all(Option::is_some)
        && versions.iter().flatten().min() == Some(&(last + 1));
    if let Some(version) = versions.iter().flatten().max().filter(|_| is_next) {
        set_state(db, VERSION, version)?;
    }
    Ok(())
}

fn stage(
    db: &Db<'_>,
    (kind, id): (RecordKind, Uuid),
    version: i64,
    kid: Option<&str>,
    content: &Content,
) -> StoreResult<()> {
    let tables = content.tables.as_ref();
    let tables = tables.map(serde_json::to_string).transpose()?;
    db.execute(
        "INSERT INTO incoming (changed_at, version, rev, kind, id, key_id, tables) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (kind, id) DO UPDATE SET \
         changed_at = excluded.changed_at, version = excluded.version, rev = excluded.rev, \
         key_id = excluded.key_id, tables = excluded.tables",
        params![
            time(content.changed_at),
            version,
            content.rev,
            kind.number(),
            id.to_string(),
            kid,
            tables
        ],
    )?;
    Ok(())
}

fn known(db: &Db<'_>, kind: RecordKind, id: Uuid) -> StoreResult<Option<Known>> {
    #[derive(Deserialize)]
    struct Row {
        version: i64,
        rev: i64,
        dirty: bool,
        changed_at: DateTime<Utc>,
    }
    let sql = "SELECT version, rev, dirty, changed_at FROM records WHERE kind = ?1 AND id = ?2";
    let row: Option<Row> = db.one(sql, params![kind.number(), id.to_string()])?;
    Ok(row.map(|row| Known {
        version: row.version,
        rev: row.rev,
        dirty: row.dirty,
        changed_at: row.changed_at,
    }))
}

/// Whether the staged record replaces the one here. The later change does, and a deletion always.
fn wins(db: &Db<'_>, known: &Known, staged: &Staged) -> StoreResult<bool> {
    if !known.dirty {
        let is_older = staged.rev < known.rev;
        if is_older {
            tracing::warn!(kind = staged.kind.as_str(), "device.sync.record.older");
        }
        return Ok(!is_older);
    }
    Ok(staged.deleted
        || (staged.changed_at >= known.changed_at && is_live(db, staged.kind, staged.id)?))
}

/// Leaves the record as it is here and sends it as a change of the server's.
fn keep(db: &Db<'_>, known: &Known, staged: &Staged) -> StoreResult<()> {
    db.execute(
        "UPDATE records SET version = ?1, rev = ?2, dirty = 1 WHERE kind = ?3 AND id = ?4",
        params![
            staged.version,
            known.rev.max(staged.rev) + 1,
            staged.kind.number(),
            staged.id.to_string()
        ],
    )?;
    Ok(())
}

/// Two devices changed the same tool server, and both are signed in to it. A token that was
/// renewed no longer works, so the sign-in that lasts longer counts, whichever change wins.
fn later_sign_in(db: &Db<'_>, staged: &Staged) -> StoreResult<Option<Fields>> {
    if staged.kind != RecordKind::ToolServer || staged.deleted {
        return Ok(None);
    }
    let row = |tables: Option<Tables>| tables?.remove("tool_servers")?.pop();
    let here = row(tables(db, staged.kind, staged.id)?);
    let there = row(Some(staged_tables(db, staged)?));
    let (Some(here), Some(there)) = (here, there) else {
        return Ok(None);
    };
    let is_signed_in = |row: &Fields| row.get("oauth_tokens_sealed").is_some_and(|v| !v.is_null());
    let is_same = ["url", "auth_mode"]
        .iter()
        .all(|name| here.get(*name) == there.get(*name));
    if !is_same || !is_signed_in(&here) || !is_signed_in(&there) {
        return Ok(None);
    }
    let end = |row: &Fields| -> StoreResult<Option<DateTime<Utc>>> {
        let end = row.get("oauth_expires_at").cloned().unwrap_or_default();
        Ok(serde_json::from_value(end)?)
    };
    let (here_ends, there_ends) = (end(&here)?, end(&there)?);
    let mut later = match (here_ends, there_ends) {
        (Some(one), Some(other)) if one > other => here,
        (Some(one), Some(other)) if one < other => there,
        _ => return Ok(None),
    };
    later.retain(|name, _| SIGN_IN.contains(&name.as_str()));
    later.insert("id".to_owned(), staged.id.to_string().into());
    Ok(Some(later))
}

/// One device ran a schedule while another one changed it, and both count: the later settings and
/// the later run. Otherwise a change could make it run again, and a run undo a change.
fn both_changes(db: &Db<'_>, staged: &Staged) -> StoreResult<Option<Fields>> {
    #[derive(Deserialize)]
    struct Run {
        updated_at: DateTime<Utc>,
        last_run_at: Option<DateTime<Utc>>,
        last_status: Option<String>,
        next_run_at: Option<DateTime<Utc>>,
        enabled: bool,
    }
    if staged.kind != RecordKind::Schedule || staged.deleted {
        return Ok(None);
    }
    let row = |tables: Option<Tables>| tables?.remove("schedules")?.pop();
    let here = row(tables(db, staged.kind, staged.id)?);
    let there = row(Some(staged_tables(db, staged)?));
    let (Some(here), Some(there)) = (here, there) else {
        return Ok(None);
    };
    let read = |row: &Fields| serde_json::from_value::<Run>(Value::Object(row.clone()));
    let (ours, theirs) = (read(&here)?, read(&there)?);
    // How far the same run has come.
    let progress = |run: &Run| match run.last_status.as_deref() {
        Some("running") => 0,
        Some("awaiting_approval") => 1,
        _ => 2,
    };
    let pick = |is_ours: bool, columns: &[&str]| {
        let mut row = if is_ours { &here } else { &there }.clone();
        row.retain(|name, _| columns.contains(&name.as_str()));
        row
    };
    let is_ours = ours.updated_at > theirs.updated_at;
    let mut both = if is_ours { &here } else { &there }.clone();
    let is_ours = (ours.last_run_at, progress(&ours)) > (theirs.last_run_at, progress(&theirs));
    both.extend(pick(is_ours, &RUN));
    let is_same_rule = ["cron", "timezone"]
        .iter()
        .all(|name| here.get(*name) == there.get(*name));
    if is_same_rule {
        // Runs that failed too often turn a schedule off, and so does a person.
        let is_ours = match (ours.enabled, theirs.enabled) {
            (true, true) => ours.next_run_at > theirs.next_run_at,
            (ours, _) => !ours,
        };
        both.extend(pick(is_ours, &NEXT_RUN));
    }
    both.insert("id".to_owned(), staged.id.to_string().into());
    Ok(Some(both))
}

/// Two devices had pages of the same scan read. Each was paid for, so all of them count, whichever
/// change wins.
fn both_scans(db: &Db<'_>, staged: &Staged) -> StoreResult<Vec<Fields>> {
    if staged.kind != RecordKind::File || staged.deleted {
        return Ok(Vec::new());
    }
    let here = tables(db, staged.kind, staged.id)?.unwrap_or_default();
    let rows = [here, staged_tables(db, staged)?]
        .into_iter()
        .filter_map(|mut tables| tables.remove(SCANS))
        .flatten()
        .map(|mut row| {
            row.insert("file_id".to_owned(), staged.id.to_string().into());
            row
        });
    Ok(rows.collect())
}

/// Notes that the record here is the staged one.
fn accept(db: &Db<'_>, staged: &Staged) -> StoreResult<()> {
    db.execute(
        "INSERT INTO records (changed_at, version, rev, kind, id, dirty, key_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6 IS NULL, ?6) ON CONFLICT (kind, id) DO UPDATE SET \
         changed_at = excluded.changed_at, version = excluded.version, rev = excluded.rev, \
         dirty = excluded.dirty, key_id = excluded.key_id",
        params![
            time(staged.changed_at),
            staged.version,
            staged.rev,
            staged.kind.number(),
            staged.id.to_string(),
            staged.kid
        ],
    )?;
    Ok(())
}

fn unstage(db: &Db<'_>, staged: &Staged) -> StoreResult<()> {
    db.execute(
        "DELETE FROM incoming WHERE kind = ?1 AND id = ?2",
        params![staged.kind.number(), staged.id.to_string()],
    )?;
    Ok(())
}

fn staged(db: &Db<'_>) -> StoreResult<Vec<Staged>> {
    #[derive(Deserialize)]
    struct Row {
        changed_at: DateTime<Utc>,
        version: i64,
        rev: i64,
        kind: i64,
        id: Uuid,
        key_id: Option<String>,
        deleted: bool,
    }
    let sql = "SELECT changed_at, version, rev, kind, id, key_id, \
         tables IS NULL AS \"deleted [boolean]\" FROM incoming ORDER BY kind, id";
    let rows: Vec<Row> = db.all(sql, [])?;
    rows.into_iter()
        .map(|row| {
            Ok(Staged {
                kind: records::kind(row.kind)
                    .ok_or_else(|| StoreError::Value("kind".to_owned()))?,
                id: row.id,
                version: row.version,
                rev: row.rev,
                changed_at: row.changed_at,
                kid: row.key_id,
                deleted: row.deleted,
            })
        })
        .collect()
}

fn staged_tables(db: &Db<'_>, staged: &Staged) -> StoreResult<Tables> {
    let sql = "SELECT COALESCE(tables, '{}') FROM incoming WHERE kind = ?1 AND id = ?2";
    let text: Option<String> =
        db.value(sql, params![staged.kind.number(), staged.id.to_string()])?;
    Ok(serde_json::from_str(text.as_deref().unwrap_or("{}"))?)
}

/// The records that the rows of `tables` name.
fn references(kind: RecordKind, tables: &Tables) -> Vec<(RecordKind, Uuid)> {
    let mut named = Vec::new();
    for part in records::parts(kind) {
        for reference in part.references {
            let Some((target, _)) = records::target(reference.table) else {
                continue;
            };
            for row in tables.get(part.table).into_iter().flatten() {
                let id = row.get(reference.column).and_then(Value::as_str);
                named.extend(id.and_then(|id| Some((target, id.parse().ok()?))));
            }
        }
    }
    named
}

/// Leaves out the records that name one nobody has sent yet: the device that made both was
/// interrupted. They stay staged until it goes on.
fn arrived(db: &Db<'_>, mut staged: Vec<Staged>) -> StoreResult<Vec<Staged>> {
    let mut here: HashSet<_> = staged.iter().map(|item| (item.kind, item.id)).collect();
    let mut open = Vec::new();
    for item in staged.iter().filter(|item| !item.deleted) {
        for (kind, id) in references(item.kind, &staged_tables(db, item)?) {
            if known(db, kind, id)?.is_none() {
                open.push(((item.kind, item.id), (kind, id)));
            }
        }
    }
    loop {
        let before = here.len();
        for (item, named) in &open {
            if !here.contains(named) {
                here.remove(item);
            }
        }
        if here.len() == before {
            break;
        }
    }
    staged.retain(|item| here.contains(&(item.kind, item.id)));
    Ok(staged)
}

/// The chat that a message belongs to, here or on the server.
fn chat_of(db: &Db<'_>, staged: &Staged) -> StoreResult<Option<Uuid>> {
    let table = match staged.kind {
        RecordKind::Message => "messages",
        RecordKind::TurnContext => "turn_contexts",
        RecordKind::Note => "notes",
        _ => return Ok(None),
    };
    let sql = format!("SELECT chat_id FROM {table} WHERE id = ?1");
    let here: Option<String> = db.value(&sql, [staged.id.to_string()])?;
    let there = staged_tables(db, staged)?.remove(table);
    let there = there
        .as_ref()
        .and_then(|rows| rows.first()?.get("chat_id")?.as_str());
    Ok(here.as_deref().or(there).and_then(|id| id.parse().ok()))
}

/// What another device did to the messages of a chat waits while an answer is written in it here.
/// The next exchange after the answer brings it into place.
fn ready(db: &Db<'_>) -> StoreResult<Vec<Staged>> {
    let mut staged = staged(db)?;
    let is_part =
        |item: &Staged| matches!(item.kind, RecordKind::Message | RecordKind::TurnContext);
    if !staged
        .iter()
        .any(|item| is_part(item) || item.kind == RecordKind::Chat)
    {
        return Ok(staged);
    }
    let answering = threads::answering(db)?;
    if answering.is_empty() {
        return Ok(staged);
    }
    let mut waiting = HashSet::new();
    for item in &staged {
        let chat = match item.kind {
            RecordKind::Chat if is_ended(&staged_tables(db, item)?) => Some(item.id),
            _ if is_part(item) => chat_of(db, item)?,
            _ => None,
        };
        if chat.is_some_and(|chat| answering.contains(&chat)) {
            waiting.insert((item.kind, item.id));
        }
    }
    staged.retain(|item| !waiting.contains(&(item.kind, item.id)));
    Ok(staged)
}

fn is_ended(tables: &Tables) -> bool {
    let row = tables.get("chats").and_then(|rows| rows.first());
    row.and_then(|row| row.get("ended")?.as_bool()) == Some(true)
}

/// The staged messages and notes that this device never had, by chat.
fn new_parts(
    db: &Db<'_>,
    staged: &[Staged],
    kind: RecordKind,
) -> StoreResult<HashMap<Uuid, HashSet<Uuid>>> {
    let mut parts: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    for item in staged
        .iter()
        .filter(|item| item.kind == kind && !item.deleted)
    {
        if known(db, kind, item.id)?.is_none()
            && let Some(chat) = chat_of(db, item)?
        {
            parts.entry(chat).or_default().insert(item.id);
        }
    }
    Ok(parts)
}

/// The notes that count here and are replaced on the server, by chat.
fn replaced_there(db: &Db<'_>, staged: &[Staged]) -> StoreResult<HashMap<Uuid, HashSet<Uuid>>> {
    let is_replaced = |tables: &Tables| {
        let row = tables.get("notes").and_then(|rows| rows.first());
        row.and_then(|row| row.get("replaced")?.as_bool()) == Some(true)
    };
    let counts = "SELECT EXISTS (SELECT 1 FROM notes WHERE id = ?1 AND NOT replaced)";
    let mut replaced: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    for item in staged.iter().filter(|item| item.kind == RecordKind::Note) {
        if is_replaced(&staged_tables(db, item)?)
            && db.value(counts, [item.id.to_string()])? == Some(true)
            && let Some(chat) = chat_of(db, item)?
        {
            replaced.entry(chat).or_default().insert(item.id);
        }
    }
    Ok(replaced)
}

/// Brings what was staged together with what is here, after everything has arrived.
fn settle(db: &Db<'_>) -> StoreResult<()> {
    let ready = ready(db)?;
    let messages = new_parts(db, &ready, RecordKind::Message)?;
    let mut notes = new_parts(db, &ready, RecordKind::Note)?;
    let mut replaced = replaced_there(db, &ready)?;
    let mut covered = HashMap::new();
    for item in &ready {
        let chat = match item.kind {
            RecordKind::Chat => Some(item.id),
            RecordKind::Message => chat_of(db, item)?,
            _ => None,
        };
        if let Some(chat) = chat.filter(|chat| !covered.contains_key(chat)) {
            covered.insert(chat, threads::covered(db, chat)?);
        }
    }
    let mut met = Vec::new();
    let mut accepted = Vec::new();
    let mut sign_ins = Vec::new();
    let mut schedules = Vec::new();
    let mut scans = Vec::new();
    for item in ready {
        let known = known(db, item.kind, item.id)?;
        if known.as_ref().is_some_and(|known| known.dirty) {
            sign_ins.extend(later_sign_in(db, &item)?);
            schedules.extend(both_changes(db, &item)?);
            scans.extend(both_scans(db, &item)?);
        }
        match known {
            Some(known) if item.version <= known.version && item.kid.is_some() => {
                unstage(db, &item)?;
            }
            Some(known)
                if known.dirty
                    && item.kind == RecordKind::Chat
                    && !item.deleted
                    && is_live(db, item.kind, item.id)? =>
            {
                let here = tables(db, item.kind, item.id)?.unwrap_or_default();
                let theirs = Theirs {
                    tables: &staged_tables(db, &item)?,
                    has_messages: messages.contains_key(&item.id),
                    notes: notes.remove(&item.id).unwrap_or_default(),
                    replaced: replaced.remove(&item.id).unwrap_or_default(),
                };
                let both = threads::meet(db, item.id, &here, &theirs)?;
                if both.is_theirs.unwrap_or(wins(db, &known, &item)?) {
                    accepted.push(item);
                } else {
                    keep(db, &known, &item)?;
                    unstage(db, &item)?;
                }
                met.push(both);
            }
            Some(known) if !wins(db, &known, &item)? => {
                keep(db, &known, &item)?;
                unstage(db, &item)?;
            }
            _ => accepted.push(item),
        }
    }
    let accepted = arrived(db, accepted)?;
    // Rows may name others that follow.
    db.execute("PRAGMA defer_foreign_keys = 1", [])?;
    quietly(db, || {
        for item in accepted.iter().filter(|item| !item.deleted) {
            write_tables(db, item.kind, item.id, staged_tables(db, item)?)?;
            accept(db, item)?;
        }
        Ok(())
    })?;
    // What goes along here may not have gone along on the other device, so it counts as a change.
    for item in accepted.iter().filter(|item| item.deleted) {
        delete(db, item.kind, item.id)?;
    }
    for item in accepted.iter().filter(|item| item.deleted) {
        accept(db, item)?;
    }
    let kinds: HashSet<RecordKind> = accepted.iter().map(|item| item.kind).collect();
    for kind in kinds {
        release(db, kind)?;
    }
    for item in &accepted {
        unstage(db, item)?;
    }
    for sign_in in sign_ins {
        db.update(
            records::main(RecordKind::ToolServer).0,
            "id",
            &sign_in,
            &SIGN_IN,
        )?;
    }
    for schedule in schedules {
        let part = &records::parts(RecordKind::Schedule)[0];
        db.update(part.table, part.id, &schedule, part.columns)?;
    }
    for scan in scans {
        let id = scan.get("file_id").and_then(Value::as_str);
        let id = id.and_then(|id| id.parse().ok());
        if let Some(id) = id
            && is_live(db, RecordKind::File, id)?
        {
            db.insert_new(SCANS, &scan)?;
        }
    }
    for met in met {
        met.settle(db)?;
    }
    for (chat, before) in &covered {
        threads::put_unread_last(db, *chat, before)?;
    }
    threads::clear_ended(db)?;
    threads::restore_replaced(db)?;
    if accepted.is_empty() {
        return Ok(());
    }
    rename_slugs(db)?;
    merge(db, RecordKind::PluginSource, "kind, url, revision")?;
    merge(db, RecordKind::Plugin, "url, revision, key")
}

/// One device deleted a record while another one used it.
fn release(db: &Db<'_>, kind: RecordKind) -> StoreResult<()> {
    for part in records::parts(kind) {
        for reference in part.references {
            let Some((_, id)) = records::target(reference.table) else {
                continue;
            };
            let (table, column) = (part.table, reference.column);
            let change = match reference.missing {
                Missing::Drop => format!("DELETE FROM {table}"),
                Missing::Clear => format!("UPDATE {table} SET {column} = NULL"),
            };
            let sql = format!(
                "{change} WHERE {column} IS NOT NULL AND {column} NOT IN \
                 (SELECT {id} FROM {target})",
                target = reference.table
            );
            db.execute(&sql, [])?;
        }
    }
    Ok(())
}

/// Two devices gave the same slug to different tool servers. The older id keeps it.
fn rename_slugs(db: &Db<'_>) -> StoreResult<()> {
    let sql = "SELECT id FROM tool_servers s WHERE EXISTS \
         (SELECT 1 FROM tool_servers o WHERE o.slug = s.slug AND o.id < s.id) ORDER BY id";
    for id in db.values::<String>(sql, [])? {
        let name: Option<String> =
            db.value("SELECT slug FROM tool_servers WHERE id = ?1", [&id])?;
        let taken = db.values::<String>("SELECT slug FROM tool_servers", [])?;
        let taken: Vec<Slug> = taken.into_iter().map(Slug::restore).collect();
        let slug = Slug::derive(&name.unwrap_or_default(), &taken);
        db.execute(
            "UPDATE tool_servers SET slug = ?1 WHERE id = ?2",
            [slug.as_str(), &id],
        )?;
    }
    Ok(())
}

/// Two devices added the same thing. The older id stays.
fn merge(db: &Db<'_>, kind: RecordKind, columns: &str) -> StoreResult<()> {
    let (table, _) = records::main(kind);
    let sql = format!(
        "DELETE FROM {table} WHERE id NOT IN (SELECT min(id) FROM {table} GROUP BY {columns})"
    );
    db.execute(&sql, [])?;
    Ok(())
}

impl Store {
    /// Whether the account's records are all here and nobody takes them away.
    pub async fn is_settled(&self) -> DomainResult<bool> {
        self.read("device.sync.settled.failed", |db| {
            let task: Option<Task> = state(db, TASK)?;
            Ok(task.is_none() && state(db, COMPLETE)?.unwrap_or(false))
        })
        .await
    }

    /// Changes a record here once the server has accepted it, so that only one device can.
    /// `change` says which columns become what, unless the record is not as the caller knows it.
    pub(super) async fn claim(
        &self,
        (kind, id): (RecordKind, Uuid),
        change: impl FnOnce(&Fields) -> StoreResult<Option<Fields>> + Send + 'static,
    ) -> DomainResult<bool> {
        let key = "device.sync.claim.failed";
        let Some(server) = self.server.get() else {
            return Ok(false);
        };
        let _turn = self.turn().await;
        // Like the triggers, which date every other change.
        let now = Utc::now();
        let (table, column) = records::main(kind);
        let claim = self.read(key, move |db| {
            let Some(mut tables) = tables(db, kind, id)? else {
                return Ok(None);
            };
            let row = tables.get_mut(table).and_then(|rows| rows.first_mut());
            let (Some(row), Some(known)) = (row, known(db, kind, id)?) else {
                return Ok(None);
            };
            let Some(changed) = change(row)? else {
                return Ok(None);
            };
            let before = std::mem::replace(
                row,
                row.clone().into_iter().chain(changed.clone()).collect(),
            );
            let content = Content {
                rev: known.rev + 1,
                changed_at: now,
                tables: Some(tables),
            };
            let record = Outgoing {
                base: known.version,
                kind,
                id,
                kid: None,
                content,
            };
            Ok(Some((before, changed, record)))
        });
        let Some((before, mut changed, record)) = claim.await? else {
            return Ok(false);
        };
        let rev = record.content.rev;
        let Some((kid, version)) = server.claim(record).await? else {
            // The next exchange brings what the other device did.
            self.changed.notify_one();
            return Ok(false);
        };
        self.write(key, move |db| {
            // What a person changed here in the meantime stays, and still has to go.
            let row = tables(db, kind, id)?.and_then(|mut tables| tables.remove(table)?.pop());
            changed.retain(|name, _| {
                row.as_ref()
                    .is_some_and(|row| row.get(name) == before.get(name))
            });
            let columns: Vec<String> = changed.keys().cloned().collect();
            let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
            changed.insert(column.to_owned(), id.to_string().into());
            if !columns.is_empty() {
                quietly(db, || {
                    db.update(table, column, &changed, &columns).map(drop)
                })?;
            }
            db.execute(
                "UPDATE records SET rev = rev + 1 WHERE kind = ?1 AND id = ?2",
                params![kind.number(), id.to_string()],
            )?;
            sent(db, &kid, &[(kind, id, rev)], &[Some(version)])
        })
        .await?;
        Ok(true)
    }

    pub async fn standing(&self, kid: &str) -> DomainResult<Standing> {
        let kid = kid.to_owned();
        self.read("device.sync.standing.failed", move |db| {
            let waiting: Option<i64> = db.value(
                "SELECT count(*) FROM records WHERE dirty OR (version > 0 AND key_id IS NOT ?1)",
                [kid],
            )?;
            Ok(Standing {
                version: state(db, VERSION)?.unwrap_or(0),
                complete: state(db, COMPLETE)?.unwrap_or(false),
                waiting: waiting.unwrap_or_default().unsigned_abs(),
            })
        })
        .await
    }

    /// Whether [`note_resealed`](Self::note_resealed) found nothing of another key.
    pub async fn is_resealed(&self, kid: &str) -> DomainResult<bool> {
        let kid = kid.to_owned();
        self.read("device.sync.resealed.failed", move |db| {
            Ok(state::<String>(db, RESEALED)? == Some(kid))
        })
        .await
    }

    /// Remembers that nothing is sealed with another key than `kid`, if that is so.
    pub async fn note_resealed(&self, kid: &str) -> DomainResult<bool> {
        let kid = kid.to_owned();
        self.write_quietly("device.sync.resealed.failed", move |db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM records \
                 WHERE version > 0 AND key_id IS NOT ?1)";
            let is_done = !db.value(sql, [&kid])?.unwrap_or(true);
            if is_done {
                set_state(db, RESEALED, &kid)?;
            }
            Ok(is_done)
        })
        .await
    }

    /// The server has an older state than this device has seen, such as a restored backup. All of
    /// its records are fetched again, and what is newer here goes back to it.
    pub async fn start_over(&self) -> DomainResult<()> {
        self.write_quietly("device.sync.start-over.failed", |db| {
            db.execute("UPDATE records SET version = 0, dirty = 1", [])?;
            db.execute("UPDATE file_contents SET sent = 0", [])?;
            db.execute("DELETE FROM incoming", [])?;
            set_state(db, VERSION, &0)
        })
        .await
    }

    pub async fn task(&self) -> DomainResult<Option<Task>> {
        self.read("device.sync.task.failed", |db| state(db, TASK))
            .await
    }

    pub async fn set_task(&self, task: Option<Task>) -> DomainResult<()> {
        self.write_quietly("device.sync.task.failed", move |db| match task {
            Some(task) => set_state(db, TASK, &task),
            None => {
                db.execute("DELETE FROM sync_state WHERE name = ?1", [TASK])?;
                Ok(())
            }
        })
        .await
    }

    /// Starts over from nothing, with [`Task::Start`]. The server's next version comes after
    /// `version`.
    pub async fn clear(&self, version: i64) -> DomainResult<()> {
        self.write_quietly("device.sync.clear.failed", move |db| {
            quietly(db, || {
                for kind in records::ALL {
                    db.execute(&format!("DELETE FROM {}", records::main(kind).0), [])?;
                }
                Ok(())
            })?;
            for table in ["records", "incoming", "sync_state"] {
                db.execute(&format!("DELETE FROM {table}"), [])?;
            }
            set_state(db, TASK, &Task::Start)?;
            set_state(db, VERSION, &version)
        })
        .await
    }

    /// Takes plaintext of the server. [`finish_import`](Self::finish_import) puts it into place.
    pub async fn import(&self, records: Vec<PlainRecord>) -> DomainResult<()> {
        let changed_at = self.clock.now();
        self.write_quietly("device.sync.import.failed", move |db| {
            for record in records {
                let content = Content {
                    rev: 1,
                    changed_at,
                    tables: Some(serde_json::from_value(record.rows)?),
                };
                stage(db, (record.kind, record.id), 0, None, &content)?;
            }
            Ok(())
        })
        .await
    }

    /// Everything is here now, and the server has none of it sealed.
    pub async fn finish_import(&self) -> DomainResult<()> {
        self.write_quietly("device.sync.import.failed", |db| {
            settle(db)?;
            set_state(db, COMPLETE, &true)?;
            set_state(db, TASK, &Task::TurnOn)
        })
        .await
    }

    /// The next records to send, unfinished messages left out.
    pub async fn pending(&self, kid: &str) -> DomainResult<Vec<Outgoing>> {
        let kid = kid.to_owned();
        self.write_quietly("device.sync.pending.failed", move |db| pending(db, &kid))
            .await
    }

    /// The server took the records, each with the revision it was sent in.
    pub async fn sent(
        &self,
        kid: &str,
        records: Vec<(RecordKind, Uuid, i64)>,
        versions: Vec<Option<i64>>,
    ) -> DomainResult<()> {
        let kid = kid.to_owned();
        self.write_quietly("device.sync.sent.failed", move |db| {
            sent(db, &kid, &records, &versions)
        })
        .await
    }

    /// Takes the records of a page. After the last one, which names the server's version, they
    /// get into place.
    pub async fn receive(&self, records: Vec<Incoming>, last: Option<i64>) -> DomainResult<()> {
        self.write_quietly("device.sync.receive.failed", move |db| {
            let mut version: i64 = state(db, VERSION)?.unwrap_or(0);
            for record in &records {
                let (kid, id) = (Some(record.kid.as_str()), (record.kind, record.id));
                stage(db, id, record.version, kid, &record.content)?;
                version = version.max(record.version);
            }
            if let Some(last) = last {
                settle(db)?;
                set_state(db, COMPLETE, &true)?;
                version = version.max(last);
            }
            set_state(db, VERSION, &version)
        })
        .await
    }

    /// The rows of every record of a kind after `after`, as the server takes them back.
    pub async fn export(
        &self,
        kind: RecordKind,
        after: Option<Uuid>,
    ) -> DomainResult<Vec<PlainRecord>> {
        self.read("device.sync.export.failed", move |db| {
            let (table, column) = records::main(kind);
            // Only devices need a note that another one replaced.
            let counts = if kind == RecordKind::Note {
                "NOT replaced"
            } else {
                "true"
            };
            let sql = format!(
                "SELECT {column} FROM {table} WHERE (?1 IS NULL OR {column} > ?1) AND {counts} \
                 ORDER BY {column} LIMIT {BATCH}"
            );
            let mut bytes = 0;
            let mut page = Vec::new();
            for id in db.values::<String>(&sql, [after.map(|id| id.to_string())])? {
                let id: Uuid = id.parse().map_err(|_| StoreError::Value("id".to_owned()))?;
                let rows = serde_json::to_value(tables(db, kind, id)?)?;
                bytes += rows.to_string().len();
                if bytes > BATCH_BYTES && !page.is_empty() {
                    break;
                }
                page.push(PlainRecord { kind, id, rows });
            }
            Ok(page)
        })
        .await
    }

    /// The content of a file that the server does not have yet.
    pub async fn unsent(&self, id: Uuid) -> DomainResult<Option<Vec<u8>>> {
        self.read("device.sync.file.failed", move |db| {
            db.value(
                "SELECT bytes FROM file_contents WHERE file_id = ?1 AND NOT sent",
                [id.to_string()],
            )
        })
        .await
    }

    pub async fn file_sent(&self, id: Uuid) -> DomainResult<()> {
        self.write_quietly("device.sync.file.failed", move |db| {
            let sql = "UPDATE file_contents SET sent = 1 WHERE file_id = ?1";
            db.execute(sql, [id.to_string()])?;
            Ok(())
        })
        .await
    }

    /// Keeps the content of a file that the server has only in plaintext.
    pub async fn keep_file(&self, id: Uuid, bytes: Vec<u8>) -> DomainResult<()> {
        self.write_quietly("device.sync.file.failed", move |db| {
            db.execute(
                "INSERT INTO file_contents (file_id, sent, bytes) VALUES (?1, 0, ?2) \
                 ON CONFLICT (file_id) DO UPDATE SET sent = 0, bytes = excluded.bytes",
                params![id.to_string(), bytes],
            )?;
            Ok(())
        })
        .await
    }

    /// What was kept under a name, such as the answer to "who am I".
    pub async fn note(&self, name: &'static str) -> DomainResult<Option<Value>> {
        self.read("device.sync.note.failed", move |db| state(db, name))
            .await
    }

    pub async fn set_note(&self, name: &'static str, value: Value) -> DomainResult<()> {
        self.write_quietly("device.sync.note.failed", move |db| {
            set_state(db, name, &value)
        })
        .await
    }
}
