//! The routes of the server that an encrypted account needs, for one signed-in person.

use std::sync::{Arc, PoisonError, RwLock};

use axum::body::{Bytes, to_bytes};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderValue, Method, Request};
use copilot_contracts::{
    DetailsResponse, EncryptionStatus, ErrorResponse, ListResponse, OpenRecordsRequest,
    OpenRequest, PlainRecord, SealedChange, SealedRecord, WriteSealedRequest, WrittenSealed,
};
use copilot_core::{DomainError, RecordKind};
use rsauth::vault::{Change, Header, NewVault, RetiredKey, Rotation, Sharing};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;

use crate::error::{Answer, DeviceError, place};
use crate::remote::{KEY_ID, Remote};

const JSON: &str = "application/json";
const BYTES: &str = "application/octet-stream";
/// More than any answer of the server has.
const ANSWER_MAX: usize = 1024 * 1024 * 1024;

#[derive(Clone)]
pub struct Client {
    remote: Arc<Remote>,
    pub server: Url,
    /// The session of the window, `Bearer …`.
    token: Arc<RwLock<HeaderValue>>,
}

/// What the server knows about a vault.
#[derive(Debug)]
pub struct Vault {
    pub header: Header,
    /// The slots of a sign-in password that changed since.
    pub stale: Vec<String>,
}

impl Client {
    pub fn new(remote: Arc<Remote>, server: Url, token: HeaderValue) -> Self {
        Self {
            remote,
            server,
            token: Arc::new(RwLock::new(token)),
        }
    }

    pub fn token(&self) -> HeaderValue {
        let token = self.token.read().unwrap_or_else(PoisonError::into_inner);
        token.clone()
    }

