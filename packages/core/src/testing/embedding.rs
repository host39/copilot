//! In-memory `VectorRepository`, and an embedding model that knows a few words.

use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;

use crate::domains::document::{
    EmbeddingGateway, EmbeddingTarget, EmbeddingWork, ModelTag, VectorRepository,
};
use crate::domains::file::{FileKind, FileOwner, MediaType, Reading, StoredFile};
use crate::domains::note::NoteEntry;
use crate::domains::retrieval::{FilePassage, Hit, NoteSearch};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{FileId, UserId};
use crate::testing::retrieval::passage;
use crate::testing::store::{MemoryStore, Tables};

/// The files a search reads of users who have documents on.
fn wanted(tables: &Tables) -> impl Iterator<Item = &StoredFile> {
    tables.files.values().map(|(file, _)| file).filter(|file| {
        let text = file.media().is_some_and(|media| {
            matches!(
                media.kind(),
                FileKind::Text | FileKind::Pdf | FileKind::Word
            )
        });
        let sent = matches!(file.owner(), FileOwner::Persona(_)) && file.included();
        let settings = tables.settings.get(&file.user_id());
        text && !sent
            && !matches!(file.reading(), Some(Reading::Failed(_)))
            && settings.is_some_and(|settings| settings.switches().documents)
    })
}

fn next<'a>(
    files: impl Iterator<Item = &'a StoredFile>,
    last: Option<UserId>,
) -> Option<StoredFile> {
    files
        .min_by_key(|file| {
            let user = file.user_id();
            let waits = last.is_some_and(|last| user <= last);
            (waits, user, file.created_at(), file.id())
        })
        .cloned()
}

impl Tables {
    fn finished(&self, model: ModelTag, file: FileId) -> bool {
        self.vector_model == Some(model) && self.vector_files.contains(&file)
    }

    /// The notes `model` was not given as they read now, oldest first.
    fn notes_without(&self, model: ModelTag) -> Vec<NoteEntry> {
        let users = self.settings.values();
        let users = users.filter(|settings| settings.switches().documents);
        let mut notes: Vec<NoteEntry> = users
            .flat_map(|settings| self.notes_of(settings.user_id()))
            .filter(|NoteEntry { note, .. }| {
                let given = self.note_vectors.get(&note.id);
                self.vector_model != Some(model)
                    || given.is_none_or(|(corrected_at, _)| *corrected_at != note.corrected_at)
            })
            .collect();
        notes.sort_by_key(|entry| entry.note.id);
        notes
    }
}

#[async_trait]
impl VectorRepository for MemoryStore {
    async fn confirmed(&self, model: ModelTag) -> DomainResult<bool> {
        Ok(self.tables().vector_model == Some(model))
    }

    async fn confirm(&self, model: ModelTag) -> DomainResult<()> {
        let mut tables = self.tables();
        if tables.vector_model != Some(model) {
            tables.vector_model = Some(model);
            tables.vectors.clear();
            tables.vector_files.clear();
            tables.note_vectors.clear();
        }
        Ok(())
    }

    async fn work(&self, model: ModelTag) -> DomainResult<EmbeddingWork> {
        let tables = self.tables();
        let mut work = EmbeddingWork::default();
        for file in wanted(&tables).filter(|file| !tables.finished(model, file.id())) {
            work.files += 1;
            work.tokens += u64::from(file.token_estimate());
        }
        for entry in tables.notes_without(model) {
            work.notes += 1;
            work.tokens += entry.note.content.len() as u64 / 4;
        }
        Ok(work)
    }

    async fn unindexed_text(&self, last: Option<UserId>) -> DomainResult<Option<StoredFile>> {
        let tables = self.tables();
        let files = wanted(&tables).filter(|file| {
            file.media().map(MediaType::kind) == Some(FileKind::Text)
                && !tables.file_chunks.contains_key(&file.id())
        });
        Ok(next(files, last))
    }

    async fn unfinished(
        &self,
        model: ModelTag,
        last: Option<UserId>,
    ) -> DomainResult<Option<StoredFile>> {
        let tables = self.tables();
        let files = wanted(&tables).filter(|file| {
            tables.file_chunks.contains_key(&file.id()) && !tables.finished(model, file.id())
        });
        Ok(next(files, last))
    }

