//! Files, without their content.

use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainError, DomainResult, FileId, FileOwner, PersonaId, Reading, StoredFile,
    StoredFileParts, UserId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::{int, long, text, uint};

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct FileRow {
    pub created_at: DateTime<Utc>,
    pub size_bytes: i64,
    pub text_bytes: Option<i64>,
    pub token_estimate: i32,
    pub page_count: Option<i32>,
    pub blank_pages: Option<i32>,
    pub unscanned_pages: Option<i32>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub persona_id: Option<Uuid>,
    pub chat_id: Option<Uuid>,
    pub included: bool,
    pub scan_requested: bool,
    pub name: String,
    pub media_type: String,
    pub read_failure: Option<String>,
    #[serde(with = "crate::bytea")]
    pub sha256: Vec<u8>,
}

/// A stored value the `CHECK` constraints should have refused.
fn corrupt(key: &'static str) -> DomainError {
    DomainError::Internal {
        key: key.to_owned(),
        source: None,
    }
}

impl TryFrom<FileRow> for StoredFile {
    type Error = DomainError;

    fn try_from(row: FileRow) -> DomainResult<Self> {
        let owner = match (row.persona_id, row.chat_id) {
            (Some(persona), None) => FileOwner::Persona(PersonaId::new(persona)),
            (None, Some(chat)) => FileOwner::Chat(ChatId::new(chat)),
            _ => return Err(corrupt("database.files.owner.invalid")),
        };
        let sha256 = <[u8; 32]>::try_from(row.sha256.as_slice())
            .map_err(|_| corrupt("database.files.sha256.invalid"))?;
        let reading = match (row.text_bytes, row.read_failure) {
            (Some(bytes), None) => Some(Reading::Ready {
                text_bytes: u64::try_from(bytes)
                    .map_err(|_| corrupt("database.files.text-bytes.invalid"))?,
                blank_pages: uint(row.blank_pages).unwrap_or_default(),
                unscanned_pages: uint(row.unscanned_pages).unwrap_or_default(),
                scan_requested: row.scan_requested,
            }),
            (None, Some(failure)) => Some(Reading::Failed(text(
                &failure,
                "database.files.read-failure.invalid",
            )?)),
            (None, None) => None,
            (Some(_), Some(_)) => return Err(corrupt("database.files.reading.invalid")),
        };
        Ok(Self::restore(StoredFileParts {
            id: FileId::new(row.id),
            user_id: UserId::new(row.user_id),
            owner,
            name: row.name,
            media_type: row.media_type,
            size_bytes: u64::try_from(row.size_bytes)
                .map_err(|_| corrupt("database.files.size-bytes.invalid"))?,
            sha256,
            token_estimate: uint(Some(row.token_estimate))
                .ok_or_else(|| corrupt("database.files.token-estimate.invalid"))?,
            page_count: uint(row.page_count),
            included: row.included,
            reading,
            created_at: row.created_at,
        }))
    }
}

impl From<&StoredFile> for FileRow {
    fn from(file: &StoredFile) -> Self {
        let (persona_id, chat_id) = match file.owner() {
            FileOwner::Persona(persona) => (Some(persona.uuid()), None),
            FileOwner::Chat(chat) => (None, Some(chat.uuid())),
        };
        let mut row = Self {
            created_at: file.created_at(),
            size_bytes: long(file.size_bytes()),
            text_bytes: None,
            token_estimate: int(Some(file.token_estimate())).unwrap_or_default(),
            page_count: int(file.page_count()),
            blank_pages: None,
            unscanned_pages: None,
            id: file.id().uuid(),
            user_id: file.user_id().uuid(),
            persona_id,
            chat_id,
            included: file.included(),
            scan_requested: false,
            name: file.name().to_owned(),
            media_type: file.media_type().to_owned(),
            read_failure: None,
            sha256: file.sha256().to_vec(),
        };
        match file.reading() {
            Some(Reading::Ready {
                text_bytes,
                blank_pages,
                unscanned_pages,
                scan_requested,
            }) => {
                row.text_bytes = Some(long(text_bytes));
                row.blank_pages = int(Some(blank_pages));
                row.unscanned_pages = int(Some(unscanned_pages));
                row.scan_requested = scan_requested;
            }
            Some(Reading::Failed(failure)) => row.read_failure = Some(failure.as_str().to_owned()),
            None => {}
        }
        row
    }
}
