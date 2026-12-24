//! Files: persona files and chat attachments (`/personas/{id}/files`, `/chats/{id}/files`,
//! `/files/{id}`). Bytes come from `GET /files/{id}/content`, never inside JSON.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// The multipart field that carries an upload's bytes (see [`UploadFileForm`]).
pub const UPLOAD_FIELD: &str = "file";

/// A stored file. Exactly one of `personaId` and `chatId` is set.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct FileResponse {
    pub id: Uuid,
    pub persona_id: Option<Uuid>,
    pub chat_id: Option<Uuid>,
    /// Display only, never a path.
    pub name: String,
    /// From the allowlist, checked against the bytes.
    pub media_type: String,
    pub size_bytes: u64,
    /// Rough token size for the capacity bar.
    pub token_estimate: u32,
    /// PDFs only.
    pub page_count: Option<u32>,
    /// What reading a document's text came to. `null` for one nobody read (yet) and for every
    /// other file.
    pub document: Option<DocumentReading>,
    /// Persona files only: sent to every chat of the persona while `true`.
    pub included: bool,
    pub created_at: DateTime<Utc>,
}

/// A passage of a file, as search found it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PassageResponse {
    pub file_id: Uuid,
    pub name: String,
    /// Its place in the file, from 1.
    pub part: u32,
    /// The page of a PDF.
    pub page: Option<u32>,
    /// The heading of a Word file it stands under.
    pub heading: Option<String>,
    pub text: String,
}

/// How far reading a document has come; a file without one is not a document, or still waits.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DocumentReading {
    Reading,
    /// Its text can be searched, except that of the pages without any, such as scans.
    #[serde(rename_all = "camelCase")]
    Ready {
        blank_pages: u32,
        /// The pages that a model still has to read from a picture; `null` when there are none, or
        /// this server has no such model.
        scans: Option<ScannedPages>,
    },
    Failed {
        reason: DocumentFailure,
    },
}

/// Scanned pages that are left to read.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ScannedPages {
    pub pages: u32,
    /// They are more than the operator lets through unasked: nothing is sent until
    /// `POST /files/{id}/scan`.
    pub waiting: bool,
    /// US dollars, about; `null` when the operator named no price.
    pub cost: Option<f64>,
}

/// Why a document has no text.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum DocumentFailure {
    Damaged,
    /// It opens only with a password.
    Encrypted,
    TooLarge,
    /// Reading it took too much time or memory.
    TooComplex,
}

/// `POST /personas/{id}/files` and `POST /chats/{id}/files`: a `multipart/form-data` body with
/// one part named `file`, whose file name becomes the display name. The answer is the stored
/// [`FileResponse`].
#[derive(Clone, Debug, ToSchema)]
pub struct UploadFileForm {
    #[schema(value_type = String, format = Binary)]
    pub file: Vec<u8>,
}

/// `PATCH /files/{id}`: only the given fields change.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct UpdateFileRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Persona files only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub included: Option<bool>,
}

/// `POST /files/{id}/move`: moves a chat attachment or a persona file into a persona, without a
/// copy.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct MoveFileRequest {
    pub persona_id: Uuid,
}

/// How full a persona's context is with its included files.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum CapacityLevel {
    /// No default model, or its context window is unknown.
    Unknown,
    Fits,
    /// Past 80%: uploads warn.
    Warn,
    /// Past 100%: sending is blocked.
    Over,
}

/// The capacity bar: summed token estimates of the included files against the default model's
/// context window.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    pub used: u64,
    pub window: Option<u32>,
    pub level: CapacityLevel,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn file_sends_both_owner_fields() {
        let file = FileResponse {
            id: Uuid::nil(),
            persona_id: None,
            chat_id: Some(Uuid::nil()),
            name: "notes.md".to_owned(),
            media_type: "text/markdown".to_owned(),
            size_bytes: 1200,
            token_estimate: 300,
            page_count: None,
            document: None,
            included: true,
            created_at: Utc.with_ymd_and_hms(2026, 11, 26, 12, 0, 0).unwrap(),
        };
        let json = serde_json::to_value(&file).expect("serializes");
        assert_eq!(json["personaId"], serde_json::Value::Null);
        assert_eq!(json["chatId"], "00000000-0000-0000-0000-000000000000");
        assert_eq!(json["pageCount"], serde_json::Value::Null);
        assert_eq!(json["sizeBytes"], 1200);
    }

    #[test]
    fn capacity_level_is_snake_case() {
        let capacity = Capacity {
            used: 9000,
            window: Some(10_000),
            level: CapacityLevel::Warn,
        };
        assert_eq!(
            serde_json::to_value(capacity).expect("serializes"),
            serde_json::json!({ "used": 9000, "window": 10000, "level": "warn" })
        );
    }
}
