//! Sealed records, and where an account is between plaintext and ciphertext.

use bytes::Bytes;
use serde_json::Value;
use uuid::Uuid;

use crate::domains::encryption::layout::RecordKind;
use crate::shared::text::text_enum;

/// Where an account is on the way between plaintext and ciphertext. One side is complete in every
/// phase, so any device can finish or undo what another one left.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// A device seals the records. The plaintext is still complete and does not change.
    Sealing,
    /// Only sealed records are left.
    Sealed,
    /// A device brings the plaintext back. The sealed records are complete and do not change.
    Opening,
    /// The plaintext is back, and only the key is left to delete.
    Opened,
}

text_enum!(Phase {
    Sealing => "sealing",
    Sealed => "sealed",
    Opening => "opening",
    Opened => "opened",
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SealedState {
    pub phase: Phase,
    /// The version of the last change. Every change of a record takes the next one.
    pub version: i64,
}

/// A record the server cannot read. `kind` is a number to it, so an app may add kinds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedRecord {
    pub version: i64,
    pub kind: i16,
    pub id: Uuid,
    /// Which key it is sealed with.
    pub kid: String,
    pub sealed: Vec<u8>,
}

/// A record as a device wants it stored.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedChange {
    /// The version the device knows, 0 for none. Another one on the server refuses the change.
    pub base: i64,
    pub kind: i16,
    pub id: Uuid,
    pub kid: String,
    pub sealed: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedFile {
    pub kid: String,
    pub sealed: Bytes,
}

/// A record in plaintext, on its way between the server's tables and a device: the rows of each
/// table in [`RecordKind::parts`], by the table's name. A table without rows is left out.
#[derive(Clone, Debug, PartialEq)]
pub struct PlainRecord {
    pub kind: RecordKind,
    pub id: Uuid,
    pub rows: Value,
}

/// How a change that may be refused for several reasons ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Done,
    /// The account is in another phase, or a sealed record changed since the caller read it.
    Changed,
    /// The rows break a rule of the tables, or a file's content is missing or not its own.
    Invalid,
    /// The files take more than the account may store.
    Full,
}
