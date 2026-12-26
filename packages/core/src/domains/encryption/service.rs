//! What an app may do with a sealed account, and the way there and back.

use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::domains::encryption::entities::{
    Outcome, Phase, PlainRecord, SealedChange, SealedFile, SealedRecord, SealedState,
};
use crate::domains::encryption::layout::RecordKind;
use crate::domains::encryption::ports::{Page, SealedRepository};
use crate::domains::encryption::secrets::{self, malformed};
use crate::domains::file::{FileLimits, MEBIBYTE, storage_full};
use crate::domains::schedule::CronRule;
use crate::domains::tool::stdio;
use crate::ports::clock::Clock;
use crate::ports::secret_cipher::SecretCipher;
use crate::shared::constants::{MAX_SCHEDULES_PER_USER, PERSONAS_MAX};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::UserId;

/// A sealed file is a little larger than its content: 16 bytes for each 64 KiB, and a header.
const fn sealed(bytes: u64) -> u64 {
    bytes + bytes / 1024 + 1024
}

/// Files and records share a budget. A deletion is itself an opaque replacement, so
/// replacements alone can draw on a small reserve. Shrinking stays possible after a quota cut.
#[derive(Clone, Copy, Debug)]
pub struct SealedQuota {
    pub max_storage_mb: u64,
}

impl SealedQuota {
    pub fn bytes(self) -> u64 {
        sealed(self.max_storage_mb * MEBIBYTE)
    }

    /// Even an empty record consumes a row and index entries.
    pub const ROW_BYTES: i32 = 64;

    pub fn record_limit(self, adds: bool) -> u64 {
        let reserve = if adds { 0 } else { 64 * 1024 };
        self.bytes() + reserve
    }

    pub fn full(self) -> DomainError {
        DomainError::business_rule(
            format!(
                "Your encrypted storage is full ({} MB). Delete records or files to make room.",
                self.max_storage_mb
            ),
            "STORAGE_FULL",
        )
        .with_context("maxStorageMb", self.max_storage_mb)
    }

    /// The temporary plaintext copy must fit alongside the sealed one. Allow for JSON
    /// formatting, re-sealed credentials and an account already above a lowered limit.
    pub fn staging_bytes(self, stored: u64) -> u64 {
        2 * self.bytes().max(stored)
    }
}

#[derive(Clone)]
pub struct EncryptionService {
    repository: Arc<dyn SealedRepository>,
    cipher: Arc<dyn SecretCipher>,
    clock: Arc<dyn Clock>,
    limits: FileLimits,
}

impl EncryptionService {
    /// Where an answer with records ends, so that none is too large for a phone.
    const PAGE_BYTES: u64 = 8 * MEBIBYTE;
    /// The most sealed records in one request or answer.
    pub const MAX_RECORDS: u32 = 2000;
    /// The most plaintext records in one request or answer.
    pub const MAX_PLAIN: u32 = 200;

    pub fn new(
        repository: Arc<dyn SealedRepository>,
        cipher: Arc<dyn SecretCipher>,
        clock: Arc<dyn Clock>,
        limits: FileLimits,
    ) -> Self {
        Self {
            repository,
            cipher,
            clock,
            limits,
        }
    }

    pub async fn state(&self, user: UserId) -> DomainResult<Option<SealedState>> {
        self.repository.state(user).await
    }

    /// The records after `version`. More may follow until an answer is empty.
    pub async fn records(&self, user: UserId, version: i64) -> DomainResult<Vec<SealedRecord>> {
        self.repository
            .records(user, version, page(Self::MAX_RECORDS))
            .await
    }

    pub async fn write(
        &self,
        user: UserId,
        changes: &[SealedChange],
    ) -> DomainResult<Vec<Option<i64>>> {
        check_ids(
            changes.iter().map(|item| (item.kind, item.id)),
            Self::MAX_RECORDS,
        )?;
        let versions = self
            .repository
            .write(user, changes, self.sealed_quota())
            .await?;
        versions.ok_or_else(wrong_phase)
    }

