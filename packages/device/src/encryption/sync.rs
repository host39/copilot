//! Keeps the records of an unlocked account the same here and on the server, and finishes what
//! turned encryption on or off, wherever that stopped (docs/encryption.md).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use copilot_contracts::{EncryptionPhase, PlainRecord, SealedChange, SealedRecord};
use copilot_core::{DomainError, DomainResult, FileId, RecordKind};
use rsauth::vault::Envelope;
use serde_json::Value;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::encryption::client::Client;
use crate::encryption::ring::Ring;
use crate::error::{Answer, DeviceError};
use crate::local::Local;
use crate::store::{Content, Incoming, Outgoing, Server, Store, Task};

/// How often to ask the server for changes of other devices.
const EVERY: Duration = Duration::from_secs(30);
/// How soon to try again while encryption is being turned on or off.
const RETRY: Duration = Duration::from_secs(5);
/// How soon to ask again when an answer was being written on the server.
const BUSY: Duration = Duration::from_secs(1);
/// Two devices that change the same records all the time get a pause after this many rounds.
const MOST_ROUNDS: usize = 20;
/// The most plaintext records in one request.
const PLAIN_PAGE: usize = 200;

/// What the sync says about itself.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub phase: Option<EncryptionPhase>,
    /// Another device turns encryption on or off.
    pub elsewhere: bool,
    pub problem: Option<String>,
}

/// What the loop leaves to whoever runs it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// The server has nothing new, and neither has this device.
    Same,
    /// The account has another key or none.
    KeyChanged,
    /// This device turned encryption off, and may forget the account. The vault had this epoch.
    Off(Option<i64>),
}

#[derive(Clone)]
pub struct Sync {
    pub client: Client,
    pub ring: Ring,
    pub store: Store,
    /// Weak, since whoever holds it also ends this loop.
    pub local: Weak<Local>,
    pub view: Arc<Mutex<View>>,
    pub kick: Arc<Notify>,
}

/// The server, for the database.
pub struct Upstream {
    pub client: Client,
    pub ring: Ring,
}

#[async_trait]
impl Server for Upstream {
    async fn content(&self, id: FileId) -> DomainResult<Option<Bytes>> {
        let file = self.client.file(id.uuid()).await;
        let file = file.map_err(|error| match error {
            DeviceError::Domain(error) => error,
            error => DomainError::business_rule(error.to_string(), "SERVER_UNREACHABLE"),
        })?;
        let Some((kid, sealed)) = file else {
            return Ok(None);
        };
        let ring = self.ring.clone();
        let content = blocking(move || ring.open_file(&kid, id.uuid(), &sealed)).await?;
        Ok(Some(content.into()))
    }

    async fn claim(&self, record: Outgoing) -> DomainResult<Option<(String, i64)>> {
        let ring = self.ring.clone();
        let change = blocking(move || seal_record(&ring, &record)).await?;
        let kid = change.kid.clone();
        match self.client.write(vec![change]).await {
            Ok(versions) => Ok(versions.into_iter().flatten().next().map(|new| (kid, new))),
            Err(error) => {
                tracing::warn!(error = %error, "device.claim.failed");
                Ok(None)
            }
        }
    }
}

impl Sync {
    pub fn view(&self) -> View {
        let view = self.view.lock().unwrap_or_else(PoisonError::into_inner);
        view.clone()
    }

