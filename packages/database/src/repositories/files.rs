//! `FileRepository` on Postgres (`files`, `file_contents`). A file's row and its bytes are
//! written in one transaction; the bytes are read only by `content`, never with the metadata.

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DocumentPage, DomainError, DomainResult, FileId, FileOwner, FileRepository, ProjectId,
    Reading, StoredFile, StoredFileParts, UserId,
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed, text, uint};

const FILE_COLUMNS: &str = "created_at, size_bytes, text_bytes, token_estimate, page_count, blank_pages, \
     unscanned_pages, id, user_id, project_id, chat_id, included, scan_requested, name, \
     media_type, read_failure, sha256";

#[derive(sqlx::FromRow)]
struct FileRow {
    created_at: DateTime<Utc>,
    size_bytes: i64,
    text_bytes: Option<i64>,
    token_estimate: i32,
    page_count: Option<i32>,
    blank_pages: Option<i32>,
    unscanned_pages: Option<i32>,
    id: Uuid,
    user_id: Uuid,
    project_id: Option<Uuid>,
    chat_id: Option<Uuid>,
    included: bool,
    scan_requested: bool,
    name: String,
    media_type: String,
    read_failure: Option<String>,
    sha256: Vec<u8>,
}

/// A stored value the `CHECK` constraints should have refused.
fn corrupt(key: &'static str) -> DomainError {
    DomainError::Internal {
        key: key.to_owned(),
        source: None,
    }
}

impl TryFrom<FileRow> for StoredFile {
    type Error = DomainError;

    fn try_from(row: FileRow) -> DomainResult<Self> {
        let owner = match (row.project_id, row.chat_id) {
            (Some(project), None) => FileOwner::Project(ProjectId::new(project)),
            (None, Some(chat)) => FileOwner::Chat(ChatId::new(chat)),
            _ => return Err(corrupt("database.files.owner.invalid")),
        };
        let sha256 = <[u8; 32]>::try_from(row.sha256.as_slice())
            .map_err(|_| corrupt("database.files.sha256.invalid"))?;
        let reading = match (row.text_bytes, row.read_failure) {
            (Some(bytes), None) => Some(Reading::Ready {
                text_bytes: u64::try_from(bytes)
                    .map_err(|_| corrupt("database.files.text-bytes.invalid"))?,
                blank_pages: uint(row.blank_pages).unwrap_or_default(),
                unscanned_pages: uint(row.unscanned_pages).unwrap_or_default(),
                scan_requested: row.scan_requested,
            }),
            (None, Some(failure)) => Some(Reading::Failed(text(
                &failure,
                "database.files.read-failure.invalid",
            )?)),
            (None, None) => None,
            (Some(_), Some(_)) => return Err(corrupt("database.files.reading.invalid")),
        };
        Ok(Self::restore(StoredFileParts {
            id: FileId::new(row.id),
            user_id: UserId::new(row.user_id),
            owner,
            name: row.name,
            media_type: row.media_type,
            size_bytes: u64::try_from(row.size_bytes)
                .map_err(|_| corrupt("database.files.size-bytes.invalid"))?,
            sha256,
            token_estimate: uint(Some(row.token_estimate))
                .ok_or_else(|| corrupt("database.files.token-estimate.invalid"))?,
            page_count: uint(row.page_count),
            included: row.included,
            reading,
            created_at: row.created_at,
        }))
    }
}

/// The `project_id` and `chat_id` columns of an owner.
fn columns(owner: FileOwner) -> (Option<Uuid>, Option<Uuid>) {
    match owner {
        FileOwner::Project(project) => (Some(project.uuid()), None),
        FileOwner::Chat(chat) => (None, Some(chat.uuid())),
    }
}

/// The bytes `user` stores, under a lock held until `tx` ends: one write of the user at a time
/// checks the quota and inserts, so writes at once cannot all fit the same room. The two-key
/// form keeps clear of the single-key locks that sqlx and rsauth take.
pub(crate) async fn lock_storage(
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    key: &'static str,
) -> DomainResult<u64> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtext('copilot.files.quota'), hashtext($1::text))",
    )
    .bind(user.uuid())
    .execute(&mut **tx)
    .await
    .map_err(failed(key))?;
    let used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(size_bytes + COALESCE(text_bytes, 0)), 0)::bigint FROM files WHERE user_id = $1",
    )
    .bind(user.uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(u64::try_from(used).unwrap_or_default())
}

