//! `DocumentRepository` on Postgres (the reading columns of `files`, `document_pages`,
//! `file_indexes`, and `file_chunks`).

use async_trait::async_trait;
use copilot_core::{
    Document, DocumentRepository, DomainResult, FileId, FileRepository, ReadFailure, Reading,
    StoredFile, UserId,
};
use uuid::Uuid;

use crate::repositories::files::copy_documents;
use crate::repositories::retrieval::insert_pieces;
use crate::repositories::store::{PgStore, failed, int};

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
            } => (i64::try_from(text_bytes).ok(), Some(blank_pages), None),
            Reading::Failed(failure) => (None, None, Some(failure.as_str())),
        };
        let read = outcome.as_ref().ok();
        let page_count = read.and_then(|document| document.page_count);
        let token_estimate = read.and_then(Document::token_estimate);
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let stored = sqlx::query(concat!(
            "UPDATE files f SET text_bytes = $3, blank_pages = $4, read_failure = $5, \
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
            insert_pieces(&mut tx, file.id(), &document.pieces, key).await?;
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