    pub fn set_token(&self, token: HeaderValue) {
        *self.token.write().unwrap_or_else(PoisonError::into_inner) = token;
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        kid: Option<&str>,
        (kind, body): (&str, Vec<u8>),
    ) -> Answer<(Option<String>, Bytes)> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(AUTHORIZATION, self.token())
            .header(CONTENT_TYPE, kind);
        if let Some(kid) = kid {
            request = request.header(KEY_ID, kid);
        }
        let request = request
            .body(Bytes::from(body))
            .map_err(|error| DomainError::internal("device.request.invalid", error))?;
        let response = self.remote.send(&self.server, request).await?;
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, ANSWER_MAX)
            .await
            .map_err(|error| DeviceError::Unreachable(error.to_string()))?;
        if parts.status.is_success() {
            let kid = parts.headers.get(KEY_ID);
            let kid = kid.and_then(|kid| kid.to_str().ok()).map(str::to_owned);
            return Ok((kid, body));
        }
        let error = serde_json::from_slice::<ErrorResponse>(&body)
            .unwrap_or_else(|_| ErrorResponse::new("The server refused.", "SERVER_REFUSED"));
        Err(DeviceError::Refused(parts.status, Box::new(error)))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Answer<T> {
        let (_, body) = self
            .send(Method::GET, path, None, (JSON, Vec::new()))
            .await?;
        Ok(serde_json::from_slice(&body).map_err(|error| unreadable(place(&error)))?)
    }

    async fn details<T: DeserializeOwned>(&self, path: &str) -> Answer<T> {
        let details: DetailsResponse<T> = self.get(path).await?;
        Ok(details.data)
    }

    async fn list<T: DeserializeOwned>(&self, path: &str) -> Answer<Vec<T>> {
        let list: ListResponse<T> = self.get(path).await?;
        Ok(list.items)
    }

    async fn command(&self, method: Method, path: &str, body: &impl Serialize) -> Answer<Bytes> {
        let body = serde_json::to_vec(body).map_err(|error| unreadable(place(&error)))?;
        let (_, body) = self.send(method, path, None, (JSON, body)).await?;
        Ok(body)
    }

    /// The id of the person.
    pub async fn who(&self) -> Answer<Uuid> {
        let user: Value = self.details("/api/auth/me").await?;
        let id = user["id"].as_str().and_then(|id| id.parse().ok());
        Ok(id.ok_or_else(|| unreadable("no id"))?)
    }

    pub async fn status(&self) -> Answer<EncryptionStatus> {
        self.details("/api/encryption").await
    }

    /// `None` when the account has no vault.
    pub async fn vault(&self) -> Answer<Option<Vault>> {
        let vault: Value = match self.details("/api/auth/vault").await {
            Ok(vault) => vault,
            Err(error) if error.has_code("VAULT_MISSING") => return Ok(None),
            Err(error) => return Err(error),
        };
        let slots = vault["slots"].as_array().into_iter().flatten();
        let stale = slots
            .filter(|slot| slot["stale"] == json!(true))
            .filter_map(|slot| slot["id"].as_str().map(str::to_owned))
            .collect();
        let header = serde_json::from_value(vault).map_err(|error| unreadable(place(&error)))?;
        Ok(Some(Vault { header, stale }))
    }

    /// The epoch of a new vault.
    pub async fn next_epoch(&self) -> Answer<i64> {
        let next: Value = self.details("/api/auth/vault/next").await?;
        let epoch = next["epoch"].as_i64();
        Ok(epoch.ok_or_else(|| unreadable("no epoch"))?)
    }

    pub async fn retired(&self) -> Answer<Vec<RetiredKey>> {
        self.list("/api/auth/vault/retired").await
    }

    /// The key for sharing, which RSAuth keeps with every vault. Copilot shares nothing with it.
    pub async fn sharing(&self) -> Answer<Sharing> {
        self.details("/api/auth/sharing").await
    }

    pub async fn create(&self, vault: &NewVault) -> Answer<()> {
        let path = "/api/auth/vault";
        self.command(Method::POST, path, vault).await.map(drop)
    }

    pub async fn change(&self, change: &Change) -> Answer<()> {
        let path = "/api/auth/vault";
        self.command(Method::PATCH, path, change).await.map(drop)
    }

    pub async fn rotate(&self, rotation: &Rotation) -> Answer<()> {
        let path = "/api/auth/vault/rotate";
        self.command(Method::POST, path, rotation).await.map(drop)
    }

    pub async fn used(&self, way: &str) -> Answer<()> {
        let path = format!("/api/auth/vault/slots/{way}/used");
        self.step(Method::POST, &path).await
    }

    /// A request without a body.
    async fn step(&self, method: Method, path: &str) -> Answer<()> {
        let sent = self.send(method, path, None, (JSON, b"{}".to_vec()));
        sent.await.map(drop)
    }

    /// Deletes the key `kid`.
    pub async fn disable(&self, kid: &str) -> Answer<()> {
        let path = "/api/encryption/disable";
        let body = json!({ "kid": kid });
        self.command(Method::POST, path, &body).await.map(drop)
    }

    /// The next records after the version `after`; empty after the last one.
    pub async fn records(&self, after: i64) -> Answer<Vec<SealedRecord>> {
        let path = format!("/api/encryption/records?after={after}");
        self.list(&path).await
    }

    /// The new version of each change, `None` where another device was faster.
    pub async fn write(&self, changes: Vec<SealedChange>) -> Answer<Vec<Option<i64>>> {
        let count = changes.len();
        let body = WriteSealedRequest { changes };
        let path = "/api/encryption/records";
        let written = self.command(Method::POST, path, &body).await?;
        let written: DetailsResponse<WrittenSealed> =
            serde_json::from_slice(&written).map_err(|error| unreadable(place(&error)))?;
        let versions = written.data.versions;
        if versions.len() != count {
            return Err(unreadable("another number of versions").into());
        }
        Ok(versions)
    }

    /// The id of the key of a file, and the file. `None` when the server has none.
    pub async fn file(&self, id: Uuid) -> Answer<Option<(String, Bytes)>> {
        let path = format!("/api/encryption/files/{id}");
        let file = self.send(Method::GET, &path, None, (JSON, Vec::new()));
        match file.await {
            Ok((Some(kid), sealed)) => Ok(Some((kid, sealed))),
            Ok((None, _)) => Err(unreadable("no key id").into()),
            Err(DeviceError::Refused(status, _)) if status.as_u16() == 404 => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn put_file(&self, id: Uuid, kid: &str, sealed: Vec<u8>) -> Answer<()> {
        let path = format!("/api/encryption/files/{id}");
        let sent = self.send(Method::PUT, &path, Some(kid), (BYTES, sealed));
        sent.await.map(drop)
    }

    pub async fn delete_file(&self, id: Uuid) -> Answer<()> {
        let path = format!("/api/encryption/files/{id}");
        self.step(Method::DELETE, &path).await
    }

    /// Fails when the server would refuse [`Self::seal`].
    pub async fn check_seal(&self) -> Answer<()> {
        self.step(Method::GET, "/api/encryption/seal").await
    }

    pub async fn seal(&self) -> Answer<()> {
        self.step(Method::POST, "/api/encryption/seal").await
    }

    pub async fn cancel_seal(&self) -> Answer<()> {
        self.step(Method::DELETE, "/api/encryption/seal").await
    }

    pub async fn finish_seal(&self) -> Answer<()> {
        self.step(Method::POST, "/api/encryption/seal/finish").await
    }

    /// The next plaintext records of a kind; empty after the last one.
    pub async fn plain(&self, kind: RecordKind, after: Option<Uuid>) -> Answer<Vec<PlainRecord>> {
        let after = after.map_or_else(String::new, |after| format!("&after={after}"));
        let path = format!("/api/encryption/plain?kind={}{after}", kind.number());
        self.list(&path).await
    }

    pub async fn plain_file(&self, id: Uuid) -> Answer<Bytes> {
        let path = format!("/api/encryption/plain/files/{id}");
        let file = self.send(Method::GET, &path, None, (JSON, Vec::new()));
        Ok(file.await?.1)
    }

    pub async fn open(&self, version: i64) -> Answer<()> {
        let body = OpenRequest { version };
        let path = "/api/encryption/open";
        self.command(Method::POST, path, &body).await.map(drop)
    }

    pub async fn cancel_open(&self) -> Answer<()> {
        self.step(Method::DELETE, "/api/encryption/open").await
    }

    pub async fn open_records(&self, records: Vec<PlainRecord>) -> Answer<()> {
        let body = OpenRecordsRequest { records };
        let path = "/api/encryption/open/records";
        self.command(Method::POST, path, &body).await.map(drop)
    }

    pub async fn open_file(&self, id: Uuid, content: Vec<u8>) -> Answer<()> {
        let path = format!("/api/encryption/open/files/{id}");
        let sent = self.send(Method::PUT, &path, None, (BYTES, content));
        sent.await.map(drop)
    }

    pub async fn finish_open(&self, version: i64) -> Answer<()> {
        let body = OpenRequest { version };
        let path = "/api/encryption/open/finish";
        self.command(Method::POST, path, &body).await.map(drop)
    }
}

fn unreadable(error: impl std::fmt::Display) -> DomainError {
    DomainError::internal("device.answer.unreadable", error.to_string())
}
