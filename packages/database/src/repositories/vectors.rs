//! `VectorRepository` on Postgres with pgvector (the `vectors` schema).

use async_trait::async_trait;
use copilot_core::shared::constants::{CHUNK_CHARS, CHUNK_OVERLAP_CHARS};
use copilot_core::{
    DomainResult, EmbeddingWork, FileId, FilePassage, FileRepository, Hit, ModelTag, StoredFile,
    UserId, VectorRepository,
};
use uuid::Uuid;

use crate::repositories::retrieval::{HitRow, PassageRow, uuids};
use crate::repositories::store::{PgStore, failed};

/// The files a search reads (`RetrievalService::files`) of users who have documents on, `f`.
/// Project files in every prompt are not searched, so the service never gets them.
macro_rules! wanted {
    () => {
        "files f JOIN user_settings s ON s.user_id = f.user_id AND s.documents \
         WHERE f.read_failure IS NULL AND NOT (f.project_id IS NOT NULL AND f.included) AND f.media_type IN ('text/plain', 'text/markdown', \
         'application/pdf', \
         'application/vnd.openxmlformats-officedocument.wordprocessingml.document')"
    };
}

/// The first file of the next user after `$1`.
macro_rules! next {
    ($condition:literal) => {
        concat!(
            "SELECT f.id, f.user_id FROM ",
            wanted!(),
            " AND ",
            $condition,
            " ORDER BY COALESCE(f.user_id <= $1, false), f.user_id, f.created_at, f.id LIMIT 1"
        )
    };
}

impl PgStore {
    async fn found(&self, row: Option<(Uuid, Uuid)>) -> DomainResult<Option<StoredFile>> {
        match row {
            Some((id, user)) => FileRepository::get(self, UserId::new(user), FileId::new(id)).await,
            None => Ok(None),
        }
    }
}