    /// The key and the size of a sealed file.
    pub async fn file(&self, user: UserId, id: Uuid) -> DomainResult<(String, u64)> {
        let file = self.repository.file(user, id).await?;
        file.ok_or_else(|| DomainError::not_found("File", id.to_string()))
    }

    pub async fn piece(
        &self,
        user: UserId,
        id: Uuid,
        offset: u64,
        length: u64,
    ) -> DomainResult<Bytes> {
        self.repository.piece(user, id, offset, length).await
    }

    /// Fails unless a device is sealing the account.
    pub async fn check_plain(&self, user: UserId) -> DomainResult<()> {
        self.require(user, Phase::Sealing).await
    }

    pub fn max_file(&self) -> u64 {
        self.limits.max_upload_mb * MEBIBYTE
    }

    pub fn max_sealed_file(&self) -> u64 {
        sealed(self.max_file())
    }

    pub async fn put_file(&self, user: UserId, id: Uuid, file: &SealedFile) -> DomainResult<()> {
        if file.sealed.len() as u64 > self.max_sealed_file() {
            return Err(DomainError::validation("The file is too large.")
                .with_context("maxMb", self.limits.max_upload_mb));
        }
        let quota = self.sealed_quota().bytes();
        self.settle(self.repository.put_file(user, id, file, quota).await?)
    }

    pub async fn delete_file(&self, user: UserId, id: Uuid) -> DomainResult<()> {
        expect(self.repository.delete_file(user, id).await?)
    }

    /// Refuses an account that shares tool servers. They are for other people too, so they
    /// cannot be sealed, and nobody could look after them on the server.
    pub async fn check_seal(&self, user: UserId) -> DomainResult<()> {
        if self.repository.shares(user).await? {
            return Err(DomainError::business_rule(
                "You share tool servers with others. Stop sharing them first, or let another administrator add them.",
                "SHARES_TOOL_SERVERS",
            ));
        }
        Ok(())
    }

    /// Starts to seal. What another device has sealed so far is gone.
    pub async fn seal(&self, user: UserId) -> DomainResult<()> {
        self.check_seal(user).await?;
        expect(self.repository.seal(user).await?)
    }

    /// The plaintext records of a kind after the id `after`, in the order of their ids. Only
    /// while a device seals them. More may follow until an answer is empty.
    pub async fn plain(
        &self,
        user: UserId,
        kind: RecordKind,
        after: Option<Uuid>,
    ) -> DomainResult<Vec<PlainRecord>> {
        self.check_plain(user).await?;
        let mut records = self
            .repository
            .plain(user, kind, after, page(Self::MAX_PLAIN))
            .await?;
        if kind == RecordKind::ToolServer {
            for record in &mut records {
                secrets::open(&*self.cipher, user, record.id, &mut record.rows)?;
            }
        }
        Ok(records)
    }

    pub async fn finish_seal(&self, user: UserId) -> DomainResult<()> {
        if self.phase(user).await? == Some(Phase::Sealed) {
            // The answer to an earlier request was lost.
            return Ok(());
        }
        let missing = self.repository.unsealed(user).await?;
        if missing > 0 {
            return Err(DomainError::business_rule(
                "Some records are not encrypted yet. Start again.",
                "RECORDS_MISSING",
            )
            .with_context("records", missing));
        }
        expect(self.repository.finish_seal(user).await?)
    }

    /// Goes back to plaintext while it is still complete.
    pub async fn cancel_seal(&self, user: UserId) -> DomainResult<()> {
        expect(self.repository.cancel_seal(user).await?)
    }

    pub async fn open(&self, user: UserId, version: i64) -> DomainResult<()> {
        expect(self.repository.open(user, version).await?)
    }

