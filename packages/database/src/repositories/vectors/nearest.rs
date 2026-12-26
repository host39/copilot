//! Rank one account under a consistent snapshot. Keep only the best keys.
//! Fetch text in a fresh statement, checking ownership, model and revision again.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainError, DomainResult, FileId, Hit, ModelTag, NoteEntry, NoteSearch, UserId,
};
use copilot_records::rows::NoteEntryRow;
use uuid::Uuid;

use crate::repositories::content::unreadable;
use crate::repositories::notes::{entry_columns, open_entry};
use crate::repositories::retrieval::{PassageRow, note_places, searched_notes, uuids};
use crate::repositories::scan;
use crate::repositories::store::{PgStore, failed};
use crate::repositories::vectors::vector::VectorQuery;
use crate::repositories::vectors::{CHUNKS, EMBEDDING, NOTES, PAGE};

const SNAPSHOT: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";

/// A max heap puts the worst of the retained SQL order keys first.
fn keep<T: Ord>(best: &mut BinaryHeap<T>, key: T, limit: u32) {
    if best.len() < limit as usize {
        best.push(key);
    } else if let Some(mut worst) = best.peek_mut()
        && key < *worst
    {
        *worst = key;
    }
}

fn query(vector: &[f32]) -> DomainResult<VectorQuery> {
    VectorQuery::new(vector)
        .map_err(|_| DomainError::internal("database.vectors.invalid", "Invalid query embedding."))
}

#[derive(sqlx::FromRow)]
struct Winner {
    ordinal: i64,
    #[sqlx(flatten)]
    row: PassageRow,
}

pub(super) async fn chunks(
    store: &PgStore,
    model: ModelTag,
    user: UserId,
    files: &[FileId],
    vector: &[f32],
    limit: u32,
) -> DomainResult<Vec<Hit>> {
    if limit == 0 || files.is_empty() {
        return Ok(Vec::new());
    }
    let key = "database.vectors.search.failed";
    let _permit = scan::acquire().await?;
    let query = query(vector)?;
    let files = uuids(files);
    let mut tx = store
        .pool()
        .begin_with(SNAPSHOT)
        .await
        .map_err(failed(key))?;
    let mut best = BinaryHeap::new();
    let mut after = (Uuid::nil(), 0);
    loop {
        // The composite foreign key guarantees ownership of the referenced file.
        let page: Vec<(Uuid, i32, Uuid, Vec<u8>)> = sqlx::query_as(
            "SELECT file_id, part, id, embedding_sealed FROM vectors.chunks \
             WHERE user_id = $1 AND file_id = ANY($2) AND model_id = $3 \
             AND embedding_sealed IS NOT NULL AND (file_id, part) > ($4, $5) \
             ORDER BY file_id, part LIMIT $6",
        )
        .bind(user.uuid())
        .bind(&files)
        .bind(model.uuid())
        .bind(after.0)
        .bind(after.1)
        .bind(PAGE as i64)
        .fetch_all(&mut *tx)
        .await
        .map_err(failed(key))?;
        let done = page.len() < PAGE;
        for (file, part, id, sealed) in page {
            let bytes = store
                .content(user, CHUNKS, id)
                .open_bytes(EMBEDDING, &sealed)?;
            let distance = query.distance(&bytes).map_err(|_| unreadable())?;
            keep(&mut best, (distance, file, part, id), limit);
            after = (file, part);
        }
        if done {
            break;
        }
        tokio::task::yield_now().await;
    }
    tx.commit().await.map_err(failed(key))?;
    let winners = best.into_sorted_vec();
    let ids: Vec<_> = winners.iter().map(|w| w.3).collect();
    let rows: Vec<Winner> = sqlx::query_as(
        "SELECT w.ordinal, f.id AS file_id, f.name, c.part, c.page, c.heading, c.content, c.scanned \
         FROM unnest($4::uuid[]) WITH ORDINALITY AS w(id, ordinal) \
         JOIN vectors.chunks v ON v.id = w.id JOIN files f ON f.id = v.file_id AND f.user_id = v.user_id \
         JOIN file_chunks c ON c.file_id = v.file_id AND c.part = v.part \
         WHERE v.user_id = $1 AND v.file_id = ANY($2) AND v.model_id = $3 \
         AND v.embedding_sealed IS NOT NULL ORDER BY w.ordinal",
    )
    .bind(user.uuid())
    .bind(&files)
    .bind(model.uuid())
    .bind(ids)
    .fetch_all(store.pool())
    .await
    .map_err(failed(key))?;
    Ok(rows
        .into_iter()
        .map(|row| Hit {
            passage: row.row.into(),
            // WITH ORDINALITY counts from one even if a winner has since disappeared.
            score: winners[row.ordinal as usize - 1].0.score(),
        })
        .collect())
}

