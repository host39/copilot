//! Files, and their content as far as it is on this device.

use std::collections::HashSet;
use std::sync::{MutexGuard, PoisonError};

use async_trait::async_trait;
use bytes::Bytes;
use copilot_core::{
    ChatId, DocumentPage, DomainError, DomainResult, FileId, FileOwner, FileRepository, ProjectId,
    StoredFile, UserId,
};
use copilot_records::rows::FileRow;
use rusqlite::params;
use serde::Deserialize;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, fields, list};
use crate::store::error::StoreResult;

/// Where the content of a file comes from that is not on this device.
#[async_trait]
pub trait FileSource: Send + Sync {
    /// The opened content; `None` when the server has none.
    async fn content(&self, id: FileId) -> DomainResult<Option<Bytes>>;
}

const COPIED_CONTENT: &str = "INSERT INTO file_contents (file_id, sent, bytes) \
     SELECT ?2, false, bytes FROM file_contents WHERE file_id = ?1";

/// What was read from the bytes of a file, for another one with the same: `?1` the file, `?2` the
/// other one.
pub(super) const COPIED_TEXT: [&str; 4] = [
    "INSERT INTO document_pages (file_id, page, scanned, content) \
     SELECT ?2, page, scanned, content FROM document_pages WHERE file_id = ?1",
    "INSERT INTO file_scans (file_id, page, content) \
     SELECT ?2, page, content FROM file_scans WHERE file_id = ?1 ON CONFLICT DO NOTHING",
    "INSERT INTO file_indexes (file_id) SELECT ?2 FROM file_indexes WHERE file_id = ?1",
    "INSERT INTO file_chunks (file_id, part, page, scanned, heading, content) \
     SELECT ?2, part, page, scanned, heading, content FROM file_chunks WHERE file_id = ?1",
];

/// The bytes of `files`, or of all files.
pub(super) fn stored_bytes(
    db: &Db<'_>,
    files: Option<impl IntoIterator<Item = FileId>>,
) -> StoreResult<u64> {
    let sql = "SELECT COALESCE(SUM(size_bytes + COALESCE(text_bytes, 0)), 0) FROM files \
         WHERE ?1 IS NULL OR id IN (SELECT value FROM json_each(?1))";
    let bytes: Option<i64> = db.value(sql, [files.map(list)])?;
    Ok(bytes.unwrap_or_default().unsigned_abs())
}

