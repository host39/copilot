//! Which chats a chat may read, and the search in files and earlier messages.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatAccess, ChatFilter, ChatId, ChatPassage, ChatScope, DomainResult, FileId, FilePassage, Hit,
    MessageId, NoteEntry, NoteSearch, Piece, ReadFrom, Reader, RetrievalRepository, UserId,
};
use copilot_records::rows::NoteEntryRow;
use copilot_records::values::text;
use rusqlite::params;
use serde::Deserialize;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, list, time};
use crate::store::error::StoreResult;
use crate::store::messages::any_word;
use crate::store::notes::ENTRY;

/// The table with a reader's access, its column with the reader's id, and the reader's own table.
fn table(reader: Reader) -> (&'static str, &'static str, &'static str, String) {
    match reader {
        Reader::Chat(id) => ("chat_access", "chat_id", "chats", id.to_string()),
        Reader::Persona(id) => ("persona_access", "persona_id", "personas", id.to_string()),
    }
}

#[derive(Deserialize)]
struct AccessRow {
    mode: String,
    chats: Vec<Uuid>,
}

#[derive(Deserialize)]
pub(super) struct PassageRow {
    file_id: Uuid,
    name: String,
    part: u32,
    page: Option<u32>,
    heading: Option<String>,
    content: String,
    scanned: bool,
}

pub(super) const PASSAGE: &str =
    "SELECT c.*, f.name FROM file_chunks c JOIN files f ON f.id = c.file_id";

impl From<PassageRow> for FilePassage {
    fn from(row: PassageRow) -> Self {
        Self {
            file_id: FileId::new(row.file_id),
            name: row.name,
            part: row.part,
            page: row.page,
            heading: row.heading,
            text: row.content,
            scanned: row.scanned,
        }
    }
}

#[derive(Deserialize)]
struct MessageRow {
    chat_id: Uuid,
    title: String,
    id: Uuid,
    role: String,
    created_at: DateTime<Utc>,
    text_content: String,
}

#[derive(Deserialize)]
struct Match {
    no: i64,
    rank: f64,
}

/// The pieces of `files` with any word of `query`, best first. The score is the share of the
/// words, where one that few pieces have counts more. The text index decides between equals, and
/// then the file and the part, so that every device answers the same.
fn best(db: &Db<'_>, files: &str, query: &str, limit: usize) -> StoreResult<Vec<(i64, f64)>> {
    const MATCHED: &str = "FROM chunk_words w JOIN file_chunks c ON c.no = w.rowid \
         WHERE chunk_words MATCH ?1 AND c.file_id IN (SELECT value FROM json_each(?2))";
    let words: BTreeSet<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let words: Vec<String> = words.iter().filter_map(|word| any_word(word)).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let sql = "SELECT count(*) FROM file_chunks WHERE file_id IN (SELECT value FROM json_each(?1))";
    let pieces = f64::from(db.value::<u32>(sql, [files])?.unwrap_or_default());
    let mut total = 0.0;
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for word in &words {
        let found: Vec<i64> = db.values(&format!("SELECT c.no {MATCHED}"), [word, files])?;
        let count = f64::from(u32::try_from(found.len()).unwrap_or(u32::MAX));
        let weight = (1.0 + (pieces - count + 0.5) / (count + 0.5)).ln();
        total += weight;
        for no in found {
            *scores.entry(no).or_default() += weight;
        }
    }
    let sql =
        format!("SELECT c.no, bm25(chunk_words) AS rank {MATCHED} ORDER BY c.file_id, c.part");
    let mut found: Vec<Match> = db.all(&sql, [&words.join(" OR "), files])?;
    let score = |found: &Match| scores.get(&found.no).copied().unwrap_or_default() / total;
    found.sort_by(|one, other| {
        score(other)
            .partial_cmp(&score(one))
            .unwrap_or(Ordering::Equal)
            .then(one.rank.partial_cmp(&other.rank).unwrap_or(Ordering::Equal))
    });
    found.truncate(limit);
    Ok(found.iter().map(|found| (found.no, score(found))).collect())
}

