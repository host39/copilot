//! `RetrievalRepository` on Postgres (`chat_access` and `persona_access` with their
//! `_chats`, `file_indexes`, `file_chunks`, and the text index of `messages`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatAccess, ChatFilter, ChatId, ChatPassage, ChatScope, DomainResult, FileId, FilePassage, Hit,
    MessageId, NoteEntry, NoteSearch, PersonaId, Piece, ReadFrom, Reader, RetrievalRepository,
    UserId,
};
use copilot_records::rows::NoteEntryRow;
use copilot_records::values::{int, text, uint};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::notes::entry_columns;
use crate::repositories::store::{PgStore, failed};

/// Any word of the question counts: a model's query rarely has every word of the passage.
macro_rules! any_word {
    ($query:literal) => {
        concat!(
            "replace(plainto_tsquery('simple', ",
            $query,
            ")::text, ' & ', ' | ')::tsquery"
        )
    };
}

/// The notes `n` of the chats `c` that a [`NoteSearch`] of user `$1` looks through: `$2` is the
/// reader, `$3` to `$5` are its [`note_places`], and `$6` to `$8` the chat and the period.
macro_rules! searched_notes {
    () => {
        "n.user_id = $1 AND NOT n.deleted \
         AND (n.chat_id = $2 OR $3 OR c.persona_id = $4 OR n.chat_id = ANY($5)) \
         AND ($6::uuid IS NULL OR n.chat_id = $6) \
         AND ($7::timestamptz IS NULL OR n.ends_at >= $7) \
         AND ($8::timestamptz IS NULL OR n.starts_at < $8)"
    };
}
#[cfg(feature = "rag")]
pub(crate) use searched_notes;