/// Copies files into a chat. One that is gone is left out.
pub(super) fn copy_files(db: &Db<'_>, chat: Uuid, files: &[(FileId, FileId)]) -> StoreResult<()> {
    for (from, to) in files {
        let sql = "SELECT * FROM files WHERE id = ?1";
        let Some(row) = db.one::<FileRow>(sql, [from.to_string()])? else {
            continue;
        };
        let copy = FileRow {
            id: to.uuid(),
            project_id: None,
            chat_id: Some(chat),
            ..row
        };
        db.insert("files", &fields(copy)?)?;
        for statement in [COPIED_CONTENT].into_iter().chain(COPIED_TEXT) {
            db.execute(statement, [from.to_string(), to.to_string()])?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct PageRow {
    page: u32,
    scanned: bool,
    content: String,
}

impl Store {
    /// The files whose content nobody has.
    pub(super) fn absent(&self) -> MutexGuard<'_, HashSet<FileId>> {
        self.absent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server may have the content now.
    pub fn look_again(&self) {
        self.absent().clear();
    }

    /// Makes sure that the content of a file is on this device, if anyone has it.
    pub(super) async fn fetch(&self, id: FileId) -> DomainResult<()> {
        let key = "device.files.fetch.failed";
        let is_missing: Option<bool> = self
            .read(key, move |db| {
                db.value(
                    "SELECT NOT EXISTS (SELECT 1 FROM file_contents WHERE file_id = f.id) \
                     FROM files f WHERE f.id = ?1",
                    [id.to_string()],
                )
            })
            .await?;
        let Some(source) = self.source.get().filter(|_| is_missing == Some(true)) else {
            return Ok(());
        };
        let Some(bytes) = source.content(id).await? else {
            self.absent().insert(id);
            return Ok(());
        };
        self.write_quietly(key, move |db| {
            // The file may have been deleted, or fetched by another request.
            db.execute(
                "INSERT INTO file_contents (file_id, sent, bytes) \
                 SELECT id, true, ?2 FROM files WHERE id = ?1 ON CONFLICT DO NOTHING",
                params![id.to_string(), bytes.as_ref()],
            )?;
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl FileRepository for Store {
    async fn list(&self, _user: UserId, owner: FileOwner) -> DomainResult<Vec<StoredFile>> {
        let (column, id) = match owner {
            FileOwner::Project(project) => ("project_id", project.to_string()),
            FileOwner::Chat(chat) => ("chat_id", ChatId::to_string(&chat)),
        };
        let rows: Vec<FileRow> = self
            .read("device.files.list.failed", move |db| {
                let sql =
                    format!("SELECT * FROM files WHERE {column} = ?1 ORDER BY created_at, id");
                db.all(&sql, [id])
            })
            .await?;
        rows.into_iter().map(StoredFile::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: FileId) -> DomainResult<Option<StoredFile>> {
        let row: Option<FileRow> = self
            .read("device.files.get.failed", move |db| {
                db.one("SELECT * FROM files WHERE id = ?1", [id.to_string()])
            })
            .await?;
        row.map(StoredFile::try_from).transpose()
    }

    async fn create(&self, file: &StoredFile, bytes: Bytes, quota: u64) -> DomainResult<bool> {
        let (row, size) = (FileRow::from(file), file.size_bytes());
        self.write("device.files.create.failed", move |db| {
            if stored_bytes(db, None::<[_; 0]>)?.saturating_add(size) > quota {
                return Ok(false);
            }
            db.insert("files", &fields(&row)?)?;
            db.execute(
                "INSERT INTO file_contents (file_id, sent, bytes) VALUES (?1, false, ?2)",
                params![row.id.to_string(), bytes.as_ref()],
            )?;
            Ok(true)
        })
        .await
    }

    async fn content(&self, _user: UserId, id: FileId) -> DomainResult<Option<Bytes>> {
        self.fetch(id).await?;
        let bytes: Option<Vec<u8>> = self
            .read("device.files.content.failed", move |db| {
                let sql = "SELECT bytes FROM file_contents WHERE file_id = ?1";
                db.value(sql, [id.to_string()])
            })
            .await?;
        Ok(bytes.map(Bytes::from))
    }

    async fn piece(
        &self,
        _user: UserId,
        id: FileId,
        offset: u64,
        len: u64,
    ) -> DomainResult<Option<Bytes>> {
        let (Ok(offset), Ok(len)) = (u32::try_from(offset), u32::try_from(len)) else {
            return Err(DomainError::validation("The range is out of bounds."));
        };
        self.fetch(id).await?;
        let bytes: Option<Vec<u8>> = self
            .read("device.files.piece.failed", move |db| {
                let sql = "SELECT substr(bytes, ?2, ?3) FROM file_contents WHERE file_id = ?1";
                db.value(sql, params![id.to_string(), i64::from(offset) + 1, len])
            })
            .await?;
        Ok(bytes.map(Bytes::from))
    }

    async fn update(&self, file: &StoredFile) -> DomainResult<()> {
        let row = FileRow::from(file);
        self.write("device.files.update.failed", move |db| {
            db.update("files", "id", &fields(row)?, &["name", "included"])?;
            Ok(())
        })
        .await
    }

    async fn move_to(&self, _user: UserId, ids: &[FileId], project: ProjectId) -> DomainResult<()> {
        let ids = list(ids);
        self.write("device.files.move.failed", move |db| {
            db.execute(
                "UPDATE files SET project_id = ?2, chat_id = NULL \
                 WHERE id IN (SELECT value FROM json_each(?1))",
                [ids, project.to_string()],
            )?;
            Ok(())
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: FileId) -> DomainResult<bool> {
        self.write("device.files.delete.failed", move |db| {
            Ok(db.execute("DELETE FROM files WHERE id = ?1", [id.to_string()])? > 0)
        })
        .await
    }

    async fn pages(&self, _user: UserId, id: FileId) -> DomainResult<Vec<DocumentPage>> {
        let rows: Vec<PageRow> = self
            .read("device.document-pages.list.failed", move |db| {
                db.all(
                    "SELECT * FROM document_pages WHERE file_id = ?1 AND content <> '' \
                     ORDER BY page",
                    [id.to_string()],
                )
            })
            .await?;
        let pages = rows.into_iter().map(|row| DocumentPage {
            page: row.page,
            text: row.content,
            scanned: row.scanned,
        });
        Ok(pages.collect())
    }

    async fn usage(&self, _user: UserId) -> DomainResult<u64> {
        self.read("device.files.usage.failed", |db| {
            stored_bytes(db, None::<[_; 0]>)
        })
        .await
    }
}