macro_rules! current_notes {
    () => {
        concat!(
            " JOIN notes n ON n.id = v.note_id AND n.user_id = v.user_id \
             AND n.corrected_at IS NOT DISTINCT FROM v.corrected_at \
             JOIN chats c ON c.id = n.chat_id WHERE ",
            searched_notes!(),
            " AND v.model_id = $9 AND v.embedding_sealed IS NOT NULL "
        )
    };
}

#[derive(sqlx::FromRow)]
struct NoteVector {
    note_id: Uuid,
    corrected_at: Option<DateTime<Utc>>,
    embedding_sealed: Vec<u8>,
}

pub(super) async fn notes(
    store: &PgStore,
    model: ModelTag,
    user: UserId,
    search: &NoteSearch<'_>,
    vector: &[f32],
    limit: u32,
) -> DomainResult<Vec<NoteEntry>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let key = "database.vectors.search-notes.failed";
    let _permit = scan::acquire().await?;
    let query = query(vector)?;
    let (everywhere, persona, chats) = note_places(search.scope);
    let mut tx = store
        .pool()
        .begin_with(SNAPSHOT)
        .await
        .map_err(failed(key))?;
    let mut best = BinaryHeap::new();
    let mut after = None;
    loop {
        let page: Vec<NoteVector> = sqlx::query_as(concat!(
            "SELECT v.note_id, v.corrected_at, v.embedding_sealed FROM vectors.notes v",
            current_notes!(),
            "AND v.note_id >= COALESCE($10::uuid, '00000000-0000-0000-0000-000000000000') \
             AND v.note_id IS DISTINCT FROM $10 ORDER BY v.note_id LIMIT $11"
        ))
        .bind(user.uuid())
        .bind(search.reader.uuid())
        .bind(everywhere)
        .bind(persona)
        .bind(&chats)
        .bind(search.filter.chat.map(ChatId::uuid))
        .bind(search.filter.after)
        .bind(search.filter.before)
        .bind(model.uuid())
        .bind(after)
        .bind(PAGE as i64)
        .fetch_all(&mut *tx)
        .await
        .map_err(failed(key))?;
        let done = page.len() < PAGE;
        for row in page {
            let bytes = store
                .content(user, NOTES, row.note_id)
                .open_bytes(EMBEDDING, &row.embedding_sealed)?;
            let distance = query.distance(&bytes).map_err(|_| unreadable())?;
            keep(
                &mut best,
                (distance, Reverse(row.note_id), row.corrected_at),
                limit,
            );
            after = Some(row.note_id);
        }
        if done {
            break;
        }
        tokio::task::yield_now().await;
    }
    tx.commit().await.map_err(failed(key))?;
    let (ids, revisions): (Vec<_>, Vec<_>) = best
        .into_sorted_vec()
        .into_iter()
        .map(|(_, Reverse(id), revision)| (id, revision))
        .unzip();
    let rows: Vec<NoteEntryRow<Vec<u8>>> = sqlx::query_as(concat!(
        "SELECT ", entry_columns!(),
        " FROM UNNEST($10::uuid[], $11::timestamptz[]) WITH ORDINALITY AS w(id, revision, ordinal) \
         JOIN vectors.notes v ON v.note_id = w.id AND v.corrected_at IS NOT DISTINCT FROM w.revision",
        current_notes!(),
        "ORDER BY w.ordinal"
    ))
    .bind(user.uuid())
    .bind(search.reader.uuid())
    .bind(everywhere)
    .bind(persona)
    .bind(&chats)
    .bind(search.filter.chat.map(ChatId::uuid))
    .bind(search.filter.after)
    .bind(search.filter.before)
    .bind(model.uuid())
    .bind(ids)
    .bind(revisions)
    .fetch_all(store.pool())
    .await
    .map_err(failed(key))?;
    rows.into_iter()
        .map(|row| open_entry(store, user, row))
        .collect()
}