/// The passages with these numbers, in the same order.
pub(super) fn hits(db: &Db<'_>, found: Vec<(i64, f64)>) -> StoreResult<Vec<Hit>> {
    let mut hits = Vec::with_capacity(found.len());
    for (no, score) in found {
        let passage: Option<PassageRow> = db.one(&format!("{PASSAGE} WHERE c.no = ?1"), [no])?;
        hits.extend(passage.map(|passage| Hit {
            passage: passage.into(),
            score: score as f32,
        }));
    }
    Ok(hits)
}

/// Stores pieces of a file, in order, after its first `after` ones.
pub(super) fn insert_pieces(
    db: &Db<'_>,
    file: &str,
    after: u32,
    pieces: &[Piece],
) -> StoreResult<()> {
    for (part, piece) in (after + 1..).zip(pieces) {
        db.execute(
            "INSERT INTO file_chunks (file_id, part, page, heading, content, scanned) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                file,
                part,
                piece.page,
                piece.heading,
                piece.text,
                piece.scanned
            ],
        )?;
    }
    Ok(())
}

/// The notes `n` of the chats `c` that a [`NoteSearch`] looks through, by its [`NotePlaces`].
pub(super) const SEARCHED_NOTES: &str = "NOT n.deleted AND NOT n.replaced AND (n.chat_id = ?1 OR ?2 \
     OR c.persona_id = ?3 OR n.chat_id IN (SELECT value FROM json_each(?4))) \
     AND (?5 IS NULL OR n.chat_id = ?5) AND (?6 IS NULL OR n.ends_at >= ?6) \
     AND (?7 IS NULL OR n.starts_at < ?7)";

/// The first seven parameters of [`SEARCHED_NOTES`], in their order.
pub(super) struct NotePlaces {
    pub reader: String,
    pub everywhere: bool,
    pub persona: Option<String>,
    pub chats: String,
    pub chat: Option<String>,
    pub after: Option<String>,
    pub before: Option<String>,
}

impl NotePlaces {
    pub fn of(search: &NoteSearch<'_>) -> Self {
        let picked: &[ChatId] = match search.scope {
            Some(ChatScope::Chats(ids)) => ids,
            _ => &[],
        };
        Self {
            reader: search.reader.to_string(),
            everywhere: matches!(search.scope, Some(ChatScope::Account)),
            persona: match search.scope {
                Some(ChatScope::Persona(id)) => Some(id.to_string()),
                _ => None,
            },
            chats: list(picked),
            chat: search.filter.chat.map(|id| id.to_string()),
            after: search.filter.after.map(time),
            before: search.filter.before.map(time),
        }
    }
}

#[async_trait]
impl RetrievalRepository for Store {
    async fn access(&self, _user: UserId, reader: Reader) -> DomainResult<Option<ChatAccess>> {
        let row: Option<AccessRow> = self
            .read("device.chat-access.get.failed", move |db| {
                let (name, id, _, reader) = table(reader);
                let sql = format!(
                    "SELECT a.mode, (SELECT json_group_array(c.readable_id ORDER BY c.readable_id) \
                     FROM {name}_chats c WHERE c.{id} = a.{id}) AS \"chats [json]\" \
                     FROM {name} a WHERE a.{id} = ?1"
                );
                db.one(&sql, [reader])
            })
            .await?;
        row.map(|row| {
            Ok(ChatAccess {
                mode: text(&row.mode, "device.chat-access.mode.invalid")?,
                chats: row.chats.into_iter().map(ChatId::new).collect(),
            })
        })
        .transpose()
    }

