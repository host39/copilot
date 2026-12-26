//! `encryption`: accounts with end-to-end encryption (docs/adr/013-encrypted-accounts.md). The
//! server keeps records it cannot read, and moves an account between plaintext and ciphertext.

mod entities;
mod layout;
mod ports;
mod secrets;
mod service;

pub use crate::domains::encryption::entities::{
    Outcome, Phase, PlainRecord, SealedChange, SealedFile, SealedRecord, SealedState,
};
pub use crate::domains::encryption::layout::{Missing, Part, RecordKind, Reference};
pub use crate::domains::encryption::ports::{Page, SealedRepository};
pub use crate::domains::encryption::service::{EncryptionService, SealedQuota};
