//! Persistence of sealed accounts.

use async_trait::async_trait;
use bytes::Bytes;
use uuid::Uuid;

use crate::domains::encryption::entities::{
    Outcome, PlainRecord, SealedChange, SealedFile, SealedRecord, SealedState,
};
use crate::domains::encryption::layout::RecordKind;
use crate::domains::encryption::service::SealedQuota;
use crate::shared::errors::DomainResult;
use crate::shared::ids::UserId;

/// How much a page may hold. It ends at whichever comes first, but never before its first record.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub records: u32,
    pub bytes: u64,
}

/// Sealed records and files, and the way between them and the plaintext. A change that does not
/// fit the phase of the account answers `false` or `None` and does nothing.
#[async_trait]
pub trait SealedRepository: Send + Sync {
    /// `None` for an account that is not encrypted.
    async fn state(&self, user: UserId) -> DomainResult<Option<SealedState>>;

    /// The records after `version`, in the order of their versions.
    async fn records(
        &self,
        user: UserId,
        version: i64,
        page: Page,
    ) -> DomainResult<Vec<SealedRecord>>;

    /// The new version of each record, or `None` where the server has another than the base.
    async fn write(
        &self,
        user: UserId,
        changes: &[SealedChange],
        quota: SealedQuota,
    ) -> DomainResult<Option<Vec<Option<i64>>>>;

    /// The key and the size of a sealed file.
    async fn file(&self, user: UserId, id: Uuid) -> DomainResult<Option<(String, u64)>>;
    /// A part of a sealed file. Empty after its end.
    async fn piece(&self, user: UserId, id: Uuid, offset: u64, length: u64) -> DomainResult<Bytes>;
    /// `quota`: the bytes that all sealed files and records of the user may take.
    async fn put_file(
        &self,
        user: UserId,
        id: Uuid,
        file: &SealedFile,
        quota: u64,
    ) -> DomainResult<Outcome>;
    async fn delete_file(&self, user: UserId, id: Uuid) -> DomainResult<bool>;

    /// Whether the user shares a tool server, which could not stay on the server as theirs.
    async fn shares(&self, user: UserId) -> DomainResult<bool>;
    /// Starts to seal, from nothing. Not when the plaintext is gone.
    async fn seal(&self, user: UserId) -> DomainResult<bool>;
    /// The plaintext records of a kind after the id `after`, in the order of their ids.
    async fn plain(
        &self,
        user: UserId,
        kind: RecordKind,
        after: Option<Uuid>,
        page: Page,
    ) -> DomainResult<Vec<PlainRecord>>;
    /// How many plaintext records and files have no sealed one.
    async fn unsealed(&self, user: UserId) -> DomainResult<u64>;
    /// Deletes the plaintext.
    async fn finish_seal(&self, user: UserId) -> DomainResult<bool>;
    /// Deletes the sealed records and files while the plaintext is still there.
    async fn cancel_seal(&self, user: UserId) -> DomainResult<bool>;

    /// Starts to bring the plaintext back, from nothing, if `version` is the last one.
    async fn open(&self, user: UserId, version: i64) -> DomainResult<bool>;
    /// Keeps plaintext aside until [`SealedRepository::finish_open`]. A record that is there
    /// already is replaced.
    async fn stage(
        &self,
        user: UserId,
        records: &[PlainRecord],
        quota: SealedQuota,
    ) -> DomainResult<bool>;
    async fn stage_file(
        &self,
        user: UserId,
        id: Uuid,
        bytes: Bytes,
        quota: u64,
    ) -> DomainResult<Outcome>;
    /// Puts what was kept aside into the tables, and deletes the sealed records and files. All
    /// of it or nothing.
    async fn finish_open(&self, user: UserId, version: i64) -> DomainResult<Outcome>;
    /// Deletes what was kept aside. The sealed records are as before.
    async fn cancel_open(&self, user: UserId) -> DomainResult<bool>;

    /// Forgets that the account was encrypted.
    async fn forget(&self, user: UserId) -> DomainResult<()>;
}