    async fn reuse_vectors(&self, model: ModelTag, file: &StoredFile) -> DomainResult<bool> {
        let mut tables = self.tables();
        let source = tables
            .files
            .values()
            .map(|(other, _)| other)
            .find(|other| {
                other.user_id() == file.user_id()
                    && other.sha256() == file.sha256()
                    && other.name() == file.name()
                    && tables.finished(model, other.id())
            })
            .map(StoredFile::id);
        let Some(source) = source else {
            return Ok(false);
        };
        let copied: Vec<((FileId, u32), Option<Vec<f32>>)> = tables
            .vectors
            .iter()
            .filter(|((id, _), _)| *id == source)
            .map(|((_, part), vector)| ((file.id(), *part), vector.clone()))
            .collect();
        tables.vectors.extend(copied);
        tables.vector_files.insert(file.id());
        Ok(true)
    }

    async fn missing(
        &self,
        _model: ModelTag,
        file: &StoredFile,
        limit: usize,
    ) -> DomainResult<Vec<FilePassage>> {
        let tables = self.tables();
        let pieces = tables.file_chunks.get(&file.id()).into_iter().flatten();
        Ok((1..)
            .zip(pieces)
            .filter(|(part, _)| !tables.vectors.contains_key(&(file.id(), *part)))
            .take(limit)
            .map(|(part, piece)| passage(file, part, piece))
            .collect())
    }

    async fn store_vectors(
        &self,
        model: ModelTag,
        file: &StoredFile,
        vectors: &[(u32, Option<Vec<f32>>)],
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        if tables.vector_model == Some(model) && tables.files.contains_key(&file.id()) {
            let rows = vectors.iter().cloned();
            let rows = rows.map(|(part, vector)| ((file.id(), part), vector));
            tables.vectors.extend(rows);
        }
        Ok(())
    }

    async fn finish_vectors(&self, _model: ModelTag, file: &StoredFile) -> DomainResult<()> {
        self.tables().vector_files.insert(file.id());
        Ok(())
    }

    async fn any_vector(
        &self,
        model: ModelTag,
        _user: UserId,
        files: &[FileId],
    ) -> DomainResult<bool> {
        let tables = self.tables();
        let any = tables.vectors.iter();
        let any = any
            .filter(|(_, vector)| vector.is_some())
            .any(|((file, _), _)| files.contains(file));
        Ok(any && tables.vector_model == Some(model))
    }