/// Gives files (`copies`) what was read from other files of the same bytes (`sources`, in the same
/// order), so nothing is read twice.
pub(crate) async fn copy_documents(
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    sources: &[Uuid],
    copies: &[Uuid],
    key: &'static str,
) -> DomainResult<()> {
    for statement in COPIED_DOCUMENT {
        sqlx::query(statement)
            .bind(user.uuid())
            .bind(sources)
            .bind(copies)
            .execute(&mut **tx)
            .await
            .map_err(failed(key))?;
    }
    Ok(())
}

/// Each takes the user, the sources, and the copies. The files are locked by the first.
const COPIED_DOCUMENT: [&str; 4] = [
    "UPDATE files f SET text_bytes = s.text_bytes, blank_pages = s.blank_pages, \
     unscanned_pages = s.unscanned_pages, scan_requested = s.scan_requested, \
     page_count = s.page_count, token_estimate = s.token_estimate, read_failure = s.read_failure \
     FROM UNNEST($2::uuid[], $3::uuid[]) AS pairs (source, copy), files s \
     WHERE f.id = pairs.copy AND s.id = pairs.source AND f.user_id = $1 AND s.user_id = $1 \
     AND num_nonnulls(s.text_bytes, s.read_failure) = 1",
    "INSERT INTO document_pages (file_id, page, scanned, content) \
     SELECT f.id, p.page, p.scanned, p.content FROM UNNEST($2::uuid[], $3::uuid[]) AS pairs (source, copy) \
     JOIN document_pages p ON p.file_id = pairs.source \
     JOIN files f ON f.id = pairs.copy AND f.user_id = $1",
    "INSERT INTO file_indexes (file_id, created_at) \
     SELECT f.id, i.created_at FROM UNNEST($2::uuid[], $3::uuid[]) AS pairs (source, copy) \
     JOIN file_indexes i ON i.file_id = pairs.source \
     JOIN files f ON f.id = pairs.copy AND f.user_id = $1",
    "INSERT INTO file_chunks (file_id, part, page, scanned, heading, content) \
     SELECT f.id, c.part, c.page, c.scanned, c.heading, c.content \
     FROM UNNEST($2::uuid[], $3::uuid[]) AS pairs (source, copy) \
     JOIN file_chunks c ON c.file_id = pairs.source \
     JOIN files f ON f.id = pairs.copy AND f.user_id = $1",
];

