//! The key of an account and the ones it replaced. All cryptography is RSAuth's.

use copilot_core::{DomainError, DomainResult, RecordKind};
use rsauth::vault::{Envelope, Keys, OsRandom, RetiredKey, VaultError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

const RECORD: &str = "copilot/record/v1";
const FILE: &str = "copilot/file/v1";
const DEVICE: &str = "copilot/device/v1";
/// More than anyone replaces.
const MOST_RETIRED: usize = 1000;

#[derive(Clone)]
pub struct Ring {
    pub current: Keys,
    /// Until everything is sealed with the current one, the others open the rest.
    old: Vec<Keys>,
}

impl Ring {
    pub fn new(current: Keys, retired: &[RetiredKey]) -> Self {
        let mut old: Vec<Keys> = Vec::new();
        while old.len() < MOST_RETIRED {
            let last = old.last().unwrap_or(&current);
            let kid = last.kid().to_string();
            let before = retired
                .iter()
                .find(|retired| retired.next_kid.as_deref() == Some(kid.as_str()));
            let Some(keys) = before.and_then(|retired| last.open_retired(retired).ok()) else {
                break;
            };
            old.push(keys);
        }
        Self { current, old }
    }

    pub fn kid(&self) -> String {
        self.current.kid().to_string()
    }

    fn keys(&self, kid: &str) -> DomainResult<&Keys> {
        let mut all = std::iter::once(&self.current).chain(&self.old);
        all.find(|keys| keys.kid().to_string() == kid)
            .ok_or_else(|| damaged(&VaultError::OtherKey))
    }

    pub fn seal(
        &self,
        kind: RecordKind,
        id: Uuid,
        value: &impl Serialize,
    ) -> DomainResult<Envelope> {
        self.current
            .seal_value(&mut OsRandom, RECORD, kind.as_str(), &id.to_string(), value)
            .map_err(|error| damaged(&error))
    }

    pub fn open<T: DeserializeOwned>(
        &self,
        kind: RecordKind,
        id: Uuid,
        envelope: &Envelope,
    ) -> DomainResult<T> {
        self.keys(&envelope.kid)?
            .open_value(RECORD, kind.as_str(), &id.to_string(), envelope)
            .map_err(|error| damaged(&error))
    }

    pub fn seal_file(&self, id: Uuid, content: &[u8]) -> DomainResult<Vec<u8>> {
        self.current
            .seal_file(&mut OsRandom, FILE, &id.to_string(), content)
            .map_err(|error| damaged(&error))
    }

    pub fn open_file(&self, kid: &str, id: Uuid, sealed: &[u8]) -> DomainResult<Vec<u8>> {
        let opened = self.keys(kid)?.open_file(FILE, &id.to_string(), sealed);
        opened
            .map(|content| content.to_vec())
            .map_err(|error| damaged(&error))
    }

    /// Seals what only this device keeps for the account `user`.
    pub fn seal_here(&self, user: Uuid, value: &impl Serialize) -> DomainResult<Envelope> {
        self.current
            .seal_value(&mut OsRandom, DEVICE, "store", &user.to_string(), value)
            .map_err(|error| damaged(&error))
    }

    pub fn open_here<T: DeserializeOwned>(
        &self,
        user: Uuid,
        envelope: &Envelope,
    ) -> DomainResult<T> {
        self.keys(&envelope.kid)?
            .open_value(DEVICE, "store", &user.to_string(), envelope)
            .map_err(|error| damaged(&error))
    }
}

fn damaged(error: &VaultError) -> DomainError {
    DomainError::business_rule(error.to_string(), "ENCRYPTION_DAMAGED")
}
