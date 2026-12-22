//! `/encryption`: accounts with end-to-end encryption (docs/adr/013-encrypted-accounts.md). Only
//! the Linux and Android apps use the records; the web app needs [`EncryptionStatus`].

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

/// Where an account is on the way between plaintext and ciphertext.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum EncryptionPhase {
    /// An app encrypts the records. The server still has all of them in plaintext.
    Sealing,
    /// The server has only encrypted records.
    Sealed,
    /// An app brings the plaintext back. The encrypted records are complete.
    Opening,
    /// The plaintext is back, and only the key is left to delete.
    Opened,
}

/// End-to-end encryption of the caller's account.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct EncryptionStatus {
    /// The id of the account's key. With one, only the apps can read the records.
    pub kid: Option<String>,
    /// `null` until an app starts to encrypt.
    pub phase: Option<EncryptionPhase>,
    /// The version of the last change of an encrypted record.
    #[cfg_attr(test, ts(type = "number"))]
    pub version: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, IntoParams, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct SealedQuery {
    /// Only records with a higher version.
    pub after: i64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SealedRecord {
    pub version: i64,
    pub kind: i16,
    pub id: Uuid,
    /// The key it is encrypted with.
    pub kid: String,
    /// base64url
    pub sealed: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SealedChange {
    /// The version of the record that the change was made from, 0 for a new record.
    pub base: i64,
    pub kind: i16,
    pub id: Uuid,
    pub kid: String,
    /// base64url
    pub sealed: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WriteSealedRequest {
    /// At most 2000, each record once.
    pub changes: Vec<SealedChange>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WrittenSealed {
    /// The new version of each change, or `null` where another device was faster.
    pub versions: Vec<Option<i64>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, IntoParams, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct PlainQuery {
    pub kind: i16,
    /// The id of the last record of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Uuid>,
}

/// A record in plaintext, on its way between the server and an app that turns encryption on or
/// off. It can hold the credentials of tool servers.
#[derive(Clone, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlainRecord {
    pub kind: i16,
    pub id: Uuid,
    /// The rows of each table the record is made of, by the table's name.
    #[schema(value_type = Object)]
    pub rows: Value,
}

impl std::fmt::Debug for PlainRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PlainRecord")
            .field("kind", &self.kind)
            .field("id", &self.id)
            .field("rows", &"***")
            .finish()
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenRecordsRequest {
    /// At most 200, each record once.
    pub records: Vec<PlainRecord>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenRequest {
    /// The version of the last change the app knows. Refused when there is a later one.
    pub version: i64,
}
