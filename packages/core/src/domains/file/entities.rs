//! Stored files: persona files and chat attachments.

use chrono::{DateTime, Utc};

use crate::domains::file::media::{FileKind, MediaType};
use crate::shared::constants::FILE_NAME_MAX_CHARS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, PersonaId, UserId};
use crate::shared::text::text_enum;

/// Why a document could not be read. It is final: the same bytes fail the same way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadFailure {
    /// Not a readable file of its type.
    Damaged,
    /// It opens only with a password.
    Encrypted,
    /// More bytes, pages, or text than Copilot reads.
    TooLarge,
    /// Reading it took too much time or memory, or crashed the reader.
    TooComplex,
}

text_enum!(ReadFailure {
    Damaged => "damaged",
    Encrypted => "encrypted",
    TooLarge => "too_large",
    TooComplex => "too_complex",
});

/// What reading a document came to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reading {
    Ready {
        /// The size of [`document_text`]; 0 when no page has text.
        text_bytes: u64,
        /// The pages without text, for example scans.
        blank_pages: u32,
        /// Those among them that no vision model was given yet.
        unscanned_pages: u32,
        /// The user asked for their text, however many there are.
        scan_requested: bool,
    },
    Failed(ReadFailure),
}

/// The text of one page of a document, numbered from 1. A Word file has no fixed pages: each of
/// its headings starts one, whose text begins with the heading (`# Heading`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentPage {
    pub page: u32,
    pub text: String,
    /// A vision model read it from a picture of the page, so it can be wrong.
    pub scanned: bool,
}

/// A document as a model without support for its type reads it: every page of a PDF under its
/// number, and the sections of a Word file as they are.
pub fn document_text(media: MediaType, pages: &[DocumentPage]) -> String {
    let pages: Vec<String> = pages
        .iter()
        .map(|page| match media.kind() {
            FileKind::Word => page.text.clone(),
            _ if page.scanned => format!("[Page {}, read from a scan]\n{}", page.page, page.text),
            _ => format!("[Page {}]\n{}", page.page, page.text),
        })
        .collect();
    pages.join("\n\n")
}

/// Where a file belongs. Exactly one of `persona_id` and `chat_id` is set in storage.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FileOwner {
    /// A persona file, sent as context to every chat of the persona while included.
    Persona(PersonaId),
    /// A chat attachment.
    Chat(ChatId),
}

/// A file's metadata (`files`). Its bytes live in `file_contents` and are read separately.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredFile {
    id: FileId,
    user_id: UserId,
    owner: FileOwner,
    name: String,
    media_type: String,
    size_bytes: u64,
    sha256: [u8; 32],
    token_estimate: u32,
    page_count: Option<u32>,
    included: bool,
    reading: Option<Reading>,
    created_at: DateTime<Utc>,
}

/// Every field of a stored file, for [`StoredFile::restore`].
#[derive(Clone, Debug)]
pub struct StoredFileParts {
    pub id: FileId,
    pub user_id: UserId,
    pub owner: FileOwner,
    pub name: String,
    pub media_type: String,
    pub size_bytes: u64,
    pub sha256: [u8; 32],
    pub token_estimate: u32,
    pub page_count: Option<u32>,
    pub included: bool,
    /// `None` for a document nobody read yet, and for every other file.
    pub reading: Option<Reading>,
    pub created_at: DateTime<Utc>,
}

/// What an accepted upload measured, for [`StoredFile::create`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measured {
    pub media_type: MediaType,
    pub size_bytes: u64,
    pub sha256: [u8; 32],
    pub token_estimate: u32,
    pub page_count: Option<u32>,
}

impl StoredFile {
    /// A new file, included in context.
    pub fn create(
        user_id: UserId,
        owner: FileOwner,
        name: &str,
        measured: Measured,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        Ok(Self {
            id: FileId::generate(),
            user_id,
            owner,
            name: file_name(name)?,
            media_type: measured.media_type.as_str().to_owned(),
            size_bytes: measured.size_bytes,
            sha256: measured.sha256,
            token_estimate: measured.token_estimate,
            page_count: measured.page_count,
            included: true,
            reading: None,
            created_at: now,
        })
    }

    /// A row read back from storage.
    pub fn restore(parts: StoredFileParts) -> Self {
        Self {
            id: parts.id,
            user_id: parts.user_id,
            owner: parts.owner,
            name: parts.name,
            media_type: parts.media_type,
            size_bytes: parts.size_bytes,
            sha256: parts.sha256,
            token_estimate: parts.token_estimate,
            page_count: parts.page_count,
            included: parts.included,
            reading: parts.reading,
            created_at: parts.created_at,
        }
    }