    pub async fn stage(&self, user: UserId, mut records: Vec<PlainRecord>) -> DomainResult<()> {
        check_ids(
            records.iter().map(|item| (item.kind.number(), item.id)),
            Self::MAX_PLAIN,
        )?;
        for record in &mut records {
            check_rows(record, self.clock.now())?;
            if record.kind == RecordKind::ToolServer {
                secrets::seal(&*self.cipher, user, record.id, &mut record.rows)?;
            }
        }
        expect(
            self.repository
                .stage(user, &records, self.sealed_quota())
                .await?,
        )
    }

    pub async fn stage_file(&self, user: UserId, id: Uuid, bytes: Bytes) -> DomainResult<()> {
        if bytes.len() as u64 > self.max_file() {
            return Err(DomainError::validation("The file is too large.")
                .with_context("maxMb", self.limits.max_upload_mb));
        }
        let staged = self.repository.stage_file(user, id, bytes, self.quota());
        self.settle(staged.await?)
    }

    pub async fn finish_open(&self, user: UserId, version: i64) -> DomainResult<()> {
        if self.phase(user).await? == Some(Phase::Opened) {
            // The answer to an earlier request was lost.
            return Ok(());
        }
        self.settle(self.repository.finish_open(user, version).await?)
    }

    pub async fn cancel_open(&self, user: UserId) -> DomainResult<()> {
        expect(self.repository.cancel_open(user).await?)
    }

    /// The key may only go once nothing is sealed with it.
    pub async fn check_disable(&self, user: UserId) -> DomainResult<()> {
        let phase = self.phase(user).await?;
        expect(phase.is_none_or(|phase| phase == Phase::Opened))
    }

    pub async fn forget(&self, user: UserId) -> DomainResult<()> {
        self.repository.forget(user).await
    }

    /// Called under the account lock with the final count across all batches and any
    /// existing plaintext. Existing schedules keep their slots.
    pub fn restore_slots(personas: u64, enabled: u64) -> DomainResult<u64> {
        if personas > PERSONAS_MAX as u64 {
            return Err(DomainError::business_rule(
                format!(
                    "You can have at most {PERSONAS_MAX} assistants and agents. Remove some before turning off encryption."
                ),
                "PERSONA_LIMIT",
            ));
        }
        Ok(u64::from(MAX_SCHEDULES_PER_USER).saturating_sub(enabled))
    }

    fn sealed_quota(&self) -> SealedQuota {
        SealedQuota {
            max_storage_mb: self.limits.max_storage_mb,
        }
    }

    fn quota(&self) -> u64 {
        self.limits.max_storage_mb * MEBIBYTE
    }

    fn settle(&self, outcome: Outcome) -> DomainResult<()> {
        match outcome {
            Outcome::Done => Ok(()),
            Outcome::Changed => Err(wrong_phase()),
            Outcome::Invalid => Err(DomainError::business_rule(
                "The records do not fit together. Load them again and retry.",
                "RECORDS_INVALID",
            )),
            Outcome::Full => Err(storage_full(self.limits.max_storage_mb)),
        }
    }

    async fn phase(&self, user: UserId) -> DomainResult<Option<Phase>> {
        Ok(self.state(user).await?.map(|state| state.phase))
    }

    async fn require(&self, user: UserId, phase: Phase) -> DomainResult<()> {
        expect(self.phase(user).await? == Some(phase))
    }
}

fn page(records: u32) -> Page {
    let bytes = EncryptionService::PAGE_BYTES;
    Page { records, bytes }
}

fn check_ids(records: impl Iterator<Item = (i16, Uuid)>, most: u32) -> DomainResult<()> {
    let mut records: Vec<_> = records.collect();
    let count = records.len();
    if count > most as usize {
        return Err(
            DomainError::validation("These are too many records.").with_context("max", most)
        );
    }
    records.sort_unstable();
    records.dedup();
    if records.len() < count {
        return Err(DomainError::validation("A record is there twice."));
    }
    Ok(())
}

