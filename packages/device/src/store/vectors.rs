//! The vectors of the files' pieces and of the notes. What a person has is little enough to
//! compare a question with every one of them.

use async_trait::async_trait;
use copilot_core::shared::constants::{CHUNK_CHARS, CHUNK_OVERLAP_CHARS};
use copilot_core::{
    DomainResult, EmbeddingWork, FileId, FilePassage, Hit, ModelTag, NoteEntry, NoteSearch,
    StoredFile, UserId, VectorRepository,
};
use copilot_records::rows::NoteEntryRow;
use rusqlite::params;
use serde::Deserialize;

use crate::store::Store;
use crate::store::db::{Db, list, time};
use crate::store::documents::{NEXT, ON};
use crate::store::error::StoreResult;
use crate::store::notes::ENTRY;
use crate::store::retrieval::{NotePlaces, PASSAGE, PassageRow, SEARCHED_NOTES, hits};

/// The files that a search reads. Persona files in every prompt are not searched.
const WANTED: &str = "f.read_failure IS NULL AND NOT (f.persona_id IS NOT NULL AND f.included) \
     AND f.media_type IN ('text/plain', 'text/markdown', 'application/pdf', \
     'application/vnd.openxmlformats-officedocument.wordprocessingml.document')";

/// The notes `n` that the model was not given as they read now.
const UNEMBEDDED: &str = "NOT n.deleted AND NOT n.replaced AND NOT EXISTS (SELECT 1 FROM note_vectors v \
     WHERE v.no = n.no AND v.corrected_at IS n.corrected_at)";

#[derive(Deserialize)]
struct WorkRow {
    files: u64,
    notes: u64,
    tokens: u64,
    note_tokens: u64,
}

/// Whether the vectors here are those of `model`.
fn is_current(db: &Db<'_>, model: &str) -> StoreResult<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM vector_model WHERE id = ?1)";
    Ok(db.value(sql, [model])?.unwrap_or(false))
}

/// The bytes of `vector` as it is stored: with length 1, so that a product with another one says
/// how close they are.
fn stored(vector: &[f32]) -> Vec<u8> {
    let length = vector.iter().map(|number| number * number).sum::<f32>();
    let length = length.sqrt();
    vector
        .iter()
        .flat_map(|number| (number / length).to_le_bytes())
        .collect()
}

fn closeness(one: &[u8], other: &[u8]) -> f32 {
    let (one, _) = one.as_chunks::<4>();
    let (other, _) = other.as_chunks::<4>();
    let pairs = one.iter().zip(other);
    pairs
        .map(|(a, b)| f32::from_le_bytes(*a) * f32::from_le_bytes(*b))
        .sum()
}

impl Store {
    /// No model is in use, so nothing needs its vectors.
    pub async fn forget_vectors(&self) -> DomainResult<()> {
        self.write_quietly("device.vectors.forget.failed", clear)
            .await
    }
}

fn clear(db: &Db<'_>) -> StoreResult<()> {
    for table in ["vectors", "vector_files", "note_vectors", "vector_model"] {
        db.execute(&format!("DELETE FROM {table}"), [])?;
    }
    Ok(())
}

#[async_trait]
impl VectorRepository for Store {
    /// Whoever chose the model is the person whose texts it gets, so nobody has to be asked.
    async fn confirmed(&self, model: ModelTag) -> DomainResult<bool> {
        let id = model.uuid().to_string();
        let key = "device.vectors.confirmed.failed";
        if !self.read(key, move |db| is_current(db, &id)).await? {
            self.confirm(model).await?;
        }
        Ok(true)
    }

    async fn confirm(&self, model: ModelTag) -> DomainResult<()> {
        let model = model.uuid().to_string();
        self.write_quietly("device.vectors.confirm.failed", move |db| {
            if is_current(db, &model)? {
                return Ok(());
            }
            clear(db)?;
            db.execute("INSERT INTO vector_model (id) VALUES (?1)", [model])?;
            Ok(())
        })
        .await
    }

