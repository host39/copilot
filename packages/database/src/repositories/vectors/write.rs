//! Only the model and the still-present rows it saw can accept a result.
//! A copied embedding must be opened and sealed for its new owner and row.

use chrono::{DateTime, Utc};
use copilot_core::{DomainError, DomainResult, ModelTag, NoteEntry, StoredFile, UserId};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::scan;
use crate::repositories::store::{PgStore, failed};
use crate::repositories::vectors::vector::encode;
use crate::repositories::vectors::{CHUNKS, EMBEDDING, FINISH, NOTES, PAGE};

fn seal(
    store: &PgStore,
    owner: UserId,
    table: &'static str,
    id: Uuid,
    values: Option<&[f32]>,
) -> DomainResult<Option<Vec<u8>>> {
    values
        .map(|values| {
            let bytes = encode(values).map_err(|_| {
                DomainError::internal("database.vectors.invalid", "Invalid embedding.")
            })?;
            store
                .content(owner, table, id)
                .seal_bytes(EMBEDDING, &bytes)
        })
        .transpose()
}

#[derive(Default)]
struct Chunks {
    ids: Vec<Uuid>,
    parts: Vec<i32>,
    embeddings: Vec<Option<Vec<u8>>>,
}

impl Chunks {
    fn push(&mut self, id: Uuid, part: i32, sealed: Option<Vec<u8>>) {
        self.ids.push(id);
        self.parts.push(part);
        self.embeddings.push(sealed);
    }

    async fn insert(
        self,
        tx: &mut Transaction<'_, Postgres>,
        model: ModelTag,
        file: &StoredFile,
    ) -> DomainResult<()> {
        sqlx::query(
            "WITH given AS (SELECT * FROM UNNEST($4::uuid[], $5::integer[], $6::bytea[]) \
             AS g(id, part, sealed)), \
             model AS (SELECT id FROM vectors.models WHERE id = $1 FOR KEY SHARE), \
             pieces AS (SELECT c.file_id, c.part, f.user_id FROM file_chunks c JOIN files f ON f.id = c.file_id \
             WHERE f.id = $2 AND f.user_id = $3 AND c.part = ANY($5) FOR KEY SHARE) \
             INSERT INTO vectors.chunks (id, part, user_id, file_id, model_id, embedding_sealed) \
             SELECT g.id, p.part, p.user_id, p.file_id, m.id, g.sealed \
             FROM given g JOIN pieces p ON p.part = g.part CROSS JOIN model m \
             ON CONFLICT (file_id, part) DO NOTHING",
        )
        .bind(model.uuid())
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .bind(self.ids)
        .bind(self.parts)
        .bind(self.embeddings)
        .execute(&mut **tx)
        .await
        .map_err(failed("database.vectors.insert.failed"))?;
        Ok(())
    }
}

pub(super) async fn chunks(
    store: &PgStore,
    model: ModelTag,
    file: &StoredFile,
    vectors: &[(u32, Option<Vec<f32>>)],
) -> DomainResult<()> {
    let key = "database.vectors.insert.failed";
    let mut tx = store.pool().begin().await.map_err(failed(key))?;
    for page in vectors.chunks(PAGE) {
        let mut batch = Chunks::default();
        for (part, vector) in page {
            let id = Uuid::now_v7();
            let sealed = seal(store, file.user_id(), CHUNKS, id, vector.as_deref())?;
            batch.push(id, i32::try_from(*part).unwrap_or(i32::MAX), sealed);
        }
        batch.insert(&mut tx, model, file).await?;
    }
    tx.commit().await.map_err(failed(key))
}

