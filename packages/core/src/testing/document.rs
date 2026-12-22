//! In-memory `DocumentRepository`, and a reader with scripted answers.

use std::collections::VecDeque;
use std::sync::Mutex;

use async_trait::async_trait;
use bytes::Bytes;

use crate::domains::document::{Document, DocumentReader, DocumentRepository, ScanRepository};
use crate::domains::file::{
    DocumentPage, MediaType, ReadFailure, Reading, StoredFile, StoredFileParts,
};
use crate::domains::retrieval::Piece;
use crate::shared::errors::DomainResult;
use crate::shared::ids::UserId;
use crate::testing::store::MemoryStore;

/// `file` with what was read from it.
fn with_reading(
    file: &StoredFile,
    reading: Option<Reading>,
    page_count: Option<u32>,
    token_estimate: u32,
) -> StoredFile {
    StoredFile::restore(StoredFileParts {
        id: file.id(),
        user_id: file.user_id(),
        owner: file.owner(),
        name: file.name().to_owned(),
        media_type: file.media_type().to_owned(),
        size_bytes: file.size_bytes(),
        sha256: *file.sha256(),
        token_estimate,
        page_count,
        included: file.included(),
        reading,
        created_at: file.created_at(),
    })
}

#[async_trait]
impl DocumentRepository for MemoryStore {
    async fn unread(&self, last: Option<UserId>) -> DomainResult<Option<StoredFile>> {
        let tables = self.tables();
        Ok(tables
            .files
            .values()
            .map(|(file, _)| file)
            .filter(|file| {
                file.media().is_some_and(MediaType::is_document)
                    && file.reading().is_none()
                    && tables
                        .settings
                        .get(&file.user_id())
                        .is_some_and(|settings| settings.switches().documents)
            })
            .min_by_key(|file| {
                let user = file.user_id();
                let waits = last.is_some_and(|last| user <= last);
                (waits, user, file.created_at(), file.id())
            })
            .cloned())
    }

    async fn reuse(&self, file: &StoredFile) -> DomainResult<bool> {
        let mut tables = self.tables();
        let source = tables
            .files
            .values()
            .map(|(other, _)| other)
            .find(|other| {
                other.user_id() == file.user_id()
                    && other.sha256() == file.sha256()
                    && other.reading().is_some()
            })
            .cloned();
        let Some((source, reading)) = source.and_then(|source| {
            let reading = source.reading()?;
            Some((source, reading))
        }) else {
            return Ok(false);
        };
        if let Some((stored, _)) = tables.files.get_mut(&file.id()) {
            *stored = with_reading(
                stored,
                Some(reading),
                source.page_count(),
                source.token_estimate(),
            );
        }
        if let Some(pages) = tables.document_pages.get(&source.id()).cloned() {
            tables.document_pages.insert(file.id(), pages);
        }
        if let Some(pieces) = tables.file_chunks.get(&source.id()).cloned() {
            tables.file_chunks.insert(file.id(), pieces);
        }
        Ok(true)
    }

    async fn finish(
        &self,
        file: &StoredFile,
        outcome: &Result<Document, ReadFailure>,
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        let Some((stored, _)) = tables.files.get_mut(&file.id()) else {
            return Ok(());
        };
        match outcome {
            Ok(document) => {
                let tokens = document.token_estimate();
                *stored = with_reading(
                    stored,
                    Some(document.reading()),
                    document.page_count,
                    tokens.unwrap_or(stored.token_estimate()),
                );
                tables
                    .document_pages
                    .insert(file.id(), document.pages.clone());
                tables
                    .file_chunks
                    .insert(file.id(), document.pieces.clone());
            }
            Err(failure) => {
                let pages = stored.page_count();
                let tokens = stored.token_estimate();
                *stored = with_reading(stored, Some(Reading::Failed(*failure)), pages, tokens);
            }
        }
        Ok(())
    }

    async fn forget_failure(&self, file: &StoredFile) -> DomainResult<()> {
        for (stored, _) in self.tables().files.values_mut() {
            if stored.user_id() == file.user_id()
                && stored.sha256() == file.sha256()
                && matches!(stored.reading(), Some(Reading::Failed(_)))
            {
                let (pages, tokens) = (stored.page_count(), stored.token_estimate());
                *stored = with_reading(stored, None, pages, tokens);
            }
        }
        Ok(())
    }
}

