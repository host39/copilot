//! What was read from documents. Each device reads them itself. Only the text of scanned pages goes
//! to the others, because a model was asked for it.

use async_trait::async_trait;
use copilot_core::{
    Document, DocumentPage, DocumentRepository, DomainResult, FileId, FileRepository, Piece,
    ReadFailure, Reading, ScanRepository, StoredFile, UserId,
};
use rusqlite::params;
use serde::Deserialize;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, list};
use crate::store::error::StoreResult;
use crate::store::files::COPIED_TEXT;
use crate::store::retrieval::insert_pieces;

/// The person has documents read.
pub(super) const ON: &str = "EXISTS (SELECT 1 FROM user_settings WHERE documents)";

const UNREAD: &str = "f.media_type IN ('application/pdf', \
     'application/vnd.openxmlformats-officedocument.wordprocessingml.document') \
     AND f.text_bytes IS NULL AND f.read_failure IS NULL";

/// Without the server, only a file whose content is here can be read, so those come first.
pub(super) const NEXT: &str = "f.id NOT IN (SELECT value FROM json_each(?1)) \
     ORDER BY f.id NOT IN (SELECT file_id FROM file_contents), f.created_at, f.id LIMIT 1";

#[derive(Deserialize)]
struct PageRow {
    id: Uuid,
    page: u32,
}

#[derive(Deserialize)]
struct ScanRow {
    id: Uuid,
    page: u32,
    content: String,
}

/// These are part of the file's record, so they are written only when they are others.
fn count(db: &Db<'_>, file: &str, pages: Option<u32>, tokens: Option<u32>) -> StoreResult<()> {
    db.execute(
        "UPDATE files SET page_count = COALESCE(?2, page_count), \
         token_estimate = COALESCE(?3, token_estimate) \
         WHERE id = ?1 AND (page_count IS NOT COALESCE(?2, page_count) \
         OR token_estimate <> COALESCE(?3, token_estimate))",
        params![file, pages, tokens],
    )?;
    Ok(())
}

impl Store {
    /// The file with the id that `sql` gives.
    pub(super) async fn next_file(
        &self,
        key: &'static str,
        sql: String,
    ) -> DomainResult<Option<StoredFile>> {
        let absent = list(self.absent().iter());
        let id: Option<String> = self.read(key, move |db| db.value(&sql, [absent])).await?;
        match id.and_then(|id| Uuid::parse_str(&id).ok()) {
            Some(id) => FileRepository::get(self, self.user, FileId::new(id)).await,
            None => Ok(None),
        }
    }

    /// Any page for the model, not the first one: two devices rarely choose the same.
    async fn unscanned_page(&self, most: u32) -> DomainResult<Option<PageRow>> {
        let absent = list(self.absent().iter());
        self.read("device.scans.next.failed", move |db| {
            let sql = format!(
                "WITH RECURSIVE next AS (SELECT f.id, f.page_count FROM files f \
                 WHERE {ON} AND f.unscanned_pages > 0 \
                 AND (f.unscanned_pages <= ?2 OR f.scan_requested) AND {NEXT}), \
                 pages (id, page, last) AS (SELECT id, 1, page_count FROM next \
                 UNION ALL SELECT id, page + 1, last FROM pages WHERE page < last) \
                 SELECT p.id, p.page FROM pages p \
                 WHERE p.page NOT IN (SELECT page FROM document_pages WHERE file_id = p.id) \
                 AND p.page NOT IN (SELECT page FROM file_scans WHERE file_id = p.id) \
                 ORDER BY random() LIMIT 1"
            );
            db.one(&sql, params![absent, most])
        })
        .await
    }
}

#[async_trait]
impl DocumentRepository for Store {
    async fn unread(&self, _last: Option<UserId>) -> DomainResult<Option<StoredFile>> {
        let sql = format!("SELECT f.id FROM files f WHERE {ON} AND {UNREAD} AND {NEXT}");
        self.next_file("device.documents.unread.failed", sql).await
    }

    async fn reuse(&self, file: &StoredFile) -> DomainResult<bool> {
        let (id, sha256) = (file.id().to_string(), file.sha256().to_vec());
        let media_type = file.media_type().to_owned();
        self.write("device.documents.reuse.failed", move |db| {
            let source: Option<String> = db.value(
                "SELECT id FROM files WHERE sha256 = ?1 AND media_type = ?2 \
                 AND (text_bytes IS NOT NULL OR read_failure IS NOT NULL) ORDER BY id LIMIT 1",
                params![sha256, media_type],
            )?;
            let Some(source) = source else {
                return Ok(false);
            };
            let read = "UPDATE files SET (text_bytes, blank_pages, unscanned_pages, read_failure) \
                 = (SELECT text_bytes, blank_pages, unscanned_pages, read_failure \
                 FROM files WHERE id = ?1) WHERE id = ?2";
            if db.execute(read, [&source, &id])? == 0 {
                return Ok(true);
            }
            let of = |column: &str| {
                let sql = format!("SELECT {column} FROM files WHERE id = ?1");
                db.value::<Option<u32>>(&sql, [&source])
                    .map(Option::flatten)
            };
            count(db, &id, of("page_count")?, of("token_estimate")?)?;
            for statement in COPIED_TEXT {
                db.execute(statement, [&source, &id])?;
            }
            Ok(true)
        })
        .await
    }