#[async_trait]
impl FileRepository for PgStore {
    async fn list(&self, user: UserId, owner: FileOwner) -> DomainResult<Vec<StoredFile>> {
        let (column, id) = match owner {
            FileOwner::Project(project) => ("project_id", project.uuid()),
            FileOwner::Chat(chat) => ("chat_id", chat.uuid()),
        };
        let sql = format!(
            "SELECT {FILE_COLUMNS} FROM files WHERE {column} = $1 AND user_id = $2 \
             ORDER BY created_at, id"
        );
        let rows: Vec<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(user.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.files.list.failed"))?;
        rows.into_iter().map(StoredFile::try_from).collect()
    }

    async fn get(&self, user: UserId, id: FileId) -> DomainResult<Option<StoredFile>> {
        let sql = format!("SELECT {FILE_COLUMNS} FROM files WHERE id = $1 AND user_id = $2");
        let row: Option<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.files.get.failed"))?;
        row.map(StoredFile::try_from).transpose()
    }

    async fn create(&self, file: &StoredFile, bytes: Bytes, quota: u64) -> DomainResult<bool> {
        let key = "database.files.create.failed";
        let (project, chat) = columns(file.owner());
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let used = lock_storage(&mut tx, file.user_id(), key).await?;
        if used.saturating_add(file.size_bytes()) > quota {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO files (created_at, size_bytes, token_estimate, page_count, id, user_id, \
             project_id, chat_id, included, name, media_type, sha256) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(file.created_at())
        .bind(i64::try_from(file.size_bytes()).unwrap_or(i64::MAX))
        .bind(i32::try_from(file.token_estimate()).unwrap_or(i32::MAX))
        .bind(
            file.page_count()
                .map(|pages| i32::try_from(pages).unwrap_or(i32::MAX)),
        )
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .bind(project)
        .bind(chat)
        .bind(file.included())
        .bind(file.name())
        .bind(file.media_type())
        .bind(file.sha256().as_slice())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        sqlx::query("INSERT INTO file_contents (file_id, bytes) VALUES ($1, $2)")
            .bind(file.id().uuid())
            .bind(bytes.as_ref())
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn content(&self, user: UserId, id: FileId) -> DomainResult<Option<Bytes>> {
        let bytes: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT c.bytes FROM file_contents c JOIN files f ON f.id = c.file_id \
             WHERE c.file_id = $1 AND f.user_id = $2",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.files.content.failed"))?;
        Ok(bytes.map(Bytes::from))
    }

    async fn piece(
        &self,
        user: UserId,
        id: FileId,
        offset: u64,
        len: u64,
    ) -> DomainResult<Option<Bytes>> {
        let invalid = || DomainError::validation("The range is out of bounds.");
        // Files are at most 1,000 MB, within `integer` (the type `substring` takes).
        let start = i32::try_from(offset)
            .ok()
            .and_then(|offset| offset.checked_add(1));
        let (Some(start), Ok(len)) = (start, i32::try_from(len)) else {
            return Err(invalid());
        };
        // `file_contents.bytes` is stored uncompressed (`STORAGE EXTERNAL`), so Postgres reads
        // only the TOAST chunks of the piece.
        let bytes: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT substring(c.bytes FROM $3 FOR $4) FROM file_contents c \
             JOIN files f ON f.id = c.file_id WHERE c.file_id = $1 AND f.user_id = $2",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(start)
        .bind(len)
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.files.piece.failed"))?;
        Ok(bytes.map(Bytes::from))
    }

    async fn update(&self, file: &StoredFile) -> DomainResult<()> {
        sqlx::query("UPDATE files SET name = $3, included = $4 WHERE id = $1 AND user_id = $2")
            .bind(file.id().uuid())
            .bind(file.user_id().uuid())
            .bind(file.name())
            .bind(file.included())
            .execute(self.pool())
            .await
            .map_err(failed("database.files.update.failed"))?;
        Ok(())
    }

    async fn move_to(&self, user: UserId, ids: &[FileId], project: ProjectId) -> DomainResult<()> {
        let ids: Vec<Uuid> = ids.iter().map(|id| id.uuid()).collect();
        // The composite key `(project_id, user_id)` refuses a project of another user.
        sqlx::query(
            "UPDATE files SET project_id = $3, chat_id = NULL \
             WHERE id = ANY($1) AND user_id = $2",
        )
        .bind(&ids)
        .bind(user.uuid())
        .bind(project.uuid())
        .execute(self.pool())
        .await
        .map_err(failed("database.files.move.failed"))?;
        Ok(())
    }

    async fn delete(&self, user: UserId, id: FileId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM files WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.files.delete.failed"))?
            .rows_affected();
        Ok(deleted > 0)
    }

    async fn pages(&self, user: UserId, id: FileId) -> DomainResult<Vec<DocumentPage>> {
        let rows: Vec<(i32, bool, String)> = sqlx::query_as(
            "SELECT p.page, p.scanned, p.content FROM document_pages p JOIN files f ON f.id = p.file_id \
             WHERE p.file_id = $1 AND f.user_id = $2 AND p.content <> '' ORDER BY p.page",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.document-pages.list.failed"))?;
        Ok(rows
            .into_iter()
            .map(|(page, scanned, text)| DocumentPage {
                page: u32::try_from(page).unwrap_or_default(),
                text,
                scanned,
            })
            .collect())
    }

    async fn usage(&self, user: UserId) -> DomainResult<u64> {
        let used: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(size_bytes + COALESCE(text_bytes, 0)), 0)::bigint FROM files WHERE user_id = $1",
        )
        .bind(user.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.files.usage.failed"))?;
        Ok(u64::try_from(used).unwrap_or_default())
    }
}
