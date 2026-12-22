//! `DocumentRepository` on Postgres (the reading columns of `files`, `document_pages`,
//! `file_indexes`, and `file_chunks`).

use async_trait::async_trait;
use copilot_core::{
    Document, DocumentPage, DocumentRepository, DomainResult, FileId, FileRepository, Piece,
    ReadFailure, Reading, ScanRepository, StoredFile, UserId,
};
use copilot_records::values::int;
use uuid::Uuid;

use crate::repositories::encryption::changeable;
use crate::repositories::files::copy_documents;
use crate::repositories::retrieval::insert_pieces;
use crate::repositories::store::{PgStore, failed};

/// The predicate of the index `files_unread_idx`.
macro_rules! unread {
    () => {
        "f.media_type IN ('application/pdf', \
         'application/vnd.openxmlformats-officedocument.wordprocessingml.document') \
         AND f.text_bytes IS NULL AND f.read_failure IS NULL"
    };
}

#[async_trait]
impl DocumentRepository for PgStore {
    async fn unread(&self, last: Option<UserId>) -> DomainResult<Option<StoredFile>> {
        let row: Option<(Uuid, Uuid)> = sqlx::query_as(concat!(
            "SELECT f.id, f.user_id FROM files f \
             JOIN user_settings s ON s.user_id = f.user_id AND s.documents WHERE ",
            unread!(),
            " AND ",
            changeable!("f"),
            " ORDER BY COALESCE(f.user_id <= $1, false), f.user_id, f.created_at, f.id LIMIT 1"
        ))
        .bind(last.map(|user| user.uuid()))
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.documents.unread.failed"))?;
        match row {
            Some((id, user)) => FileRepository::get(self, UserId::new(user), FileId::new(id)).await,
            None => Ok(None),
        }
    }

    async fn reuse(&self, file: &StoredFile) -> DomainResult<bool> {
        let key = "database.documents.reuse.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let source: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM files WHERE user_id = $1 AND sha256 = $2 AND media_type = $3 \
             AND num_nonnulls(text_bytes, read_failure) = 1 ORDER BY id LIMIT 1 FOR SHARE",
        )
        .bind(file.user_id().uuid())
        .bind(file.sha256().as_slice())
        .bind(file.media_type())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        let Some(source) = source else {
            return Ok(false);
        };
        let copy = [file.id().uuid()];
        copy_documents(&mut tx, file.user_id(), &[source], &copy, key).await?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn finish(
        &self,
        file: &StoredFile,
        outcome: &Result<Document, ReadFailure>,
    ) -> DomainResult<()> {
        let key = "database.documents.finish.failed";
        let reading = match outcome {
            Ok(document) => document.reading(),
            Err(failure) => Reading::Failed(*failure),
        };
        let (text_bytes, blank_pages, failure) = match reading {
            Reading::Ready {
                text_bytes,
                blank_pages,
                ..
            } => (i64::try_from(text_bytes).ok(), Some(blank_pages), None),
            Reading::Failed(failure) => (None, None, Some(failure.as_str())),
        };
        let read = outcome.as_ref().ok();
        let page_count = read.and_then(|document| document.page_count);
        let token_estimate = read.and_then(Document::token_estimate);
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let stored = sqlx::query(concat!(
            "UPDATE files f SET text_bytes = $3, blank_pages = $4, unscanned_pages = $4, \
             read_failure = $5, \
             page_count = COALESCE($6, f.page_count), \
             token_estimate = COALESCE($7, f.token_estimate) WHERE f.id = $1 AND f.user_id = $2 AND ",
            unread!()
        ))
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .bind(text_bytes)
        .bind(int(blank_pages))
        .bind(failure)
        .bind(int(page_count))
        .bind(int(token_estimate))
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if let Ok(document) = outcome
            && stored > 0
        {
            let numbers: Vec<Option<i32>> = document
                .pages
                .iter()
                .map(|page| int(Some(page.page)))
                .collect();
            let texts: Vec<&str> = document
                .pages
                .iter()
                .map(|page| page.text.as_str())
                .collect();
            sqlx::query(
                "INSERT INTO document_pages (file_id, page, content) \
                 SELECT $1, page, content FROM UNNEST($2::integer[], $3::text[]) \
                 AS pages (page, content)",
            )
            .bind(file.id().uuid())
            .bind(numbers)
            .bind(texts)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
            sqlx::query("INSERT INTO file_indexes (created_at, file_id) VALUES ($1, $2)")
                .bind(self.now())
                .bind(file.id().uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
            insert_pieces(&mut tx, file.id(), 0, &document.pieces, key).await?;
        }
        tx.commit().await.map_err(failed(key))
    }

    async fn forget_failure(&self, file: &StoredFile) -> DomainResult<()> {
        sqlx::query(
            "UPDATE files SET read_failure = NULL \
             WHERE user_id = $1 AND sha256 = $2 AND read_failure IS NOT NULL",
        )
        .bind(file.user_id().uuid())
        .bind(file.sha256().as_slice())
        .execute(self.pool())
        .await
        .map_err(failed("database.documents.forget_failure.failed"))?;
        Ok(())
    }
}

#[async_trait]
impl ScanRepository for PgStore {
    async fn unscanned(
        &self,
        last: Option<UserId>,
        most: u32,
    ) -> DomainResult<Option<(StoredFile, u32)>> {
        let row: Option<(Uuid, Uuid, i32)> = sqlx::query_as(concat!(
            "WITH next AS (SELECT f.id, f.user_id, f.page_count FROM files f \
             JOIN user_settings s ON s.user_id = f.user_id AND s.documents \
             WHERE f.unscanned_pages > 0 AND (f.unscanned_pages <= $2 OR f.scan_requested) AND ",
            changeable!("f"),
            " ORDER BY COALESCE(f.user_id <= $1, false), f.user_id, f.created_at, f.id LIMIT 1) \
             SELECT next.id, next.user_id, number \
             FROM next, generate_series(1, next.page_count) AS number \
             WHERE NOT EXISTS (SELECT 1 FROM document_pages p \
             WHERE p.file_id = next.id AND p.page = number) ORDER BY number LIMIT 1"
        ))
        .bind(last.map(UserId::uuid))
        .bind(int(Some(most)))
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.scans.next.failed"))?;
        let Some((id, user, page)) = row else {
            return Ok(None);
        };
        let file = FileRepository::get(self, UserId::new(user), FileId::new(id)).await?;
        Ok(file.map(|file| (file, u32::try_from(page).unwrap_or_default())))
    }

