//! Whether a tool server's stored secrets still open.

use crate::ports::secret_cipher::{SECRET_UNREADABLE, SealContext, SecretCipher};
use crate::shared::errors::DomainResult;

/// Whether a stored secret can be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyState {
    /// Nothing stored.
    Missing,
    /// Stored, and it opens.
    Set,
    /// Stored, but it no longer opens (the `SECRET_KEY` changed): it must be entered again.
    Unreadable,
}

impl KeyState {
    /// `Set` when a secret is stored, without opening it (lists and writes).
    pub fn stored(sealed: Option<&[u8]>) -> Self {
        if sealed.is_some() {
            Self::Set
        } else {
            Self::Missing
        }
    }

    /// Whether the stored secret opens under `context`: `Unreadable` when it no longer does
    /// (`SECRET_UNREADABLE`); any other failure is returned.
    pub fn check(
        cipher: &dyn SecretCipher,
        sealed: Option<&[u8]>,
        context: &SealContext,
    ) -> DomainResult<Self> {
        let Some(sealed) = sealed else {
            return Ok(Self::Missing);
        };
        match cipher.open(sealed, context) {
            Ok(_) => Ok(Self::Set),
            Err(error) if error.code() == SECRET_UNREADABLE => Ok(Self::Unreadable),
            Err(error) => Err(error),
        }
    }
}