#[async_trait]
impl VectorRepository for PgStore {
    async fn confirmed(&self, model: ModelTag) -> DomainResult<bool> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vectors.models WHERE id = $1)")
            .bind(model.uuid())
            .fetch_one(self.pool())
            .await
            .map_err(failed("database.vectors.confirmed.failed"))
    }

    async fn confirm(&self, model: ModelTag) -> DomainResult<()> {
        let key = "database.vectors.confirm.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        sqlx::query("DELETE FROM vectors.models WHERE id <> $1")
            .bind(model.uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        sqlx::query(
            "INSERT INTO vectors.models (confirmed_at, id) VALUES ($1, $2) \
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(self.now())
        .bind(model.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))
    }

    async fn work(&self, model: ModelTag) -> DomainResult<EmbeddingWork> {
        let (files, tokens): (i64, i64) = sqlx::query_as(concat!(
            "SELECT count(*), COALESCE(sum(COALESCE(f.text_bytes / 4, f.token_estimate)), 0)::bigint \
             FROM ",
            wanted!(),
            " AND NOT EXISTS (SELECT 1 FROM vectors.files v \
             WHERE v.file_id = f.id AND v.model_id = $1)"
        ))
        .bind(model.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.vectors.work.failed"))?;
        // Neighboring pieces share some text.
        let tokens = u64::try_from(tokens).unwrap_or_default() * CHUNK_CHARS as u64
            / (CHUNK_CHARS - CHUNK_OVERLAP_CHARS) as u64;
        Ok(EmbeddingWork {
            files: u64::try_from(files).unwrap_or_default(),
            tokens,
        })
    }

    async fn unindexed_text(&self, last: Option<UserId>) -> DomainResult<Option<StoredFile>> {
        let row = sqlx::query_as(next!(
            "f.media_type LIKE 'text/%' \
             AND NOT EXISTS (SELECT 1 FROM file_indexes i WHERE i.file_id = f.id)"
        ))
        .bind(last.map(UserId::uuid))
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.vectors.unindexed.failed"))?;
        self.found(row).await
    }

    async fn unfinished(
        &self,
        model: ModelTag,
        last: Option<UserId>,
    ) -> DomainResult<Option<StoredFile>> {
        let row = sqlx::query_as(next!(
            "EXISTS (SELECT 1 FROM file_indexes i WHERE i.file_id = f.id) \
             AND NOT EXISTS (SELECT 1 FROM vectors.files v \
             WHERE v.file_id = f.id AND v.model_id = $2)"
        ))
        .bind(last.map(UserId::uuid))
        .bind(model.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.vectors.unfinished.failed"))?;
        self.found(row).await
    }

    async fn reuse_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<bool> {
        let key = "database.vectors.reuse.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // The name is part of what the model saw, so another name is another vector. The text of a
        // scan can differ from one reading to the next.
        let source: Option<Uuid> = sqlx::query_scalar(
            "SELECT o.id FROM files o JOIN vectors.files v ON v.file_id = o.id AND v.model_id = $1 \
             WHERE o.user_id = $2 AND o.sha256 = $3 AND o.media_type = $4 AND o.name = $5 \
             AND o.id <> $6 AND NOT EXISTS (SELECT 1 FROM file_chunks c \
             LEFT JOIN file_chunks s ON s.file_id = o.id AND s.part = c.part AND s.content = c.content \
             WHERE c.file_id = $6 AND s.part IS NULL) ORDER BY o.id LIMIT 1 FOR SHARE OF o",
        )
        .bind(model.uuid())
        .bind(file.user_id().uuid())
        .bind(file.sha256().as_slice())
        .bind(file.media_type())
        .bind(file.name())
        .bind(file.id().uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        let Some(source) = source else {
            return Ok(false);
        };
        sqlx::query(
            "INSERT INTO vectors.chunks (part, file_id, model_id, embedding) \
             SELECT c.part, c.file_id, v.model_id, v.embedding FROM vectors.chunks v \
             JOIN file_chunks c ON c.file_id = $3 AND c.part = v.part \
             WHERE v.file_id = $2 AND v.model_id = $1 ON CONFLICT (file_id, part) DO NOTHING",
        )
        .bind(model.uuid())
        .bind(source)
        .bind(file.id().uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        sqlx::query(FINISH)
            .bind(model.uuid())
            .bind(file.id().uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn missing(
        &self,
        model: ModelTag,
        file: &StoredFile,
        limit: usize,
    ) -> DomainResult<Vec<FilePassage>> {
        let rows: Vec<PassageRow> = sqlx::query_as(
            "SELECT f.id AS file_id, f.name, c.part, c.page, c.heading, c.content, c.scanned \
             FROM file_chunks c JOIN files f ON f.id = c.file_id \
             WHERE f.id = $1 AND f.user_id = $2 AND NOT EXISTS (SELECT 1 FROM vectors.chunks v \
             WHERE v.file_id = c.file_id AND v.part = c.part AND v.model_id = $3) \
             ORDER BY c.part LIMIT $4",
        )
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .bind(model.uuid())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.vectors.missing.failed"))?;
        Ok(rows.into_iter().map(FilePassage::from).collect())
    }

    async fn store_vectors(
        &self,
        model: ModelTag,
        file: &StoredFile,
        vectors: &[(u32, Option<Vec<f32>>)],
    ) -> DomainResult<()> {
        let parts: Vec<i32> = vectors
            .iter()
            .map(|(part, _)| i32::try_from(*part).unwrap_or(i32::MAX))
            .collect();
        let vectors: Vec<Option<String>> = vectors
            .iter()
            .map(|(_, vector)| vector.as_deref().map(written))
            .collect();
        // The locks hold off a deleted file and a changed model until the rows are in.
        sqlx::query(
            "WITH given AS (SELECT part, embedding \
             FROM UNNEST($3::integer[], $4::text[]) AS given (part, embedding)), \
             model AS (SELECT id FROM vectors.models WHERE id = $1 FOR KEY SHARE), \
             pieces AS (SELECT c.file_id, c.part FROM file_chunks c JOIN files f ON f.id = c.file_id \
             WHERE f.id = $2 AND f.user_id = $5 AND c.part = ANY($3) FOR KEY SHARE) \
             INSERT INTO vectors.chunks (part, file_id, model_id, embedding) \
             SELECT p.part, p.file_id, m.id, g.embedding::halfvec \
             FROM given g JOIN pieces p ON p.part = g.part CROSS JOIN model m \
             ON CONFLICT (file_id, part) DO NOTHING",
        )
        .bind(model.uuid())
        .bind(file.id().uuid())
        .bind(parts)
        .bind(vectors)
        .bind(file.user_id().uuid())
        .execute(self.pool())
        .await
        .map_err(failed("database.vectors.insert.failed"))?;
        Ok(())
    }

    async fn finish_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<()> {
        sqlx::query(FINISH)
            .bind(model.uuid())
            .bind(file.id().uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.vectors.finish.failed"))?;
        Ok(())
    }

    async fn any_vector(
        &self,
        model: ModelTag,
        user: UserId,
        files: &[FileId],
    ) -> DomainResult<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM vectors.chunks v JOIN files f ON f.id = v.file_id \
             WHERE f.user_id = $1 AND f.id = ANY($2) AND v.model_id = $3 \
             AND v.embedding IS NOT NULL)",
        )
        .bind(user.uuid())
        .bind(uuids(files))
        .bind(model.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.vectors.any.failed"))
    }

    async fn nearest(
        &self,
        model: ModelTag,
        user: UserId,
        files: &[FileId],
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        // The text is read for the few that are left.
        let rows: Vec<HitRow> = sqlx::query_as(
            "SELECT f.id AS file_id, f.name, c.part, c.page, c.heading, c.content, c.scanned, \
             (1 - near.distance)::real AS score \
             FROM (SELECT v.file_id, v.part, v.embedding <=> $4::halfvec AS distance \
             FROM vectors.chunks v JOIN files owned ON owned.id = v.file_id \
             WHERE owned.user_id = $1 AND owned.id = ANY($2) AND v.model_id = $3 \
             AND v.embedding IS NOT NULL ORDER BY distance, v.file_id, v.part LIMIT $5) near \
             JOIN files f ON f.id = near.file_id \
             JOIN file_chunks c ON c.file_id = near.file_id AND c.part = near.part \
             ORDER BY near.distance, near.file_id, near.part",
        )
        .bind(user.uuid())
        .bind(uuids(files))
        .bind(model.uuid())
        .bind(written(vector))
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.vectors.search.failed"))?;
        Ok(rows.into_iter().map(Hit::from).collect())
    }
}

/// Marks file `$2` as finished for model `$1`, if both are still there.
const FINISH: &str = "INSERT INTO vectors.files (file_id, model_id) \
     SELECT f.id, m.id FROM files f, vectors.models m WHERE f.id = $2 AND m.id = $1 \
     FOR KEY SHARE ON CONFLICT (file_id) DO UPDATE SET model_id = EXCLUDED.model_id";

/// A vector as pgvector reads it.
fn written(vector: &[f32]) -> String {
    let numbers: Vec<String> = vector.iter().map(f32::to_string).collect();
    format!("[{}]", numbers.join(","))
}
