//! `VectorRepository` on Postgres with pgvector (the `vectors` schema).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::shared::constants::{CHUNK_CHARS, CHUNK_OVERLAP_CHARS};
use copilot_core::{
    ChatId, DomainResult, EmbeddingWork, FileId, FilePassage, FileRepository, Hit, ModelTag,
    NoteEntry, NoteSearch, StoredFile, UserId, VectorRepository,
};
use copilot_records::rows::NoteEntryRow;
use uuid::Uuid;

use crate::repositories::notes::entry_columns;
use crate::repositories::retrieval::{HitRow, PassageRow, note_places, searched_notes, uuids};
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

/// The notes of users who have documents on that model `$1` was not given as they read now, `n`.
macro_rules! unembedded {
    () => {
        "notes n JOIN user_settings s ON s.user_id = n.user_id AND s.documents \
         WHERE NOT n.deleted AND NOT EXISTS (SELECT 1 FROM vectors.notes v \
         WHERE v.note_id = n.id AND v.model_id = $1 \
         AND v.corrected_at IS NOT DISTINCT FROM n.corrected_at)"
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
        let (notes, note_tokens): (i64, i64) = sqlx::query_as(concat!(
            "SELECT count(*), COALESCE(sum(length(n.content) / 4), 0)::bigint FROM ",
            unembedded!()
        ))
        .bind(model.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.vectors.note-work.failed"))?;
        // Neighboring pieces share some text.
        let tokens = u64::try_from(tokens).unwrap_or_default() * CHUNK_CHARS as u64
            / (CHUNK_CHARS - CHUNK_OVERLAP_CHARS) as u64;
        Ok(EmbeddingWork {
            files: u64::try_from(files).unwrap_or_default(),
            notes: u64::try_from(notes).unwrap_or_default(),
            tokens: tokens + u64::try_from(note_tokens).unwrap_or_default(),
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

    async fn unembedded_notes(
        &self,
        model: ModelTag,
        last: Option<UserId>,
        limit: usize,
    ) -> DomainResult<Vec<NoteEntry>> {
        let key = "database.vectors.unembedded-notes.failed";
        let user: Option<Uuid> = sqlx::query_scalar(concat!(
            "SELECT n.user_id FROM ",
            unembedded!(),
            " ORDER BY COALESCE(n.user_id <= $2, false), n.user_id LIMIT 1"
        ))
        .bind(model.uuid())
        .bind(last.map(UserId::uuid))
        .fetch_optional(self.pool())
        .await
        .map_err(failed(key))?;
        let Some(user) = user.map(UserId::new) else {
            return Ok(Vec::new());
        };
        let rows: Vec<NoteEntryRow> = sqlx::query_as(concat!(
            "SELECT ",
            entry_columns!(),
            " FROM chats c JOIN (SELECT n.* FROM ",
            unembedded!(),
            " AND n.user_id = $2 ORDER BY n.id LIMIT $3) n ON n.chat_id = c.id ORDER BY n.id"
        ))
        .bind(model.uuid())
        .bind(user.uuid())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(self.pool())
        .await
        .map_err(failed(key))?;
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
    }

    async fn store_note_vectors(
        &self,
        model: ModelTag,
        notes: &[NoteEntry],
        vectors: &[Option<Vec<f32>>],
    ) -> DomainResult<()> {
        let ids: Vec<Uuid> = notes.iter().map(|entry| entry.note.id.uuid()).collect();
        let corrected: Vec<Option<DateTime<Utc>>> =
            notes.iter().map(|entry| entry.note.corrected_at).collect();
        let vectors: Vec<Option<String>> = vectors
            .iter()
            .map(|vector| vector.as_deref().map(written))
            .collect();
        // The locks hold off a deleted note and a changed model until the rows are in.
        sqlx::query(
            "WITH given AS (SELECT note_id, corrected_at, embedding \
             FROM UNNEST($2::uuid[], $3::timestamptz[], $4::text[]) \
             AS given (note_id, corrected_at, embedding)), \
             model AS (SELECT id FROM vectors.models WHERE id = $1 FOR KEY SHARE), \
             kept AS (SELECT id FROM notes WHERE id = ANY($2) FOR KEY SHARE) \
             INSERT INTO vectors.notes (corrected_at, note_id, model_id, embedding) \
             SELECT g.corrected_at, k.id, m.id, g.embedding::halfvec \
             FROM given g JOIN kept k ON k.id = g.note_id CROSS JOIN model m \
             ON CONFLICT (note_id) DO UPDATE SET corrected_at = EXCLUDED.corrected_at, \
             model_id = EXCLUDED.model_id, embedding = EXCLUDED.embedding",
        )
        .bind(model.uuid())
        .bind(ids)
        .bind(corrected)
        .bind(vectors)
        .execute(self.pool())
        .await
        .map_err(failed("database.vectors.insert-notes.failed"))?;
        Ok(())
    }

    async fn any_note_vector(&self, model: ModelTag, user: UserId) -> DomainResult<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM vectors.notes v JOIN notes n ON n.id = v.note_id \
             WHERE n.user_id = $1 AND NOT n.deleted AND v.model_id = $2 \
             AND v.embedding IS NOT NULL)",
        )
        .bind(user.uuid())
        .bind(model.uuid())
        .fetch_one(self.pool())
        .await
        .map_err(failed("database.vectors.any-note.failed"))
    }

    async fn nearest_notes(
        &self,
        model: ModelTag,
        user: UserId,
        search: &NoteSearch<'_>,
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let (everywhere, project, chats) = note_places(search.scope);
        let rows: Vec<NoteEntryRow> = sqlx::query_as(concat!(
            "SELECT ",
            entry_columns!(),
            " FROM vectors.notes v JOIN notes n ON n.id = v.note_id \
             AND n.corrected_at IS NOT DISTINCT FROM v.corrected_at \
             JOIN chats c ON c.id = n.chat_id WHERE ",
            searched_notes!(),
            " AND v.model_id = $9 AND v.embedding IS NOT NULL \
             ORDER BY v.embedding <=> $10::halfvec, n.id DESC LIMIT $11"
        ))
        .bind(user.uuid())
        .bind(search.reader.uuid())
        .bind(everywhere)
        .bind(project)
        .bind(chats)
        .bind(search.filter.chat.map(ChatId::uuid))
        .bind(search.filter.after)
        .bind(search.filter.before)
        .bind(model.uuid())
        .bind(written(vector))
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.vectors.search-notes.failed"))?;
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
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