    async fn nearest(
        &self,
        _model: ModelTag,
        user: UserId,
        files: &[FileId],
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        let tables = self.tables();
        let mut found: Vec<Hit> = tables
            .vectors
            .iter()
            .filter(|((id, _), _)| files.contains(id))
            .filter_map(|((id, part), other)| {
                let (file, _) = tables.files.get(id)?;
                let index = usize::try_from(*part).ok()?.checked_sub(1)?;
                let piece = tables.file_chunks.get(id)?.get(index)?;
                let score = vector.iter().zip(other.as_ref()?).map(|(a, b)| a * b).sum();
                (file.user_id() == user).then(|| Hit {
                    passage: passage(file, *part, piece),
                    score,
                })
            })
            .collect();
        found.sort_by(|left, right| right.score.total_cmp(&left.score));
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn unembedded_notes(
        &self,
        model: ModelTag,
        last: Option<UserId>,
        limit: usize,
    ) -> DomainResult<Vec<NoteEntry>> {
        let mut notes = self.tables().notes_without(model);
        let users = notes.iter().map(|entry| entry.note.user_id);
        let next = users.min_by_key(|user| (last.is_some_and(|last| *user <= last), *user));
        notes.retain(|entry| Some(entry.note.user_id) == next);
        notes.truncate(limit);
        Ok(notes)
    }

    async fn store_note_vectors(
        &self,
        model: ModelTag,
        notes: &[NoteEntry],
        vectors: &[Option<Vec<f32>>],
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        if tables.vector_model == Some(model) {
            let rows = notes.iter().zip(vectors);
            let rows = rows
                .map(|(entry, vector)| (entry.note.id, (entry.note.corrected_at, vector.clone())));
            tables.note_vectors.extend(rows);
        }
        Ok(())
    }

    async fn any_note_vector(&self, model: ModelTag, user: UserId) -> DomainResult<bool> {
        let tables = self.tables();
        let any = tables.notes_of(user).any(|entry| {
            let given = tables.note_vectors.get(&entry.note.id);
            given.is_some_and(|(_, vector)| vector.is_some())
        });
        Ok(any && tables.vector_model == Some(model))
    }

    async fn nearest_notes(
        &self,
        _model: ModelTag,
        user: UserId,
        search: &NoteSearch<'_>,
        vector: &[f32],
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let tables = self.tables();
        let mut found: Vec<(f32, NoteEntry)> = tables
            .notes_in(user, search)
            .filter_map(|entry| {
                let (corrected_at, other) = tables.note_vectors.get(&entry.note.id)?;
                let other = other.as_ref()?;
                let score = vector.iter().zip(other).map(|(a, b)| a * b).sum();
                (*corrected_at == entry.note.corrected_at).then_some((score, entry))
            })
            .collect();
        found.sort_by(|(left, _), (right, _)| right.total_cmp(left));
        found.truncate(limit as usize);
        Ok(found.into_iter().map(|(_, entry)| entry).collect())
    }
}

/// Gives texts that hold words of the same row vectors that are close. Other words count only
/// when they are the same.
#[derive(Debug, Default)]
pub struct WordEmbedder {
    asked: Mutex<Vec<String>>,
    fails: Mutex<Option<&'static str>>,
    refuses: Mutex<Option<&'static str>>,
}

const MEANINGS: [&[&str]; 8] = [
    &["hot", "heat", "heating", "boiler", "degrees"],
    &[
        "rent", "due", "overdue", "penalty", "fee", "landlord", "tenant",
    ],
    &["bread", "bake", "loaf", "dough", "flour"],
    &["shifting", "gear", "chain", "bicycle", "loud", "noise"],
    &["wifi", "code", "password"],
    &["pet", "cat", "ill", "vet", "pills", "tablet"],
    &["rail", "train", "austria", "vienna", "italy", "venice"],
    &["career", "retire", "early", "earlier"],
];

impl WordEmbedder {
    /// Every request fails with `message` until this is called with `None`.
    pub fn fail(&self, message: Option<&'static str>) {
        *self.fails.lock().expect("embedder lock") = message;
    }

    /// Every request with a text that contains `word` fails.
    pub fn refuse(&self, word: &'static str) {
        *self.refuses.lock().expect("embedder lock") = Some(word);
    }

    /// The texts asked for since the last call.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().expect("embedder lock"))
    }
}

#[async_trait]
impl EmbeddingGateway for WordEmbedder {
    async fn embed(
        &self,
        target: &EmbeddingTarget,
        texts: &[String],
        _within: Option<Duration>,
    ) -> DomainResult<Vec<Vec<f32>>> {
        self.asked
            .lock()
            .expect("embedder lock")
            .extend(texts.iter().cloned());
        if let Some(message) = *self.fails.lock().expect("embedder lock") {
            return Err(DomainError::upstream(message, "PROVIDER_FAILED"));
        }
        let refused = *self.refuses.lock().expect("embedder lock");
        if refused.is_some_and(|word| texts.iter().any(|text| text.contains(word))) {
            return Err(DomainError::upstream("Refused.", "PROVIDER_HTTP"));
        }
        let size = target.dimensions.unwrap_or(256) as usize;
        Ok(texts.iter().map(|text| vector(text, size)).collect())
    }
}

fn vector(text: &str, size: usize) -> Vec<f32> {
    let mut vector = vec![0.0; size];
    vector[0] = 0.01;
    let text = text.to_lowercase();
    let words = text.split(|character: char| !character.is_alphanumeric());
    for word in words.filter(|word| !word.is_empty()) {
        let row = MEANINGS.iter().position(|row| row.contains(&word));
        let place = row.unwrap_or_else(|| {
            let sum: usize = word.bytes().map(usize::from).sum();
            MEANINGS.len() + sum % (size - MEANINGS.len() - 1)
        });
        // A known meaning says more than a word like "the".
        vector[place + 1] += if row.is_some() { 3.0 } else { 1.0 };
    }
    let length = vector
        .iter()
        .map(|number| number * number)
        .sum::<f32>()
        .sqrt();
    vector.iter().map(|number| number / length).collect()
}