    async fn finish(
        &self,
        file: &StoredFile,
        outcome: &Result<Document, ReadFailure>,
    ) -> DomainResult<()> {
        let (id, outcome) = (file.id().to_string(), outcome.clone());
        self.write("device.documents.finish.failed", move |db| {
            let document = match outcome {
                Ok(document) => document,
                Err(failure) => {
                    let sql = format!(
                        "UPDATE files AS f SET read_failure = ?2 WHERE id = ?1 AND {UNREAD}"
                    );
                    db.execute(&sql, [id.as_str(), failure.as_str()])?;
                    return Ok(());
                }
            };
            let Reading::Ready {
                text_bytes,
                blank_pages,
                ..
            } = document.reading()
            else {
                return Ok(());
            };
            let sql = format!(
                "UPDATE files AS f SET text_bytes = ?2, blank_pages = ?3, unscanned_pages = ?3 \
                 WHERE id = ?1 AND {UNREAD}"
            );
            let bytes = i64::try_from(text_bytes).unwrap_or(i64::MAX);
            if db.execute(&sql, params![id, bytes, blank_pages])? == 0 {
                return Ok(());
            }
            count(db, &id, document.page_count, document.token_estimate())?;
            for page in &document.pages {
                db.execute(
                    "INSERT INTO document_pages (file_id, page, scanned, content) \
                     VALUES (?1, ?2, false, ?3)",
                    params![id, page.page, page.text],
                )?;
            }
            db.execute("INSERT INTO file_indexes (file_id) VALUES (?1)", [&id])?;
            insert_pieces(db, &id, 0, &document.pieces)
        })
        .await
    }

    async fn forget_failure(&self, file: &StoredFile) -> DomainResult<()> {
        let sha256 = file.sha256().to_vec();
        self.write_quietly("device.documents.forget-failure.failed", move |db| {
            db.execute(
                "UPDATE files SET read_failure = NULL WHERE sha256 = ?1",
                [sha256],
            )?;
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl ScanRepository for Store {
    /// Another device may just have paid for the page, so its changes are fetched first.
    async fn unscanned(
        &self,
        _last: Option<UserId>,
        most: u32,
    ) -> DomainResult<Option<(StoredFile, u32)>> {
        if self.unscanned_page(most).await?.is_none() {
            return Ok(None);
        }
        self.exchange().await;
        let Some(next) = self.unscanned_page(most).await? else {
            return Ok(None);
        };
        let file = FileRepository::get(self, self.user, FileId::new(next.id)).await?;
        Ok(file.map(|file| (file, next.page)))
    }

    async fn known_scan(
        &self,
        _last: Option<UserId>,
    ) -> DomainResult<Option<(StoredFile, u32, String)>> {
        let row: Option<ScanRow> = self
            .read("device.scans.known.failed", |db| {
                let sql = format!(
                    "SELECT f.id, s.page, s.content FROM files f \
                     JOIN files same ON same.sha256 = f.sha256 \
                     JOIN file_scans s ON s.file_id = same.id \
                     WHERE {ON} AND f.unscanned_pages > 0 AND s.page NOT IN \
                     (SELECT page FROM document_pages WHERE file_id = f.id) \
                     ORDER BY f.created_at, f.id, s.page, same.id LIMIT 1"
                );
                db.one(&sql, [])
            })
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let file = FileRepository::get(self, self.user, FileId::new(row.id)).await?;
        Ok(file.map(|file| (file, row.page, row.content)))
    }

    async fn finish_scan(
        &self,
        file: &StoredFile,
        page: &DocumentPage,
        pieces: &[Piece],
        text_bytes: u64,
    ) -> DomainResult<()> {
        let (id, page, pieces) = (file.id().to_string(), page.clone(), pieces.to_vec());
        self.write("device.scans.finish.failed", move |db| {
            let bytes = i64::try_from(text_bytes).unwrap_or(i64::MAX);
            let stored = db.execute(
                "UPDATE files SET text_bytes = ?2, unscanned_pages = unscanned_pages - 1, \
                 blank_pages = blank_pages - ?3 WHERE id = ?1 AND unscanned_pages > 0",
                params![id, bytes, !page.text.is_empty()],
            )?;
            if stored == 0 {
                return Ok(());
            }
            db.execute(
                "INSERT INTO document_pages (file_id, page, scanned, content) \
                 VALUES (?1, ?2, true, ?3)",
                params![id, page.page, page.text],
            )?;
            db.execute(
                "INSERT INTO file_scans (file_id, page, content) VALUES (?1, ?2, ?3) \
                 ON CONFLICT DO NOTHING",
                params![id, page.page, page.text],
            )?;
            if pieces.is_empty() {
                return Ok(());
            }
            let sql = "SELECT COALESCE(max(part), 0) FROM file_chunks WHERE file_id = ?1";
            let last = db.value(sql, [&id])?.unwrap_or_default();
            // The new pieces have no vectors yet.
            db.execute("DELETE FROM vector_files WHERE file_id = ?1", [&id])?;
            insert_pieces(db, &id, last, &pieces)
        })
        .await
    }

    async fn request_scan(&self, file: &StoredFile) -> DomainResult<()> {
        let id = file.id().to_string();
        self.write_quietly("device.scans.request.failed", move |db| {
            let sql =
                "UPDATE files SET scan_requested = true WHERE id = ?1 AND unscanned_pages > 0";
            db.execute(sql, [id])?;
            Ok(())
        })
        .await
    }
}