#[async_trait]
impl ScanRepository for MemoryStore {
    async fn unscanned(
        &self,
        last: Option<UserId>,
        most: u32,
    ) -> DomainResult<Option<(StoredFile, u32)>> {
        let tables = self.tables();
        let next = tables
            .files
            .values()
            .map(|(file, _)| file)
            .filter(|file| {
                let settings = tables.settings.get(&file.user_id());
                settings.is_some_and(|settings| settings.switches().documents)
                    && matches!(file.reading(), Some(Reading::Ready { unscanned_pages, scan_requested, .. })
                        if unscanned_pages > 0 && (unscanned_pages <= most || scan_requested))
            })
            .min_by_key(|file| {
                let user = file.user_id();
                let waits = last.is_some_and(|last| user <= last);
                (waits, user, file.created_at(), file.id())
            });
        Ok(next.and_then(|file| {
            let known = tables.document_pages.get(&file.id());
            let known =
                |page| known.is_some_and(|pages| pages.iter().any(|known| known.page == page));
            let page = (1..=file.page_count()?).find(|page| !known(*page))?;
            Some((file.clone(), page))
        }))
    }

    async fn known_scan(
        &self,
        _last: Option<UserId>,
    ) -> DomainResult<Option<(StoredFile, u32, String)>> {
        let tables = self.tables();
        let files = || tables.files.values().map(|(file, _)| file);
        let pages = |file: &StoredFile| {
            let pages = tables.document_pages.get(&file.id());
            pages.map(Vec::as_slice).unwrap_or_default()
        };
        let open = files().filter(|file| {
            matches!(file.reading(), Some(Reading::Ready { unscanned_pages, .. }) if unscanned_pages > 0)
        });
        Ok(open
            .flat_map(|file| {
                let same = files().filter(move |other| {
                    other.user_id() == file.user_id() && other.sha256() == file.sha256()
                });
                let known = same.flat_map(pages).filter(|page| page.scanned);
                known.map(move |page| (file, page))
            })
            .find(|(file, page)| pages(file).iter().all(|other| other.page != page.page))
            .map(|(file, page)| (file.clone(), page.page, page.text.clone())))
    }

    async fn finish_scan(
        &self,
        file: &StoredFile,
        page: &DocumentPage,
        pieces: &[Piece],
        text_bytes: u64,
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        let Some((stored, _)) = tables.files.get_mut(&file.id()) else {
            return Ok(());
        };
        let Some(Reading::Ready {
            blank_pages,
            unscanned_pages: unscanned_pages @ 1..,
            scan_requested,
            ..
        }) = stored.reading()
        else {
            return Ok(());
        };
        let reading = Reading::Ready {
            text_bytes,
            blank_pages: blank_pages - u32::from(!page.text.is_empty()),
            unscanned_pages: unscanned_pages - 1,
            scan_requested,
        };
        let (pages, tokens) = (stored.page_count(), stored.token_estimate());
        *stored = with_reading(stored, Some(reading), pages, tokens);
        let known = tables.document_pages.entry(file.id()).or_default();
        known.push(page.clone());
        known.sort_by_key(|page| page.page);
        let known = tables.file_chunks.entry(file.id()).or_default();
        known.extend_from_slice(pieces);
        tables.vector_files.remove(&file.id());
        Ok(())
    }

    async fn request_scan(&self, file: &StoredFile) -> DomainResult<()> {
        if let Some((stored, _)) = self.tables().files.get_mut(&file.id())
            && let Some(Reading::Ready {
                text_bytes,
                blank_pages,
                unscanned_pages: unscanned_pages @ 1..,
                ..
            }) = stored.reading()
        {
            let reading = Reading::Ready {
                text_bytes,
                blank_pages,
                unscanned_pages,
                scan_requested: true,
            };
            let (pages, tokens) = (stored.page_count(), stored.token_estimate());
            *stored = with_reading(stored, Some(reading), pages, tokens);
        }
        Ok(())
    }
}

/// What a read answers: the pages' text, or why the file cannot be read.
type ReadOutcome = DomainResult<Result<Vec<String>, ReadFailure>>;

/// Answers each read with the next of `outcomes`, and counts them.
#[derive(Debug, Default)]
pub struct ScriptedReader {
    outcomes: Mutex<VecDeque<ReadOutcome>>,
}

impl ScriptedReader {
    pub fn push(&self, outcome: DomainResult<Result<Vec<String>, ReadFailure>>) {
        self.outcomes
            .lock()
            .expect("reader lock")
            .push_back(outcome);
    }

    /// The outcomes no read took.
    pub fn left(&self) -> usize {
        self.outcomes.lock().expect("reader lock").len()
    }
}

#[async_trait]
impl DocumentReader for ScriptedReader {
    async fn read(&self, _bytes: Bytes) -> DomainResult<Result<Vec<String>, ReadFailure>> {
        let next = self.outcomes.lock().expect("reader lock").pop_front();
        next.expect("a scripted outcome for every read")
    }

    /// Names the page; a file that says so cannot be drawn.
    async fn picture(&self, bytes: Bytes, page: u32) -> DomainResult<Option<Bytes>> {
        let drawn = !bytes.ends_with(b"undrawable");
        Ok(drawn.then(|| Bytes::from(format!("picture {page}"))))
    }
}