/// The tables check what they hold, except for what only this code can read: how often a
/// schedule runs, and what the server starts as a program.
fn check_rows(record: &PlainRecord, now: DateTime<Utc>) -> DomainResult<()> {
    let tables = record.rows.as_object().ok_or_else(malformed)?;
    let parts = record.kind.parts();
    for (table, rows) in tables {
        let rows = rows.as_array().ok_or_else(malformed)?;
        let is_known = parts.iter().any(|part| part.table == table);
        if !is_known || !rows.iter().all(Value::is_object) {
            return Err(malformed());
        }
        if table == "schedules" {
            for row in rows {
                let text = |column| row.get(column).and_then(Value::as_str).unwrap_or_default();
                CronRule::parse(text("cron"), text("timezone"), now)?;
            }
        }
    }
    if record.kind == RecordKind::ToolServer {
        for row in tables.values().filter_map(Value::as_array).flatten() {
            check_program(row)?;
        }
    }
    // The thing itself is always there, and once.
    let main = tables.get(parts[0].table).and_then(Value::as_array);
    if main.is_none_or(|rows| rows.len() != 1) {
        return Err(malformed());
    }
    Ok(())
}

fn check_program(row: &Value) -> DomainResult<()> {
    let text = |column| row.get(column).and_then(Value::as_str);
    if let Some(program) = text("command") {
        stdio::command(program)?;
    }
    if let Some(cwd) = text("cwd") {
        stdio::cwd(Some(cwd), cwd)?;
    }
    let args = row.get("args").and_then(Value::as_array);
    let args = args.into_iter().flatten().filter_map(Value::as_str);
    stdio::args(&args.map(str::to_owned).collect::<Vec<_>>())?;
    Ok(())
}

fn expect(is_done: bool) -> DomainResult<()> {
    if is_done { Ok(()) } else { Err(wrong_phase()) }
}

/// The account is in another phase than the request needs.
fn wrong_phase() -> DomainError {
    DomainError::business_rule(
        "Encryption was changed on another device. Load it again and retry.",
        "ENCRYPTION_PHASE",
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn record(kind: RecordKind, rows: Value) -> PlainRecord {
        let id = Uuid::now_v7();
        PlainRecord { kind, id, rows }
    }

    #[test]
    fn a_record_holds_its_own_tables_and_one_main_row() {
        let chat = |rows| check_rows(&record(RecordKind::Chat, rows), Utc::now());
        assert!(chat(json!({ "chats": [{}] })).is_ok());
        assert!(chat(json!({ "chats": [{}], "chat_access": [{}] })).is_ok());
        for rows in [
            json!([]),
            json!({}),
            json!({ "chats": [] }),
            json!({ "chats": [{}, {}] }),
            json!({ "chats": [1] }),
            json!({ "chats": [{}], "messages": [{}] }),
        ] {
            assert!(chat(rows.clone()).is_err(), "{rows}");
        }
    }

    #[test]
    fn a_cron_rule_has_to_parse() {
        let schedule = |cron: &str| {
            let rows = json!({ "schedules": [{ "cron": cron, "timezone": "UTC" }] });
            check_rows(&record(RecordKind::Schedule, rows), Utc::now())
        };
        assert!(schedule("0 9 * * *").is_ok());
        assert!(schedule("whenever").is_err());
        assert!(schedule("* * * * *").is_err(), "too often");
    }

    #[test]
    fn a_program_stays_in_its_folder() {
        let server = |command: &str, cwd: &str| {
            let rows =
                json!({ "tool_servers": [{ "command": command, "args": ["-v"], "cwd": cwd }] });
            check_rows(&record(RecordKind::ToolServer, rows), Utc::now())
        };
        assert!(server("/usr/bin/files", "files").is_ok());
        assert!(server("files", "files").is_err());
        assert!(server("/usr/bin/files", "../files").is_err());
    }

    #[test]
    fn the_same_record_twice_is_refused() {
        let id = Uuid::now_v7();
        assert!(check_ids([(1, id), (2, id)].into_iter(), 2).is_ok());
        assert!(check_ids([(1, id), (1, id)].into_iter(), 2).is_err());
        assert!(check_ids([(1, id), (2, id)].into_iter(), 1).is_err());
    }
}
