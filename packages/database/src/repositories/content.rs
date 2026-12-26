//! Server-sealed user text. The adapter checks every field against the same registry used
//! for rotation. A damaged value fails the read without displaying a credential prompt.

use copilot_core::{DomainError, DomainResult, SealContext, SecretCipher, UserId};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::repositories::store::PgStore;

pub(super) struct Content<'a> {
    cipher: &'a dyn SecretCipher,
    table: &'static str,
    row_id: Uuid,
    user_id: UserId,
}

impl PgStore {
    pub(super) fn content(&self, user: UserId, table: &'static str, row_id: Uuid) -> Content<'_> {
        Content {
            cipher: self.cipher.as_ref(),
            table,
            row_id,
            user_id: user,
        }
    }
}

impl Content<'_> {
    fn at(&self, column: &'static str) -> SealContext {
        SealContext {
            table: self.table,
            column,
            row_id: self.row_id,
            user_id: self.user_id,
        }
    }

    pub(super) fn seal(&self, column: &'static str, text: &str) -> DomainResult<Vec<u8>> {
        self.seal_bytes(column, text.as_bytes())
    }

    pub(super) fn open(&self, column: &'static str, sealed: &[u8]) -> DomainResult<String> {
        String::from_utf8(self.open_bytes(column, sealed)?).map_err(|_| unreadable())
    }

    pub(super) fn seal_json<T: Serialize + ?Sized>(
        &self,
        column: &'static str,
        value: &T,
    ) -> DomainResult<Vec<u8>> {
        let bytes = serde_json::to_vec(value).map_err(|_| unreadable())?;
        self.seal_bytes(column, &bytes)
    }

    pub(super) fn open_json<T: DeserializeOwned>(
        &self,
        column: &'static str,
        sealed: &[u8],
    ) -> DomainResult<T> {
        serde_json::from_slice(&self.open_bytes(column, sealed)?).map_err(|_| unreadable())
    }

    pub(super) fn seal_bytes(&self, column: &'static str, bytes: &[u8]) -> DomainResult<Vec<u8>> {
        self.cipher.seal(bytes, &self.at(column))
    }

    pub(super) fn open_bytes(&self, column: &'static str, sealed: &[u8]) -> DomainResult<Vec<u8>> {
        self.cipher
            .open(sealed, &self.at(column))
            .map(|plain| plain.expose().to_vec())
            .map_err(|_| unreadable())
    }
}

pub(super) fn unreadable() -> DomainError {
    DomainError::internal(
        "database.content.unreadable",
        "Stored user content cannot be opened.",
    )
}
