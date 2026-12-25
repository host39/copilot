//! `/app`: what the window of the Linux and Android apps asks the app itself. The server has none
//! of these routes (docs/adr/013-encrypted-accounts.md).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::provider::{Preset, ProviderApi, ProviderKind, ProviderResponse};
use crate::shared::redacted;

/// `GET /app`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    /// The address of the server; `null` until the person connects to one.
    pub server: Option<String>,
}

/// `PUT /app`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ConnectRequest {
    pub server: String,
}

/// Where the encryption of the account stands on this device.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum AppEncryptionState {
    Off,
    /// The account is encrypted, and this device does not have the key.
    Locked,
    /// The server says that encryption is off, which only the person can confirm.
    Unproven,
    /// The records are on their way from the server.
    Loading,
    TurningOn,
    TurningOff,
    On,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum UnlockWayKind {
    /// The password of the sign-in.
    Password,
    Passphrase,
    RecoveryKey,
}

/// One way to unlock the account.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UnlockWay {
    pub id: String,
    pub kind: UnlockWayKind,
    pub label: String,
    /// The password of the sign-in changed since, so this way no longer works.
    pub stale: bool,
}

/// `GET /app/encryption`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct AppEncryption {
    pub state: AppEncryptionState,
    /// Another device does what `state` says. This one can take over.
    pub elsewhere: bool,
    /// Why the last exchange with the server did not work.
    pub problem: Option<String>,
    /// Changes that the server does not have yet.
    #[cfg_attr(test, ts(type = "number"))]
    pub unsent: u64,
    /// The key stays in the secret store of the system. Without one the person unlocks the
    /// account at every start.
    pub remembered: bool,
    pub ways: Vec<UnlockWay>,
}

/// `POST /app/encryption/recovery-key`: a new recovery key, which the person writes down before
/// it is used.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct RecoveryKeyResponse {
    pub recovery_key: String,
}

/// `POST /app/encryption` turns encryption on, `PUT /app/encryption/key` replaces the key.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct NewKeyRequest {
    pub recovery_key: String,
    /// What the sign-in with the password gave the page, never the password itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}

/// `POST /app/encryption/unlock`, and `PUT /app/encryption/ways` for a new way.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UnlockRequest {
    pub kind: UnlockWayKind,
    /// The passphrase, the recovery key, or what the sign-in with the password gave the page.
    pub secret: String,
}

/// `POST /app/connections` and `PUT /app/connections/{key}`: a connection to an AI provider that
/// belongs to an encrypted account.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRequest {
    pub name: String,
    pub preset: Preset,
    /// Only for the `custom` preset, which speaks both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ProviderKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<ProviderApi>,
    /// Absent takes the preset's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Absent keeps the stored key, `null` removes it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::patch::nullable"
    )]
    pub api_key: Option<Option<String>>,
    /// Every custom header; `null` keeps the stored value of that name.
    #[serde(default)]
    pub headers: BTreeMap<String, Option<String>>,
    /// The ids of the models to offer. Empty offers every model of the provider.
    #[serde(default)]
    pub models: Vec<String>,
}

/// One of `GET /app/connections`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ConnectionResponse {
    pub provider: ProviderResponse,
    /// The ids of the models that the person chose. Empty offers every model of the provider.
    pub models: Vec<String>,
}

/// `PUT /app/background-models`: what works on documents besides the model of a chat. Texts and
/// pictures of them go to the connection that has the model.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct BackgroundModels {
    /// Finds passages by their meaning. `null`: by words only.
    pub search: Option<SearchModelChoice>,
    /// Reads the pages without text. `null`: nobody does.
    pub scans: Option<ModelChoice>,
}

/// A model that gives vectors for texts.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SearchModelChoice {
    pub connection_id: Uuid,
    /// The id that the provider gives it.
    pub model: String,
    /// What the model expects before a question. Many expect nothing.
    #[serde(default)]
    pub query_prefix: String,
    /// What the model expects before a passage. `{title}` becomes the name of the file.
    #[serde(default)]
    pub document_prefix: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub connection_id: Uuid,
    /// The id that the provider gives it.
    pub model: String,
}

/// `GET /app/background-models`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct BackgroundModelsResponse {
    pub models: BackgroundModels,
    /// How many files this device has not given to the model for the search yet.
    #[cfg_attr(test, ts(type = "number"))]
    pub files: u64,
    /// Why that model did not answer last time.
    pub error: Option<String>,
}

macro_rules! hide {
    ($($name:ident),*) => {
        $(impl std::fmt::Debug for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(concat!(stringify!($name), "(***)"))
            }
        })*
    };
}

hide!(RecoveryKeyResponse, NewKeyRequest, UnlockRequest);

impl std::fmt::Debug for ConnectionRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConnectionRequest")
            .field("name", &self.name)
            .field("preset", &self.preset)
            .field("api_key", &redacted(self.api_key.iter().flatten().next()))
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}