/// Where a search of notes looks besides the reader itself: everywhere, in a persona, in chats.
pub(crate) fn note_places(scope: Option<&ChatScope>) -> (bool, Option<Uuid>, Vec<Uuid>) {
    match scope {
        Some(ChatScope::Account) => (true, None, Vec::new()),
        Some(ChatScope::Persona(id)) => (false, Some(id.uuid()), Vec::new()),
        Some(ChatScope::Chats(ids)) => (false, None, ids.iter().map(|id| id.uuid()).collect()),
        None => (false, None, Vec::new()),
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct PassageRow {
    file_id: Uuid,
    name: String,
    part: i32,
    page: Option<i32>,
    heading: Option<String>,
    content: String,
    scanned: bool,
}

impl From<PassageRow> for FilePassage {
    fn from(row: PassageRow) -> Self {
        Self {
            file_id: FileId::new(row.file_id),
            name: row.name,
            part: u32::try_from(row.part).unwrap_or_default(),
            page: uint(row.page),
            heading: row.heading,
            text: row.content,
            scanned: row.scanned,
        }
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct HitRow {
    #[sqlx(flatten)]
    row: PassageRow,
    score: f32,
}

impl From<HitRow> for Hit {
    fn from(HitRow { row, score }: HitRow) -> Self {
        Self {
            passage: row.into(),
            score,
        }
    }
}

#[derive(sqlx::FromRow)]
struct ChatRow {
    chat_id: Uuid,
    title: String,
    id: Uuid,
    role: String,
    created_at: DateTime<Utc>,
    text_content: String,
}

/// Where a reader's access is stored.
struct Table {
    name: &'static str,
    /// The column of the reader's id, in the table and in its `_chats`.
    id: &'static str,
    reader: Uuid,
}

impl Table {
    fn of(reader: Reader) -> Self {
        let (name, id, reader) = match reader {
            Reader::Chat(chat) => ("chat_access", "chat_id", chat.uuid()),
            Reader::Persona(persona) => ("persona_access", "persona_id", persona.uuid()),
        };
        Self { name, id, reader }
    }
}

#[async_trait]
impl RetrievalRepository for PgStore {
    async fn access(&self, user: UserId, reader: Reader) -> DomainResult<Option<ChatAccess>> {
        let Table { name, id, reader } = Table::of(reader);
        let sql = format!(
            "SELECT a.mode, ARRAY(SELECT c.readable_id FROM {name}_chats c \
             WHERE c.{id} = a.{id} ORDER BY c.readable_id) \
             FROM {name} a WHERE a.{id} = $1 AND a.user_id = $2"
        );
        let row: Option<(String, Vec<Uuid>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(reader)
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.chat-access.get.failed"))?;
        row.map(|(mode, chats)| {
            Ok(ChatAccess {
                mode: text(&mode, "database.chat-access.mode.invalid")?,
                chats: chats.into_iter().map(ChatId::new).collect(),
            })
        })
        .transpose()
    }

    async fn set_access(
        &self,
        user: UserId,
        reader: Reader,
        access: Option<&ChatAccess>,
    ) -> DomainResult<bool> {
        let key = "database.chat-access.set.failed";
        let Table { name, id, reader } = Table::of(reader);
        let picked: Vec<Uuid> = access
            .iter()
            .flat_map(|access| &access.chats)
            .map(|id| id.uuid())
            .collect();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // Locked, so nothing named here is deleted before the rows that name it are written.
        let owner = if id == "chat_id" { "chats" } else { "personas" };
        for (table, ids) in [(owner, &vec![reader]), ("chats", &picked)] {
            let sql = format!(
                "SELECT id FROM {table} WHERE user_id = $1 AND id = ANY($2) \
                 ORDER BY id FOR KEY SHARE"
            );
            let owned: Vec<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .bind(user.uuid())
                .bind(ids)
                .fetch_all(&mut *tx)
                .await
                .map_err(failed(key))?;
            if !ids.iter().all(|id| owned.contains(id)) {
                return Ok(false);
            }
        }
        for table in [format!("{name}_chats"), name.to_owned()] {
            let sql = format!("DELETE FROM {table} WHERE {id} = $1");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(reader)
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        if let Some(access) = access {
            let sql = format!("INSERT INTO {name} ({id}, user_id, mode) VALUES ($1, $2, $3)");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(reader)
                .bind(user.uuid())
                .bind(access.mode.as_str())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
            let sql = format!(
                "INSERT INTO {name}_chats ({id}, readable_id, user_id) \
                 SELECT $1, readable_id, $2 FROM UNNEST($3::uuid[]) AS readable_id"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(reader)
                .bind(user.uuid())
                .bind(&picked)
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn unindexed(&self, user: UserId, files: &[FileId]) -> DomainResult<Vec<FileId>> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT f.id FROM files f WHERE f.user_id = $1 AND f.id = ANY($2) \
             AND NOT EXISTS (SELECT 1 FROM file_indexes i WHERE i.file_id = f.id) ORDER BY f.id",
        )
        .bind(user.uuid())
        .bind(uuids(files))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.file-indexes.missing.failed"))?;
        Ok(ids.into_iter().map(FileId::new).collect())
    }

    async fn index(&self, user: UserId, file: FileId, pieces: &[Piece]) -> DomainResult<()> {
        let key = "database.file-indexes.insert.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // Two searches at once: the second finds the first one's index and adds nothing.
        let added = sqlx::query(
            "INSERT INTO file_indexes (created_at, file_id) \
             SELECT $1, f.id FROM files f WHERE f.id = $2 AND f.user_id = $3 FOR KEY SHARE \
             ON CONFLICT (file_id) DO NOTHING",
        )
        .bind(self.now())
        .bind(file.uuid())
        .bind(user.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if added > 0 {
            insert_pieces(&mut tx, file, 0, pieces, key).await?;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(())
    }

    async fn search_files(
        &self,
        user: UserId,
        files: &[FileId],
        query: &str,
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        // Each word finds its pieces in the index. Only the best are read, to put those with an
        // equal share of the words in order.
        let rows: Vec<HitRow> = sqlx::query_as(
            "WITH words AS MATERIALIZED (SELECT word, plainto_tsquery('simple', word) AS query \
             FROM unnest(tsvector_to_array(to_tsvector('simple', $3))) AS word), \
             pieces AS MATERIALIZED (SELECT c.file_id, c.part \
             FROM file_chunks c JOIN files f ON f.id = c.file_id \
             WHERE f.user_id = $1 AND f.id = ANY($2)), \
             matched AS MATERIALIZED (SELECT w.word, c.file_id, c.part \
             FROM words w JOIN file_chunks c ON to_tsvector('simple', c.content) @@ w.query \
             WHERE c.file_id IN (SELECT id FROM files WHERE user_id = $1 AND id = ANY($2))), \
             weights AS MATERIALIZED (SELECT w.word, ln(1 + ((SELECT count(*) FROM pieces) \
             - count(m.part) + 0.5) / (count(m.part) + 0.5)) AS weight \
             FROM words w LEFT JOIN matched m ON m.word = w.word GROUP BY w.word), \
             best AS (SELECT m.file_id, m.part, \
             (sum(w.weight) / (SELECT sum(weight) FROM weights))::real AS score \
             FROM matched m JOIN weights w ON w.word = m.word GROUP BY m.file_id, m.part \
             ORDER BY score DESC, m.file_id, m.part LIMIT $4 * 5) \
             SELECT f.id AS file_id, f.name, c.part, c.page, c.heading, c.content, c.scanned, b.score \
             FROM best b JOIN file_chunks c ON c.file_id = b.file_id AND c.part = b.part \
             JOIN files f ON f.id = b.file_id \
             ORDER BY b.score DESC, ts_rank_cd(to_tsvector('simple', c.content), \
             (SELECT string_agg(query::text, ' | ')::tsquery FROM words)) DESC, f.id, c.part \
             LIMIT $4",
        )
        .bind(user.uuid())
        .bind(uuids(files))
        .bind(query)
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.file-chunks.search.failed"))?;
        Ok(rows.into_iter().map(Hit::from).collect())
    }

    async fn read_file(
        &self,
        user: UserId,
        file: FileId,
        start: ReadFrom,
        limit: u32,
    ) -> DomainResult<Vec<FilePassage>> {
        let (part, page) = match start {
            ReadFrom::Part(part) => (Some(part), None),
            ReadFrom::Page(page) => (None, Some(page)),
        };
        let rows: Vec<PassageRow> = sqlx::query_as(
            "SELECT f.id AS file_id, f.name, c.part, c.page, c.heading, c.content, c.scanned \
             FROM file_chunks c JOIN files f ON f.id = c.file_id \
             WHERE f.user_id = $1 AND f.id = $2 \
             AND (COALESCE(c.page, 0), c.part) >= \
             (SELECT COALESCE(first.page, 0), first.part FROM file_chunks first \
              WHERE first.file_id = $2 AND (first.part = $3 OR first.page = $4) \
              ORDER BY first.part LIMIT 1) \
             ORDER BY c.page, c.part LIMIT $5",
        )
        .bind(user.uuid())
        .bind(file.uuid())
        .bind(int(part))
        .bind(int(page))
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.file-chunks.read.failed"))?;
        Ok(rows.into_iter().map(FilePassage::from).collect())
    }

    async fn search_chats(
        &self,
        user: UserId,
        reader: ChatId,
        scope: &ChatScope,
        filter: &ChatFilter,
        limit: u32,
    ) -> DomainResult<Vec<ChatPassage>> {
        let (persona, chats) = match scope {
            ChatScope::Account => (None, None),
            ChatScope::Persona(id) => (Some(*id), None),
            ChatScope::Chats(ids) => (None, Some(ids)),
        };
        let chats: Option<Vec<Uuid>> = chats.map(|ids| ids.iter().map(|id| id.uuid()).collect());
        let rows: Vec<ChatRow> = sqlx::query_as(concat!(
            "WITH q AS (SELECT ",
            any_word!("$8"),
            " AS words) SELECT m.chat_id, c.title, m.id, m.role, m.created_at, m.text_content \
             FROM q, messages m JOIN chats c ON c.id = m.chat_id \
             WHERE m.user_id = $1 AND c.user_id = $1 AND c.id <> $2 \
             AND ($3::uuid IS NULL OR c.persona_id = $3) \
             AND ($4::uuid[] IS NULL OR c.id = ANY($4)) \
             AND ($5::uuid IS NULL OR c.id = $5) \
             AND ($6::timestamptz IS NULL OR m.created_at >= $6) \
             AND ($7::timestamptz IS NULL OR m.created_at < $7) \
             AND m.role IN ('user', 'assistant') AND m.status = 'complete' \
             AND m.text_content <> '' \
             AND ($8::text IS NULL OR to_tsvector('simple', m.text_content) @@ q.words) \
             ORDER BY CASE WHEN $8::text IS NULL THEN 0 \
             ELSE ts_rank_cd(to_tsvector('simple', m.text_content), q.words) END DESC, \
             m.seq DESC LIMIT $9"
        ))
        .bind(user.uuid())
        .bind(reader.uuid())
        .bind(persona.map(PersonaId::uuid))
        .bind(chats)
        .bind(filter.chat.map(ChatId::uuid))
        .bind(filter.after)
        .bind(filter.before)
        .bind(filter.query.as_deref())
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.messages.retrieve.failed"))?;
        rows.into_iter()
            .map(|row| {
                Ok(ChatPassage {
                    chat_id: ChatId::new(row.chat_id),
                    chat_title: row.title,
                    message_id: MessageId::new(row.id),
                    role: text(&row.role, "database.messages.role.invalid")?,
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
        let (everywhere, persona, chats) = note_places(search.scope);
        let filter = search.filter;
        let rows: Vec<NoteEntryRow> = sqlx::query_as(concat!(
            "WITH q AS (SELECT ",
            any_word!("$9"),
            " AS words) SELECT ",
            entry_columns!(),
            " FROM q, notes n JOIN chats c ON c.id = n.chat_id WHERE ",
            searched_notes!(),
            " AND ($9::text IS NULL OR to_tsvector('simple', n.content) @@ q.words) \
             ORDER BY CASE WHEN $9::text IS NULL THEN 0 \
             ELSE ts_rank_cd(to_tsvector('simple', n.content), q.words) END DESC, \
             n.ends_at DESC, n.id DESC LIMIT $10"
        ))
        .bind(user.uuid())
        .bind(search.reader.uuid())
        .bind(everywhere)
        .bind(persona)
        .bind(chats)
        .bind(filter.chat.map(ChatId::uuid))
        .bind(filter.after)
        .bind(filter.before)
        .bind(filter.query.as_deref())
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.notes.search.failed"))?;
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
    }

    async fn has_notes(&self, user: UserId, chat: ChatId) -> DomainResult<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM notes WHERE chat_id = $1 AND user_id = $2 AND NOT deleted)",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.notes.exist.failed"))
    }
}

/// Stores pieces of a file, in order, after its first `after`.
pub(crate) async fn insert_pieces(
    tx: &mut Transaction<'_, Postgres>,
    file: FileId,
    after: i32,
    pieces: &[Piece],
    key: &'static str,
) -> DomainResult<()> {
    let pages: Vec<Option<i32>> = pieces.iter().map(|piece| int(piece.page)).collect();
    let headings: Vec<Option<&str>> = pieces
        .iter()
        .map(|piece| piece.heading.as_deref())
        .collect();
    let texts: Vec<&str> = pieces.iter().map(|piece| piece.text.as_str()).collect();
    let scanned: Vec<bool> = pieces.iter().map(|piece| piece.scanned).collect();
    sqlx::query(
        "INSERT INTO file_chunks (file_id, part, page, heading, content, scanned) \
         SELECT $1, $6 + piece.part::integer, piece.page, piece.heading, piece.content, \
         piece.scanned \
         FROM UNNEST($2::integer[], $3::text[], $4::text[], $5::boolean[]) WITH ORDINALITY \
         AS piece (page, heading, content, scanned, part)",
    )
    .bind(file.uuid())
    .bind(pages)
    .bind(headings)
    .bind(texts)
    .bind(scanned)
    .bind(after)
    .execute(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(())
}

pub(crate) fn uuids(files: &[FileId]) -> Vec<Uuid> {
    files.iter().map(|id| id.uuid()).collect()
}