pub(super) async fn reuse(
    store: &PgStore,
    model: ModelTag,
    file: &StoredFile,
) -> DomainResult<bool> {
    let key = "database.vectors.reuse.failed";
    let _permit = scan::acquire().await?;
    let mut tx = store.pool().begin().await.map_err(failed(key))?;
    // The model sees the name and the text. A second reading of a scan may differ.
    let source: Option<Uuid> = sqlx::query_scalar(
        "SELECT o.id FROM files o JOIN vectors.files v ON v.file_id = o.id AND v.model_id = $1 \
         JOIN files d ON d.id = $2 AND d.user_id = $3 AND d.user_id = o.user_id \
         WHERE o.sha256 = d.sha256 AND o.media_type = d.media_type AND o.name = d.name \
         AND o.id <> d.id AND NOT EXISTS (SELECT 1 FROM file_chunks c \
         LEFT JOIN file_chunks s ON s.file_id = o.id AND s.part = c.part AND s.content = c.content \
         WHERE c.file_id = d.id AND s.part IS NULL) ORDER BY o.id LIMIT 1 FOR SHARE OF o, d, v",
    )
    .bind(model.uuid())
    .bind(file.id().uuid())
    .bind(file.user_id().uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(failed(key))?;
    let Some(source) = source else {
        tx.commit().await.map_err(failed(key))?;
        return Ok(false);
    };
    let mut after = 0;
    loop {
        let page: Vec<(Uuid, i32, Option<Vec<u8>>)> = sqlx::query_as(
            "SELECT v.id, v.part, v.embedding_sealed FROM vectors.chunks v \
             JOIN file_chunks c ON c.file_id = $4 AND c.part = v.part \
             WHERE v.model_id = $1 AND v.file_id = $2 AND v.user_id = $3 AND v.part > $5 \
             ORDER BY v.part LIMIT $6",
        )
        .bind(model.uuid())
        .bind(source)
        .bind(file.user_id().uuid())
        .bind(file.id().uuid())
        .bind(after)
        .bind(PAGE as i64)
        .fetch_all(&mut *tx)
        .await
        .map_err(failed(key))?;
        if page.is_empty() {
            break;
        }
        let mut batch = Chunks::default();
        for (old, part, sealed) in page {
            let id = Uuid::now_v7();
            let copy = if let Some(bytes) = sealed {
                let plain = store
                    .content(file.user_id(), CHUNKS, old)
                    .open_bytes(EMBEDDING, &bytes)?;
                Some(
                    store
                        .content(file.user_id(), CHUNKS, id)
                        .seal_bytes(EMBEDDING, &plain)?,
                )
            } else {
                None
            };
            batch.push(id, part, copy);
            after = part;
        }
        batch.insert(&mut tx, model, file).await?;
        tokio::task::yield_now().await;
    }
    sqlx::query(FINISH)
        .bind(model.uuid())
        .bind(file.id().uuid())
        .bind(file.user_id().uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
    tx.commit().await.map_err(failed(key))?;
    Ok(true)
}

pub(super) async fn notes(
    store: &PgStore,
    model: ModelTag,
    notes: &[NoteEntry],
    vectors: &[Option<Vec<f32>>],
) -> DomainResult<()> {
    if notes.len() != vectors.len() {
        return Err(DomainError::internal(
            "database.vectors.invalid",
            "Unexpected embedding count.",
        ));
    }
    let key = "database.vectors.insert-notes.failed";
    let mut tx = store.pool().begin().await.map_err(failed(key))?;
    for (entries, values) in notes.chunks(PAGE).zip(vectors.chunks(PAGE)) {
        let ids: Vec<Uuid> = entries.iter().map(|e| e.note.id.uuid()).collect();
        let owners: Vec<Uuid> = entries.iter().map(|e| e.note.user_id.uuid()).collect();
        let corrected: Vec<Option<DateTime<Utc>>> =
            entries.iter().map(|e| e.note.corrected_at).collect();
        let sealed = entries
            .iter()
            .zip(values)
            .map(|(entry, vector)| {
                let note = &entry.note;
                seal(
                    store,
                    note.user_id,
                    NOTES,
                    note.id.uuid(),
                    vector.as_deref(),
                )
            })
            .collect::<DomainResult<Vec<_>>>()?;
        // A late answer must not replace the vector for a newer correction.
        sqlx::query(
            "WITH given AS (SELECT * FROM UNNEST($2::uuid[], $3::uuid[], $4::timestamptz[], $5::bytea[]) \
             AS g(note_id, user_id, corrected_at, sealed)), \
             model AS (SELECT id FROM vectors.models WHERE id = $1 FOR KEY SHARE), \
             kept AS (SELECT g.* FROM notes n JOIN given g ON n.id = g.note_id AND n.user_id = g.user_id \
             WHERE NOT n.deleted AND n.corrected_at IS NOT DISTINCT FROM g.corrected_at FOR SHARE OF n) \
             INSERT INTO vectors.notes (corrected_at, note_id, user_id, model_id, embedding_sealed) \
             SELECT k.corrected_at, k.note_id, k.user_id, m.id, k.sealed FROM kept k CROSS JOIN model m \
             ON CONFLICT (note_id) DO UPDATE SET corrected_at = EXCLUDED.corrected_at, \
             model_id = EXCLUDED.model_id, embedding_sealed = EXCLUDED.embedding_sealed",
        )
        .bind(model.uuid())
        .bind(ids)
        .bind(owners)
        .bind(corrected)
        .bind(sealed)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
    }
    tx.commit().await.map_err(failed(key))
}