    fn set_view(&self, change: impl FnOnce(&mut View)) {
        change(&mut self.view.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// Whether all records are here and no device takes them away.
    pub async fn is_ready(&self) -> DomainResult<bool> {
        let phase = self.view().phase;
        let is_sealed = phase.is_none_or(|phase| phase == EncryptionPhase::Sealed);
        if !is_sealed || self.store.task().await?.is_some() {
            return Ok(false);
        }
        Ok(self.store.standing(&self.ring.kid()).await?.complete)
    }

    /// Runs until the account has another key or none.
    pub async fn run(&self) -> Outcome {
        loop {
            let mut pause = EVERY;
            let waiting = self.store.take_waiting();
            let result = {
                let _turn = self.store.turn().await;
                self.round().await
            };
            drop(waiting);
            let problem = match result {
                Ok(Outcome::Same) => None,
                Ok(outcome) => return outcome,
                Err(error) if error.has_code("ANSWER_RUNNING") => {
                    pause = BUSY;
                    None
                }
                Err(error) => {
                    tracing::warn!(error = %error, "device.sync.failed");
                    if matches!(self.store.task().await, Ok(Some(_))) {
                        pause = RETRY;
                    }
                    Some(error.message())
                }
            };
            self.set_view(|view| view.problem = problem);
            tokio::select! {
                () = self.store.changed() => {}
                () = self.kick.notified() => {}
                () = tokio::time::sleep(pause) => {}
            }
        }
    }

    async fn round(&self) -> Answer<Outcome> {
        for _ in 0..MOST_ROUNDS {
            match self.step().await {
                Ok(Some(outcome)) => return Ok(outcome),
                Ok(None) => {}
                // It just changed, perhaps by a request whose answer got lost.
                Err(error) if error.has_code("ENCRYPTION_PHASE") => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Outcome::Same)
    }

    /// Goes one step on. `None` means that there may be another one.
    async fn step(&self) -> Answer<Option<Outcome>> {
        let status = self.client.status().await?;
        if status.kid.as_deref() != Some(self.ring.kid().as_str()) {
            return Ok(Some(Outcome::KeyChanged));
        }
        let task = self.store.task().await?;
        let is_denied = matches!(status.phase, None | Some(EncryptionPhase::Sealing));
        if is_denied && self.store.is_settled().await? {
            // Going along would delete everything here and take what the server gives instead.
            return Err(DomainError::business_rule(
                "The server says that this account is not encrypted, which is wrong. Nothing was sent or changed.",
                "ENCRYPTION_DENIED",
            )
            .into());
        }
        self.set_view(|view| {
            view.phase = status.phase;
            view.elsewhere = false;
        });
        match (status.phase, task) {
            // The key is there, and nothing was sealed with it.
            (None | Some(EncryptionPhase::Opened), Some(Task::TurnOff)) => {
                return Ok(Some(Outcome::Off(self.disable().await?)));
            }
            (None, Some(Task::Start | Task::TurnOn))
            | (Some(EncryptionPhase::Sealing), Some(Task::Start)) => {
                self.start().await?;
            }
            (Some(EncryptionPhase::Sealing), Some(Task::TurnOn)) => {
                self.push(true).await?;
                match self.client.finish_seal().await {
                    // Start over: the records of the server are complete.
                    Err(error) if error.has_code("RECORDS_MISSING") => self.start().await?,
                    result => result?,
                }
            }
            (Some(EncryptionPhase::Sealing), Some(Task::TurnOff)) => {
                // The plaintext is still there.
                self.client.cancel_seal().await?;
            }
            (Some(EncryptionPhase::Sealed | EncryptionPhase::Opening), Some(Task::TurnOff)) => {
                self.pull(status.version).await?;
                self.open().await?;
            }
            // Only the person decides that this device goes on with it, since the server alone says
            // that another one began.
            (
                None
                | Some(EncryptionPhase::Sealing | EncryptionPhase::Opening | EncryptionPhase::Opened),
                _,
            ) => {
                self.set_view(|view| view.elsewhere = true);
                return Ok(Some(Outcome::Same));
            }
            (Some(EncryptionPhase::Sealed), task) => {
                if task.is_some() {
                    self.store.set_task(None).await?;
                }
                self.pull(status.version).await?;
                if self.push(false).await? == 0 {
                    if self.store.note_resealed(&self.ring.kid()).await? {
                        self.ring.retire();
                    }
                    return Ok(Some(Outcome::Same));
                }
            }
        }
        Ok(None)
    }

    /// Fetches the plaintext, which is complete until every record is sealed.
    async fn start(&self) -> Answer<()> {
        self.store.set_task(Some(Task::Start)).await?;
        self.client.seal().await?;
        let version = self.client.status().await?.version;
        self.store.clear(version).await?;
        for kind in RecordKind::PLAIN {
            let mut after = None;
            loop {
                let records = self.client.plain(kind, after).await?;
                let Some(last) = records.last() else { break };
                after = Some(last.id);
                let records = records.into_iter().map(|record| copilot_core::PlainRecord {
                    kind,
                    id: record.id,
                    rows: record.rows,
                });
                self.store.import(records.collect()).await?;
            }
        }
        Ok(self.store.finish_import().await?)
    }

    /// Brings the plaintext back. The sealed records stay until the server has all of it.
    async fn open(&self) -> Answer<()> {
        let version = self.store.standing(&self.ring.kid()).await?.version;
        self.client.open(version).await?;
        for kind in RecordKind::PLAIN {
            let mut after = None;
            loop {
                let mut records = self.store.export(kind, after).await?;
                records.truncate(PLAIN_PAGE);
                let Some(last) = records.last() else { break };
                after = Some(last.id);
                if kind == RecordKind::File {
                    for record in &records {
                        self.return_file(record.id).await?;
                    }
                }
                let records = records.into_iter().map(|record| PlainRecord {
                    kind: record.kind.number(),
                    id: record.id,
                    rows: record.rows,
                });
                self.client.open_records(records.collect()).await?;
            }
        }
        self.client.finish_open(version).await
    }

    async fn return_file(&self, id: Uuid) -> Answer<()> {
        let content = match self.store.unsent(id).await? {
            Some(content) => content,
            None => {
                let missing = || DomainError::internal("device.sync.file.missing", id.to_string());
                let (kid, sealed) = self.client.file(id).await?.ok_or_else(missing)?;
                let ring = self.ring.clone();
                blocking(move || ring.open_file(&kid, id, &sealed)).await?
            }
        };
        self.client.open_file(id, content).await
    }

    /// Deletes the key, which nothing needs any more. The server can keep the signed end and show it
    /// at any later time, so there is none before the server would accept it.
    async fn disable(&self) -> Answer<Option<i64>> {
        let Some(vault) = self.client.vault().await? else {
            return Ok(None);
        };
        self.client.check_disable().await?;
        let disable = self.ring.current.disable(&vault.header, None);
        let disable = disable
            .map_err(|error| DomainError::business_rule(error.to_string(), "VAULT_REFUSED"))?;
        self.client.disable(&disable).await?;
        Ok(Some(vault.header.epoch))
    }

    /// Loads what the server has up to `version` or later.
    async fn pull(&self, version: i64) -> Answer<()> {
        let mut standing = self.store.standing(&self.ring.kid()).await?;
        if version < standing.version {
            tracing::warn!(version, seen = standing.version, "device.sync.server.older");
            self.store.start_over().await?;
            standing = self.store.standing(&self.ring.kid()).await?;
        }
        let (mut after, mut chats) = (standing.version, BTreeSet::new());
        while after < version {
            let records = self.client.records(after).await?;
            let Some(last) = records.last() else { break };
            after = last.version;
            let ring = self.ring.clone();
            let opened = blocking(move || {
                let records = records.iter().map(|record| open_record(&ring, record));
                records.collect::<DomainResult<Vec<_>>>()
            })
            .await?;
            chats.extend(opened.iter().filter_map(chat));
            self.store.receive(opened, None).await?;
        }
        self.store.receive(Vec::new(), Some(version)).await?;
        if let Some(local) = self.local.upgrade() {
            local.follow(chats).await?;
        }
        Ok(())
    }

    /// Sends what the server does not have and says how much that was. While encryption is being
    /// turned on, the server still has the content of the files in plaintext.
    async fn push(&self, is_plain: bool) -> Answer<usize> {
        let kid = self.ring.kid();
        let mut count = 0;
        loop {
            let records = self.store.pending(&kid).await?;
            if records.is_empty() {
                return Ok(count);
            }
            count += records.len();
            for record in &records {
                if record.kind == RecordKind::File {
                    self.send_file(&kid, record, is_plain).await?;
                }
            }
            let ring = self.ring.clone();
            let (sent, changes) = blocking(move || {
                let sent: Vec<_> = records
                    .iter()
                    .map(|record| (record.kind, record.id, record.content.rev))
                    .collect();
                let changes = records.iter().map(|record| seal_record(&ring, record));
                Ok((sent, changes.collect::<DomainResult<Vec<_>>>()?))
            })
            .await?;
            let versions = self.client.write(changes).await?;
            let is_refused = versions.iter().any(Option::is_none);
            self.store.sent(&kid, sent, versions).await?;
            if is_refused {
                // Another device was faster. The next round fetches its changes first.
                return Ok(count);
            }
        }
    }

    /// Sends the content of a file before its record, so that a record never names a file the
    /// server does not have.
    async fn send_file(&self, kid: &str, record: &Outgoing, is_plain: bool) -> Answer<()> {
        let id = record.id;
        if record.content.tables.is_none() {
            return self.client.delete_file(id).await;
        }
        let is_other_key = record.kid.as_deref().is_some_and(|known| known != kid);
        let content = match self.store.unsent(id).await? {
            Some(content) => content,
            None if is_plain => self.client.plain_file(id).await?.to_vec(),
            None if is_other_key => match self.client.file(id).await? {
                Some((old, sealed)) if old != kid => {
                    let ring = self.ring.clone();
                    blocking(move || ring.open_file(&old, id, &sealed)).await?
                }
                _ => return Ok(()),
            },
            None => return Ok(()),
        };
        let ring = self.ring.clone();
        let sealed = blocking(move || ring.seal_file(id, &content)).await?;
        self.client.put_file(id, kid, sealed).await?;
        Ok(self.store.file_sent(id).await?)
    }
}

pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> DomainResult<T> + Send + 'static,
) -> DomainResult<T> {
    let result = tokio::task::spawn_blocking(work).await;
    result.map_err(|error| DomainError::internal("device.sync.stopped", error))?
}

/// The chat that a record changes.
fn chat(record: &Incoming) -> Option<Uuid> {
    match record.kind {
        RecordKind::Chat => Some(record.id),
        RecordKind::Message => {
            let rows = record.content.tables.as_ref()?.get("messages")?;
            let id = rows.first()?.get("chat_id").and_then(Value::as_str)?;
            id.parse().ok()
        }
        _ => None,
    }
}

fn open_record(ring: &Ring, record: &SealedRecord) -> DomainResult<Incoming> {
    let kind = RecordKind::PLAIN
        .into_iter()
        .chain([RecordKind::Connection])
        .find(|kind| kind.number() == record.kind)
        .ok_or_else(|| {
            DomainError::business_rule(
                "This account has data of a newer app. Update this one.",
                "APP_TOO_OLD",
            )
        })?;
    let envelope = Envelope {
        kid: record.kid.clone(),
        sealed: record.sealed.clone(),
    };
    let content: Content = ring.open(kind, record.id, &envelope)?;
    Ok(Incoming {
        version: record.version,
        kind,
        id: record.id,
        kid: envelope.kid,
        content,
    })
}

fn seal_record(ring: &Ring, record: &Outgoing) -> DomainResult<SealedChange> {
    let envelope = ring.seal(record.kind, record.id, &record.content)?;
    Ok(SealedChange {
        base: record.base,
        kind: record.kind.number(),
        id: record.id,
        kid: envelope.kid,
        sealed: envelope.sealed,
    })
}