    async fn set_access(
        &self,
        _user: UserId,
        reader: Reader,
        access: Option<&ChatAccess>,
    ) -> DomainResult<bool> {
        let access = access.cloned();
        self.write("device.chat-access.set.failed", move |db| {
            let (name, id, owner, reader) = table(reader);
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {owner} WHERE id = ?1)");
            let picked = list(access.iter().flat_map(|access| &access.chats));
            let missing = "SELECT EXISTS (SELECT 1 FROM json_each(?1) \
                 WHERE value NOT IN (SELECT id FROM chats))";
            if db.value(&sql, [&reader])? != Some(true)
                || db.value(missing, [&picked])? != Some(false)
            {
                return Ok(false);
            }
            for table in [format!("{name}_chats"), name.to_owned()] {
                db.execute(&format!("DELETE FROM {table} WHERE {id} = ?1"), [&reader])?;
            }
            if let Some(access) = access {
                let sql = format!("INSERT INTO {name} ({id}, mode) VALUES (?1, ?2)");
                db.execute(&sql, [reader.as_str(), access.mode.as_str()])?;
                let sql = format!(
                    "INSERT INTO {name}_chats ({id}, readable_id) \
                     SELECT DISTINCT ?1, value FROM json_each(?2)"
                );
                db.execute(&sql, [&reader, &picked])?;
            }
            Ok(true)
        })
        .await
    }

    async fn unindexed(&self, _user: UserId, files: &[FileId]) -> DomainResult<Vec<FileId>> {
        let files = list(files);
        let ids: Vec<String> = self
            .read("device.file-indexes.missing.failed", move |db| {
                db.values(
                    "SELECT id FROM files WHERE id IN (SELECT value FROM json_each(?1)) \
                     AND id NOT IN (SELECT file_id FROM file_indexes) ORDER BY id",
                    [files],
                )
            })
            .await?;
        let ids = ids.iter().filter_map(|id| Uuid::parse_str(id).ok());
        Ok(ids.map(FileId::new).collect())
    }

    async fn index(&self, _user: UserId, file: FileId, pieces: &[Piece]) -> DomainResult<()> {
        let pieces = pieces.to_vec();
        self.write_quietly("device.file-indexes.insert.failed", move |db| {
            let file = file.to_string();
            // Of two searches at once, the second finds the index of the first.
            let sql = "INSERT INTO file_indexes (file_id) SELECT id FROM files WHERE id = ?1 \
                 ON CONFLICT DO NOTHING";
            if db.execute(sql, [&file])? > 0 {
                insert_pieces(db, &file, 0, &pieces)?;
            }
            Ok(())
        })
        .await
    }

    async fn search_files(
        &self,
        _user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        let (files, query) = (list(files), query.to_owned());
        self.read("device.file-chunks.search.failed", move |db| {
            let found = best(db, &files, &query, limit as usize)?;
            hits(db, found)
        })
        .await
    }

    async fn read_file(
        &self,
        _user: UserId,
        file: FileId,
        start: ReadFrom,
        limit: u32,
    ) -> DomainResult<Vec<FilePassage>> {
        let (column, start) = match start {
            ReadFrom::Part(part) => ("part", part),
            ReadFrom::Page(page) => ("page", page),
        };
        let rows: Vec<PassageRow> = self
            .read("device.file-chunks.read.failed", move |db| {
                let sql = format!(
                    "{PASSAGE} WHERE c.file_id = ?1 AND (COALESCE(c.page, 0), c.part) >= \
                     (SELECT COALESCE(page, 0), part FROM file_chunks \
                      WHERE file_id = ?1 AND {column} = ?2 ORDER BY part LIMIT 1) \
                     ORDER BY c.page, c.part LIMIT ?3"
                );
                db.all(&sql, params![file.to_string(), start, limit])
            })
            .await?;
        Ok(rows.into_iter().map(FilePassage::from).collect())
    }

    async fn search_chats(
        &self,
        _user: UserId,
        reader: ChatId,
        scope: &ChatScope,
        filter: &ChatFilter,
        limit: u32,
    ) -> DomainResult<Vec<ChatPassage>> {
        let (persona, chats) = match scope {
            ChatScope::Account => (None, None),
            ChatScope::Persona(id) => (Some(id.to_string()), None),
            ChatScope::Chats(ids) => (None, Some(list(ids))),
        };
        let query = filter.query.as_deref().map(any_word);
        if query == Some(None) {
            // There is a question, but no word in it.
            return Ok(Vec::new());
        }
        let (query, chat) = (query.flatten(), filter.chat.map(|id| id.to_string()));
        let (after, before) = (filter.after.map(time), filter.before.map(time));
        let rows: Vec<MessageRow> = self
            .read("device.messages.retrieve.failed", move |db| {
                let (from, order) = if query.is_some() {
                    (
                        "message_words w JOIN messages m ON m.no = w.rowid",
                        "bm25(message_words), ",
                    )
                } else {
                    ("messages m", "")
                };
                let words = if query.is_some() {
                    "message_words MATCH ?1"
                } else {
                    "?1 IS NULL"
                };
                let sql = format!(
                    "SELECT m.chat_id, c.title, m.id, m.role, m.created_at, m.text_content \
                     FROM {from} JOIN chats c ON c.id = m.chat_id \
                     WHERE {words} AND c.id <> ?2 \
                     AND (?3 IS NULL OR c.persona_id = ?3) \
                     AND (?4 IS NULL OR c.id IN (SELECT value FROM json_each(?4))) \
                     AND (?5 IS NULL OR c.id = ?5) \
                     AND (?6 IS NULL OR m.created_at >= ?6) \
                     AND (?7 IS NULL OR m.created_at < ?7) \
                     AND m.role IN ('user', 'assistant') AND m.status = 'complete' \
                     AND m.text_content <> '' \
                     ORDER BY {order}m.created_at DESC, m.seq DESC, m.id DESC LIMIT ?8"
                );
                let reader = reader.to_string();
                db.all(
                    &sql,
                    params![query, reader, persona, chats, chat, after, before, limit],
                )
            })
            .await?;
        rows.into_iter()
            .map(|row| {
                Ok(ChatPassage {
                    chat_id: ChatId::new(row.chat_id),
                    chat_title: row.title,
                    message_id: MessageId::new(row.id),
                    role: text(&row.role, "device.messages.role.invalid")?,
                    at: row.created_at,
                    text: row.text_content,
                })
            })
            .collect()
    }

    async fn search_notes(
        &self,
        user: UserId,
        search: &NoteSearch<'_>,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let query = search.filter.query.as_deref().map(any_word);
        if query == Some(None) {
            return Ok(Vec::new());
        }
        let query = query.flatten();
        let places = NotePlaces::of(search);
        let rows: Vec<NoteEntryRow> = self
            .read("device.notes.search.failed", move |db| {
                let (from, words, order) = if query.is_some() {
                    (
                        "note_words w JOIN notes n ON n.no = w.rowid",
                        "note_words MATCH ?8",
                        "bm25(note_words), ",
                    )
                } else {
                    ("notes n", "?8 IS NULL", "")
                };
                let sql = format!(
                    "SELECT {ENTRY} FROM {from} JOIN chats c ON c.id = n.chat_id \
                     WHERE {words} AND {SEARCHED_NOTES} \
                     ORDER BY {order}n.ends_at DESC, n.id DESC LIMIT ?9"
                );
                let NotePlaces {
                    reader,
                    everywhere,
                    persona,
                    chats,
                    chat,
                    after,
                    before,
                } = places;
                db.all(
                    &sql,
                    params![
                        reader, everywhere, persona, chats, chat, after, before, query, limit
                    ],
                )
            })
            .await?;
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
    }

    async fn has_notes(&self, _user: UserId, chat: ChatId) -> DomainResult<bool> {
        self.read("device.notes.exist.failed", move |db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM notes WHERE chat_id = ?1 AND NOT deleted AND NOT replaced)";
            Ok(db.value(sql, [chat.to_string()])? == Some(true))
        })
        .await
    }
}