    async fn known_scan(
        &self,
        last: Option<UserId>,
    ) -> DomainResult<Option<(StoredFile, u32, String)>> {
        let row: Option<(Uuid, Uuid, i32, String)> = sqlx::query_as(concat!(
            "SELECT f.id, f.user_id, p.page, p.content FROM files f \
             JOIN user_settings s ON s.user_id = f.user_id AND s.documents \
             JOIN files same ON same.user_id = f.user_id AND same.sha256 = f.sha256 \
             JOIN LATERAL ( \
               SELECT page, content FROM document_pages WHERE file_id = same.id AND scanned \
               UNION ALL SELECT page, content FROM file_scans WHERE file_id = same.id \
             ) p ON true \
             WHERE f.unscanned_pages > 0 AND NOT EXISTS (SELECT 1 FROM document_pages d \
             WHERE d.file_id = f.id AND d.page = p.page) AND ",
            changeable!("f"),
            " ORDER BY COALESCE(f.user_id <= $1, false), f.user_id, f.created_at, f.id, p.page, \
             same.id LIMIT 1"
        ))
        .bind(last.map(UserId::uuid))
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.scans.known.failed"))?;
        let Some((id, user, page, text)) = row else {
            return Ok(None);
        };
        let file = FileRepository::get(self, UserId::new(user), FileId::new(id)).await?;
        Ok(file.map(|file| (file, u32::try_from(page).unwrap_or_default(), text)))
    }

    async fn finish_scan(
        &self,
        file: &StoredFile,
        page: &DocumentPage,
        pieces: &[Piece],
        text_bytes: u64,
    ) -> DomainResult<()> {
        let key = "database.scans.finish.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let stored = sqlx::query(
            "UPDATE files SET text_bytes = $3, unscanned_pages = unscanned_pages - 1, \
             blank_pages = blank_pages - CASE WHEN $4 THEN 1 ELSE 0 END \
             WHERE id = $1 AND user_id = $2 AND unscanned_pages > 0",
        )
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .bind(i64::try_from(text_bytes).unwrap_or(i64::MAX))
        .bind(!page.text.is_empty())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if stored == 0 {
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO document_pages (file_id, page, scanned, content) VALUES ($1, $2, true, $3)",
        )
        .bind(file.id().uuid())
        .bind(int(Some(page.page)))
        .bind(&page.text)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        if !pieces.is_empty() {
            let last: i32 = sqlx::query_scalar(
                "SELECT COALESCE(max(part), 0) FROM file_chunks WHERE file_id = $1",
            )
            .bind(file.id().uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(failed(key))?;
            insert_pieces(&mut tx, file.id(), last, pieces, key).await?;
            // The new index makes the file one whose pieces do not all have their vector.
            sqlx::query("DELETE FROM file_indexes WHERE file_id = $1")
                .bind(file.id().uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
            sqlx::query("INSERT INTO file_indexes (created_at, file_id) VALUES ($1, $2)")
                .bind(self.now())
                .bind(file.id().uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        tx.commit().await.map_err(failed(key))
    }

    async fn request_scan(&self, file: &StoredFile) -> DomainResult<()> {
        sqlx::query(
            "UPDATE files SET scan_requested = true \
             WHERE id = $1 AND user_id = $2 AND unscanned_pages > 0",
        )
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .execute(self.pool())
        .await
        .map_err(failed("database.scans.request.failed"))?;
        Ok(())
    }
}