    async fn work(&self, _model: ModelTag) -> DomainResult<EmbeddingWork> {
        let row: Option<WorkRow> = self
            .read("device.vectors.work.failed", |db| {
                let sql = format!(
                    "SELECT * FROM (SELECT count(*) AS files, COALESCE(sum(COALESCE( \
                     f.text_bytes / 4, f.token_estimate)), 0) AS tokens FROM files f \
                     WHERE {ON} AND {WANTED} AND f.id NOT IN (SELECT file_id FROM vector_files)), \
                     (SELECT count(*) AS notes, COALESCE(sum(length(n.content) / 4), 0) \
                     AS note_tokens FROM notes n WHERE {ON} AND {UNEMBEDDED})"
                );
                db.one(&sql, [])
            })
            .await?;
        // Neighboring pieces share some text.
        let (whole, own) = (
            CHUNK_CHARS as u64,
            (CHUNK_CHARS - CHUNK_OVERLAP_CHARS) as u64,
        );
        Ok(
            row.map_or_else(EmbeddingWork::default, |row| EmbeddingWork {
                files: row.files,
                notes: row.notes,
                tokens: row.tokens * whole / own + row.note_tokens,
            }),
        )
    }

    async fn unindexed_text(&self, _last: Option<UserId>) -> DomainResult<Option<StoredFile>> {
        let sql = format!(
            "SELECT f.id FROM files f WHERE {ON} AND {WANTED} AND f.media_type LIKE 'text/%' \
             AND f.id NOT IN (SELECT file_id FROM file_indexes) AND {NEXT}"
        );
        self.next_file("device.vectors.unindexed.failed", sql).await
    }

    async fn unfinished(
        &self,
        _model: ModelTag,
        _last: Option<UserId>,
    ) -> DomainResult<Option<StoredFile>> {
        let sql = format!(
            "SELECT f.id FROM files f WHERE {ON} AND {WANTED} \
             AND f.id IN (SELECT file_id FROM file_indexes) \
             AND f.id NOT IN (SELECT file_id FROM vector_files) AND {NEXT}"
        );
        self.next_file("device.vectors.unfinished.failed", sql)
            .await
    }

    async fn reuse_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<bool> {
        let (model, id) = (model.uuid().to_string(), file.id().to_string());
        let (sha256, name) = (file.sha256().to_vec(), file.name().to_owned());
        self.write_quietly("device.vectors.reuse.failed", move |db| {
            if !is_current(db, &model)? {
                return Ok(false);
            }
            // The name is part of what the model saw, so another name is another vector. The text
            // of a scan can differ from one reading to the next.
            let source: Option<String> = db.value(
                "SELECT o.id FROM files o JOIN vector_files v ON v.file_id = o.id \
                 WHERE o.sha256 = ?1 AND o.name = ?2 AND o.id <> ?3 \
                 AND NOT EXISTS (SELECT 1 FROM file_chunks c LEFT JOIN file_chunks s \
                 ON s.file_id = o.id AND s.part = c.part AND s.content = c.content \
                 WHERE c.file_id = ?3 AND s.part IS NULL) ORDER BY o.id LIMIT 1",
                params![sha256, name, id],
            )?;
            let Some(source) = source else {
                return Ok(false);
            };
            db.execute(
                "INSERT INTO vectors (no, vector) SELECT c.no, v.vector FROM file_chunks s \
                 JOIN vectors v ON v.no = s.no \
                 JOIN file_chunks c ON c.file_id = ?2 AND c.part = s.part \
                 WHERE s.file_id = ?1 ON CONFLICT DO NOTHING",
                [&source, &id],
            )?;
            finish(db, &id)?;
            Ok(true)
        })
        .await
    }

