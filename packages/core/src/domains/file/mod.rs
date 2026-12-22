//! `file`: project files and chat attachments (allowlist, magic bytes, quota, token estimate,
//! audio length).

mod audio;
mod capacity;
mod create;
mod entities;
mod media;
mod ports;
mod service;

pub use crate::domains::file::audio::{duration_ms, wav};
pub use crate::domains::file::capacity::{Capacity, CapacityLevel, largest};
pub(crate) use crate::domains::file::create::{CREATE_FILE, create_file_spec};
pub use crate::domains::file::entities::{
    DocumentPage, FileOwner, Measured, ReadFailure, Reading, StoredFile, StoredFileParts,
    document_text, file_name,
};
pub use crate::domains::file::media::{
    FileKind, MediaType, OCTET_STREAM, estimate, pdf_pages, served_type,
};
pub use crate::domains::file::ports::FileRepository;
pub use crate::domains::file::service::{FileLimits, FileService, FileUpdate};
pub(crate) use crate::domains::file::service::{MEBIBYTE, storage_full};
