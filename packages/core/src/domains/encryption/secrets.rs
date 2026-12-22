//! The secrets of tool servers in a plaintext record. The server's database keeps them sealed
//! under its own key, which no device has, so they are opened on the way out and sealed again on
//! the way in.

use serde_json::Value;
use uuid::Uuid;

use crate::ports::secret_cipher::{SECRET_UNREADABLE, SealContext, SecretCipher};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::UserId;

const TABLE: &str = "tool_servers";
const TOKENS: &str = "oauth_tokens_sealed";
const COLUMNS: [&str; 4] = [
    "env_sealed",
    "headers_sealed",
    "oauth_client_secret_sealed",
    TOKENS,
];

/// Opens every secret of a tool server's record. One that no longer opens is left out, and the
/// person enters it again, as on the server.
pub(crate) fn open(
    cipher: &dyn SecretCipher,
    user: UserId,
    id: Uuid,
    rows: &mut Value,
) -> DomainResult<()> {
    each(user, id, rows, |sealed, context| {
        match cipher.open(sealed, context) {
            Ok(secret) => Ok(Some(secret.expose().to_vec())),
            Err(error) if error.code() == SECRET_UNREADABLE => Ok(None),
            Err(error) => Err(error),
        }
    })
}

/// Seals every secret of a tool server's record.
pub(crate) fn seal(
    cipher: &dyn SecretCipher,
    user: UserId,
    id: Uuid,
    rows: &mut Value,
) -> DomainResult<()> {
    each(user, id, rows, |plain, context| {
        cipher.seal(plain, context).map(Some)
    })
}

fn each(
    user: UserId,
    id: Uuid,
    rows: &mut Value,
    change: impl Fn(&[u8], &SealContext) -> DomainResult<Option<Vec<u8>>>,
) -> DomainResult<()> {
    let servers = rows.get_mut(TABLE).and_then(Value::as_array_mut);
    for server in servers.into_iter().flatten() {
        let Some(server) = server.as_object_mut() else {
            return Err(malformed());
        };
        for column in COLUMNS {
            let Some(value) = server.get_mut(column).filter(|value| !value.is_null()) else {
                continue;
            };
            let bytes = value.as_str().and_then(from_hex).ok_or_else(malformed)?;
            let context = SealContext {
                table: TABLE,
                column,
                row_id: id,
                user_id: user,
            };
            let changed = change(&bytes, &context)?;
            let is_gone = changed.is_none();
            *value = changed.map_or(Value::Null, |bytes| Value::String(to_hex(&bytes)));
            if is_gone && column == TOKENS {
                server.insert("oauth_expires_at".to_owned(), Value::Null);
                server.insert("oauth_refreshable".to_owned(), Value::Bool(false));
            }
        }
    }
    Ok(())
}

pub(crate) fn malformed() -> DomainError {
    DomainError::validation("A record is malformed.")
}

/// Bytes as Postgres writes them in JSON: `\x` and two digits each.
fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut text = String::with_capacity(2 + bytes.len() * 2);
    text.push_str("\\x");
    for byte in bytes {
        // Writing to a string cannot fail.
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits = text.strip_prefix("\\x")?.as_bytes();
    let (pairs, rest) = digits.as_chunks();
    if !rest.is_empty() || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16).unwrap_or_default() as u8;
    let bytes = pairs
        .iter()
        .map(|&[high, low]| digit(high) << 4 | digit(low));
    Some(bytes.collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::FakeCipher;

    #[test]
    fn secrets_leave_opened_and_come_back_sealed() {
        let (cipher, user, id) = (
            FakeCipher::new(),
            UserId::new(Uuid::now_v7()),
            Uuid::now_v7(),
        );
        let plain = json!({ "tool_servers": [
            { "name": "Docs", "headers_sealed": to_hex(b"{}"), "env_sealed": null }
        ] });
        let mut rows = plain.clone();
        seal(&cipher, user, id, &mut rows).unwrap();
        assert_ne!(rows, plain);
        open(&cipher, user, id, &mut rows).unwrap();
        assert_eq!(rows, plain);
    }

    #[test]
    fn a_secret_that_no_longer_opens_is_left_out() {
        let (cipher, user, id) = (
            FakeCipher::new(),
            UserId::new(Uuid::now_v7()),
            Uuid::now_v7(),
        );
        let mut rows = json!({ "tool_servers": [{
            "oauth_tokens_sealed": to_hex(b"token"),
            "oauth_expires_at": "2026-12-22T00:00:00Z",
            "oauth_refreshable": true
        }] });
        seal(&cipher, user, id, &mut rows).unwrap();
        cipher.rotate();
        open(&cipher, user, id, &mut rows).unwrap();
        let expected = json!({ "tool_servers": [{
            "oauth_tokens_sealed": null,
            "oauth_expires_at": null,
            "oauth_refreshable": false
        }] });
        assert_eq!(rows, expected);
    }

    #[test]
    fn refuses_what_is_not_hex() {
        let (cipher, user, id) = (
            FakeCipher::new(),
            UserId::new(Uuid::now_v7()),
            Uuid::now_v7(),
        );
        for text in ["abc", "\\xabc", "\\x+1"] {
            let mut rows = json!({ "tool_servers": [{ "env_sealed": text }] });
            assert!(seal(&cipher, user, id, &mut rows).is_err(), "{text}");
        }
    }
}