    async fn missing(
        &self,
        _model: ModelTag,
        file: &StoredFile,
        limit: usize,
    ) -> DomainResult<Vec<FilePassage>> {
        let id = file.id().to_string();
        let limit = u32::try_from(limit).unwrap_or(u32::MAX);
        let rows: Vec<PassageRow> = self
            .read("device.vectors.missing.failed", move |db| {
                let sql = format!(
                    "{PASSAGE} WHERE c.file_id = ?1 AND c.no NOT IN (SELECT no FROM vectors) \
                     ORDER BY c.part LIMIT ?2"
                );
                db.all(&sql, params![id, limit])
            })
            .await?;
        Ok(rows.into_iter().map(FilePassage::from).collect())
    }

    async fn store_vectors(
        &self,
        model: ModelTag,
        file: &StoredFile,
        vectors: &[(u32, Option<Vec<f32>>)],
    ) -> DomainResult<()> {
        let (model, id) = (model.uuid().to_string(), file.id().to_string());
        let vectors: Vec<(u32, Option<Vec<u8>>)> = vectors
            .iter()
            .map(|(part, vector)| (*part, vector.as_deref().map(stored)))
            .collect();
        self.write_quietly("device.vectors.insert.failed", move |db| {
            if !is_current(db, &model)? {
                return Ok(());
            }
            for (part, vector) in vectors {
                db.execute(
                    "INSERT INTO vectors (no, vector) SELECT no, ?3 FROM file_chunks \
                     WHERE file_id = ?1 AND part = ?2 ON CONFLICT DO NOTHING",
                    params![id, part, vector],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn finish_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<()> {
        let (model, id) = (model.uuid().to_string(), file.id().to_string());
        self.write_quietly("device.vectors.finish.failed", move |db| {
            if is_current(db, &model)? {
                finish(db, &id)?;
            }
            Ok(())
        })
        .await
    }

    async fn any_vector(
        &self,
        model: ModelTag,
        _user: UserId,
        files: &[FileId],
    ) -> DomainResult<bool> {
        let (model, files) = (model.uuid().to_string(), list(files));
        self.read("device.vectors.any.failed", move |db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM file_chunks c JOIN vectors v ON v.no = c.no \
                 WHERE c.file_id IN (SELECT value FROM json_each(?1)) AND v.vector IS NOT NULL)";
            Ok(is_current(db, &model)? && db.value(sql, [files])? == Some(true))
        })
        .await
    }

    async fn nearest(
        &self,
        model: ModelTag,
        _user: UserId,
        files: &[FileId],
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        let (model, files) = (model.uuid().to_string(), list(files));
        let asked = stored(vector);
        self.read("device.vectors.search.failed", move |db| {
            if !is_current(db, &model)? {
                return Ok(Vec::new());
            }
            // Vectors of another length cannot be compared. The order of equals is the same on every
            // device.
            let sql = "SELECT v.no, v.vector FROM file_chunks c JOIN vectors v ON v.no = c.no \
                 WHERE c.file_id IN (SELECT value FROM json_each(?1)) AND length(v.vector) = length(?2) \
                 ORDER BY c.file_id, c.part";
            let mut found: Vec<(i64, f64)> = db.map(sql, params![files, asked], |row| {
                let close = closeness(&asked, row.get_ref(1)?.as_blob()?);
                Ok((row.get(0)?, close.into()))
            })?;
            found.sort_by(|one, other| other.1.total_cmp(&one.1));
            found.truncate(limit as usize);
            hits(db, found)
        })
        .await
    }

    async fn unembedded_notes(
        &self,
        _model: ModelTag,
        _last: Option<UserId>,
        limit: usize,
    ) -> DomainResult<Vec<NoteEntry>> {
        let limit = u32::try_from(limit).unwrap_or(u32::MAX);
        let user = self.user;
        let rows: Vec<NoteEntryRow> = self
            .read("device.vectors.unembedded-notes.failed", move |db| {
                let sql = format!(
                    "SELECT {ENTRY} FROM notes n JOIN chats c ON c.id = n.chat_id \
                     WHERE {ON} AND {UNEMBEDDED} ORDER BY n.id LIMIT ?1"
                );
                db.all(&sql, [limit])
            })
            .await?;
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
    }

    async fn store_note_vectors(
        &self,
        model: ModelTag,
        notes: &[NoteEntry],
        vectors: &[Option<Vec<f32>>],
    ) -> DomainResult<()> {
        let model = model.uuid().to_string();
        let rows: Vec<(String, Option<String>, Option<Vec<u8>>)> = notes
            .iter()
            .zip(vectors)
            .map(|(NoteEntry { note, .. }, vector)| {
                let corrected_at = note.corrected_at.map(time);
                let vector = vector.as_deref().map(stored);
                (note.id.to_string(), corrected_at, vector)
            })
            .collect();
        self.write_quietly("device.vectors.insert-notes.failed", move |db| {
            if !is_current(db, &model)? {
                return Ok(());
            }
            for (id, corrected_at, vector) in rows {
                db.execute(
                    "INSERT OR REPLACE INTO note_vectors (no, corrected_at, vector) \
                     SELECT no, ?2, ?3 FROM notes WHERE id = ?1",
                    params![id, corrected_at, vector],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn any_note_vector(&self, model: ModelTag, _user: UserId) -> DomainResult<bool> {
        let model = model.uuid().to_string();
        self.read("device.vectors.any-note.failed", move |db| {
            let sql = "SELECT EXISTS (SELECT 1 FROM note_vectors v JOIN notes n ON n.no = v.no \
                 WHERE NOT n.deleted AND NOT n.replaced AND v.vector IS NOT NULL)";
            Ok(is_current(db, &model)? && db.value(sql, [])? == Some(true))
        })
        .await
    }

    async fn nearest_notes(
        &self,
        model: ModelTag,
        user: UserId,
        search: &NoteSearch<'_>,
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let model = model.uuid().to_string();
        let (places, asked) = (NotePlaces::of(search), stored(vector));
        let rows: Vec<NoteEntryRow> = self
            .read("device.vectors.search-notes.failed", move |db| {
                if !is_current(db, &model)? {
                    return Ok(Vec::new());
                }
                let sql = format!(
                    "SELECT n.no, v.vector FROM note_vectors v JOIN notes n ON n.no = v.no \
                     AND n.corrected_at IS v.corrected_at JOIN chats c ON c.id = n.chat_id \
                     WHERE {SEARCHED_NOTES} AND length(v.vector) = length(?8) ORDER BY n.id DESC"
                );
                let NotePlaces {
                    reader,
                    everywhere,
                    persona,
                    chats,
                    chat,
                    after,
                    before,
                } = places;
                let given = params![
                    reader, everywhere, persona, chats, chat, after, before, asked
                ];
                let mut found: Vec<(i64, f32)> = db.map(&sql, given, |row| {
                    Ok((row.get(0)?, closeness(&asked, row.get_ref(1)?.as_blob()?)))
                })?;
                found.sort_by(|one, other| other.1.total_cmp(&one.1));
                found.truncate(limit as usize);
                let sql = format!(
                    "SELECT {ENTRY} FROM notes n JOIN chats c ON c.id = n.chat_id WHERE n.no = ?1"
                );
                let mut rows = Vec::with_capacity(found.len());
                for (no, _) in found {
                    rows.extend(db.one(&sql, [no])?);
                }
                Ok(rows)
            })
            .await?;
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
    }
}

/// Marks a file as finished, if it is still there.
fn finish(db: &Db<'_>, file: &str) -> StoreResult<()> {
    let sql = "INSERT INTO vector_files (file_id) SELECT id FROM files WHERE id = ?1 \
         ON CONFLICT DO NOTHING";
    db.execute(sql, [file])?;
    Ok(())
}