    pub fn with_name(mut self, name: &str) -> DomainResult<Self> {
        self.name = file_name(name)?;
        Ok(self)
    }

    /// Only files of an assistant or agent can be left out of the context.
    pub fn with_included(mut self, included: bool) -> DomainResult<Self> {
        if !included && matches!(self.owner, FileOwner::Chat(_)) {
            return Err(DomainError::validation(
                "Only files of an assistant or agent can be left out of the context.",
            )
            .with_field("included"));
        }
        self.included = included;
        Ok(self)
    }

    /// The same file, now in `persona`.
    #[must_use]
    pub fn moved(mut self, persona: PersonaId) -> Self {
        self.owner = FileOwner::Persona(persona);
        self
    }

    pub fn id(&self) -> FileId {
        self.id
    }

    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    pub fn owner(&self) -> FileOwner {
        self.owner
    }

    /// Display only, never a path.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The stored type (on the allowlist for every file Copilot accepted).
    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    /// The stored type as an allowlisted [`MediaType`], if it is one.
    pub fn media(&self) -> Option<MediaType> {
        self.media_type.parse().ok()
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }

    pub fn token_estimate(&self) -> u32 {
        self.token_estimate
    }

    /// PDFs only.
    pub fn page_count(&self) -> Option<u32> {
        self.page_count
    }

    pub fn included(&self) -> bool {
        self.included
    }

    pub fn reading(&self) -> Option<Reading> {
        self.reading
    }

    /// The size of the text read from this document; `None` without any.
    pub fn text_bytes(&self) -> Option<u64> {
        match self.reading {
            Some(Reading::Ready { text_bytes, .. }) if text_bytes > 0 => Some(text_bytes),
            _ => None,
        }
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }
}

/// A display name: the last path segment of what the client sent, without control characters,
/// trimmed, at most `FILE_NAME_MAX_CHARS` characters.
pub fn file_name(raw: &str) -> DomainResult<String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let cleaned: String = last
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let name = cleaned.trim();
    if name.is_empty() {
        return Err(DomainError::validation("The file needs a name.").with_field("name"));
    }
    if name.chars().count() > FILE_NAME_MAX_CHARS {
        return Err(DomainError::validation(format!(
            "File names must be at most {FILE_NAME_MAX_CHARS} characters."
        ))
        .with_field("name"));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use uuid::Uuid;

    use super::*;

    fn measured() -> Measured {
        Measured {
            media_type: MediaType::Text,
            size_bytes: 8,
            sha256: [7; 32],
            token_estimate: 2,
            page_count: None,
        }
    }

    fn file(owner: FileOwner) -> StoredFile {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        StoredFile::create(
            UserId::new(Uuid::now_v7()),
            owner,
            "notes.txt",
            measured(),
            now,
        )
        .unwrap()
    }

    #[test]
    fn keeps_only_the_last_path_segment_of_the_name() {
        assert_eq!(file_name("../../etc/passwd").unwrap(), "passwd");
        assert_eq!(
            file_name("C:\\Users\\me\\report.pdf").unwrap(),
            "report.pdf"
        );
        assert_eq!(file_name(" a\u{0000}b.txt ").unwrap(), "ab.txt");
    }

    #[test]
    fn rejects_empty_and_long_names() {
        assert_eq!(
            file_name("dir/").unwrap_err().to_string(),
            "The file needs a name."
        );
        assert_eq!(
            file_name("   ").unwrap_err().to_string(),
            "The file needs a name."
        );
        let long = format!("{}.txt", "a".repeat(FILE_NAME_MAX_CHARS));
        assert_eq!(
            file_name(&long).unwrap_err().to_string(),
            "File names must be at most 255 characters."
        );
    }

    #[test]
    fn starts_included_with_the_detected_type() {
        let file = file(FileOwner::Persona(PersonaId::generate()));
        assert!(file.included());
        assert_eq!(file.media_type(), "text/plain");
        assert_eq!(file.media(), Some(MediaType::Text));
    }

    #[test]
    fn lets_only_persona_files_leave_the_context() {
        let persona_file = file(FileOwner::Persona(PersonaId::generate()));
        assert!(!persona_file.with_included(false).unwrap().included());
        let attachment = file(FileOwner::Chat(ChatId::generate()));
        let error = attachment.clone().with_included(false).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Only files of an assistant or agent can be left out of the context."
        );
        assert!(attachment.with_included(true).is_ok());
    }

    #[test]
    fn moves_into_a_persona() {
        let persona = PersonaId::generate();
        let moved = file(FileOwner::Chat(ChatId::generate())).moved(persona);
        assert_eq!(moved.owner(), FileOwner::Persona(persona));
    }
}
