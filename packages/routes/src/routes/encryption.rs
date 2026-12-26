//! `/encryption`: records the server cannot read, and the way of an account between them and
//! plaintext (docs/adr/013-encrypted-accounts.md, docs/encryption.md). Not behind
//! [`plaintext_only`](crate::helpers::gate::plaintext_only). Only the person themselves gets
//! here.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use copilot_contracts::{
    DetailsResponse, EncryptionPhase, EncryptionStatus, ErrorResponse, ListResponse,
    OpenRecordsRequest, OpenRequest, PlainQuery, PlainRecord, SealedQuery, SealedRecord,
    WriteSealedRequest, WrittenSealed,
};
use copilot_core::shared::constants::{DOWNLOAD_CHUNK_BYTES, SHUTDOWN_DRAIN_SECS};
use copilot_core::{
    DomainError, DomainResult, Phase, RecordKind, SealedChange, SealedFile, UserId,
};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::ServerState;
use crate::helpers::auth::{Owner, Vault, VaultProof, base64url};
use crate::helpers::caller::{Caller, Session};
use crate::routes::files;
use crate::routes::path::{Id, Params};

/// The key id of a sealed file, in requests and answers.
const KEY_ID: HeaderName = HeaderName::from_static("x-key-id");
/// The body limit of records. One message can hold several large tool results.
pub const RECORDS_BODY_MAX: usize = 32 * 1024 * 1024;

pub fn router() -> OpenApiRouter<ServerState> {
    OpenApiRouter::new()
        .routes(routes!(status))
        .routes(routes!(check_seal, seal, cancel_seal))
        .routes(routes!(finish_seal))
        .routes(routes!(plain))
        .routes(routes!(plain_file))
        .routes(routes!(open, cancel_open))
        .routes(routes!(finish_open))
        .routes(routes!(check_disable, disable))
}

/// The routes with bodies of up to [`RECORDS_BODY_MAX`].
pub fn large() -> OpenApiRouter<ServerState> {
    OpenApiRouter::new()
        .routes(routes!(records, write_records))
        .routes(routes!(open_records))
}

/// The routes that read a file as it arrives.
pub fn streamed() -> OpenApiRouter<ServerState> {
    OpenApiRouter::new()
        .routes(routes!(file, put_file, delete_file))
        .routes(routes!(open_file))
}

/// Runs `step` to its end even when the connection is lost, so that nothing stops halfway.
async fn whole(
    step: impl Future<Output = DomainResult<()>> + Send + 'static,
) -> Result<StatusCode, HttpError> {
    let done = tokio::spawn(step).await;
    done.map_err(|error| DomainError::internal("api.encryption.step.failed", error))??;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/encryption",
    operation_id = "encryption_status",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses((status = OK, description = "Whether and how far the caller's account is encrypted", body = DetailsResponse<EncryptionStatus>))
)]
pub async fn status(
    State(state): State<ServerState>,
    Caller(caller): Caller,
) -> Result<Json<DetailsResponse<EncryptionStatus>>, HttpError> {
    let sealed = state.encryption.state(caller.user_id).await?;
    let data = EncryptionStatus {
        kid: state.gate.vault.kid(caller.user_id).await?,
        phase: sealed.map(|sealed| match sealed.phase {
            Phase::Sealing => EncryptionPhase::Sealing,
            Phase::Sealed => EncryptionPhase::Sealed,
            Phase::Opening => EncryptionPhase::Opening,
            Phase::Opened => EncryptionPhase::Opened,
        }),
        version: sealed.map_or(0, |sealed| sealed.version),
    };
    Ok(Json(DetailsResponse { data }))
}

#[utoipa::path(
    get,
    path = "/encryption/records",
    operation_id = "encryption_records",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(SealedQuery),
    responses((status = OK, description = "The next encrypted records by version, deleted ones included: at most 2000 or 8 MiB. More may follow until an answer is empty", body = ListResponse<SealedRecord>))
)]
pub async fn records(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Params(query): Params<SealedQuery>,
) -> Result<Json<ListResponse<SealedRecord>>, HttpError> {
    let records = state
        .encryption
        .records(caller.user_id, query.after)
        .await?;
    let items: Vec<SealedRecord> = records
        .into_iter()
        .map(|record| SealedRecord {
            version: record.version,
            kind: record.kind,
            id: record.id,
            kid: record.kid,
            sealed: base64url::encode(&record.sealed),
        })
        .collect();
    let total = items.len() as u64;
    Ok(Json(ListResponse { items, total }))
}

#[utoipa::path(
    post,
    path = "/encryption/records",
    operation_id = "encryption_write",
    tag = "encryption",
    security(("bearerAuth" = [])),
    request_body = WriteSealedRequest,
    responses(
        (status = OK, description = "What became of each change", body = DetailsResponse<WrittenSealed>),
        (status = BAD_REQUEST, description = "Too many records, one twice, or not base64url", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "All refused: another key (`ENCRYPTION_KEY_REPLACED`), no key (`ENCRYPTION_OFF`), full storage (`STORAGE_FULL`), or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn write_records(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<WriteSealedRequest>,
) -> Result<Json<DetailsResponse<WrittenSealed>>, HttpError> {
    let mut kids: Vec<&str> = body.changes.iter().map(|item| item.kid.as_str()).collect();
    kids.sort_unstable();
    kids.dedup();
    state.gate.vault.admit(caller.user_id, &kids).await?;
    let changes = body.changes.into_iter().map(|change| {
        let sealed = base64url::decode(&change.sealed)
            .ok_or_else(|| DomainError::validation("A record is not base64url."))?;
        Ok(SealedChange {
            base: change.base,
            kind: change.kind,
            id: change.id,
            kid: change.kid,
            sealed,
        })
    });
    let changes = changes.collect::<DomainResult<Vec<_>>>()?;
    let versions = state.encryption.write(caller.user_id, &changes).await?;
    let data = WrittenSealed { versions };
    Ok(Json(DetailsResponse { data }))
}

#[utoipa::path(
    get,
    path = "/encryption/files/{id}",
    operation_id = "encryption_file",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    responses(
        (status = OK, description = "The encrypted content, with the id of its key in `x-key-id`", content_type = "application/octet-stream"),
        (status = NOT_FOUND, description = "The caller has no such encrypted file", body = ErrorResponse)
    )
)]
pub async fn file(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<Response, HttpError> {
    let user = caller.user_id;
    let (kid, size) = state.encryption.file(user, id).await?;
    let slot = state.app.downloads.acquire(user).await;
    let service = Arc::clone(&state.encryption);
    let body = files::pieces(id, size, slot, move |offset| {
        let service = Arc::clone(&service);
        async move { service.piece(user, id, offset, DOWNLOAD_CHUNK_BYTES).await }
    });
    let kid = HeaderValue::try_from(kid)
        .map_err(|error| DomainError::internal("api.encryption.kid.invalid", error))?;
    let headers = [
        (
            CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        ),
        (CONTENT_LENGTH, HeaderValue::from(size)),
        (CACHE_CONTROL, HeaderValue::from_static("private, no-store")),
        (KEY_ID, kid),
    ];
    Ok((headers, body).into_response())
}

#[utoipa::path(
    put,
    path = "/encryption/files/{id}",
    operation_id = "encryption_put_file",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(
        ("id" = Uuid, Path, description = "The file's id"),
        ("x-key-id" = String, Header, description = "The key it is encrypted with")
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = NO_CONTENT, description = "Stored"),
        (status = PAYLOAD_TOO_LARGE, description = "Larger than an encrypted file can be", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Another key, no key, not in this phase, or the storage is full (`STORAGE_FULL`)", body = ErrorResponse)
    )
)]
pub async fn put_file(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, HttpError> {
    let kid = headers.get(KEY_ID).and_then(|kid| kid.to_str().ok());
    let kid = kid.ok_or_else(Vault::plaintext)?;
    state.gate.vault.admit(caller.user_id, &[kid]).await?;
    let _slot = state.app.uploads.acquire(caller.user_id).await;
    let sealed = files::whole(body, state.encryption.max_sealed_file()).await?;
    state.app.sessions.check(&session).await?;
    let kid = kid.to_owned();
    let file = SealedFile { kid, sealed };
    state.encryption.put_file(caller.user_id, id, &file).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/encryption/files/{id}",
    operation_id = "encryption_delete_file",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    responses(
        (status = NO_CONTENT, description = "Deleted, or not there"),
        (status = UNPROCESSABLE_ENTITY, description = "Not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn delete_file(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    state.encryption.delete_file(caller.user_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/encryption/seal",
    operation_id = "encryption_check_seal",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses(
        (status = NO_CONTENT, description = "The caller's account can be encrypted. Ask before making a key"),
        (status = UNPROCESSABLE_ENTITY, description = "The caller shares tool servers (`SHARES_TOOL_SERVERS`)", body = ErrorResponse)
    )
)]
pub async fn check_seal(
    State(state): State<ServerState>,
    Caller(caller): Caller,
) -> Result<StatusCode, HttpError> {
    state.encryption.check_seal(caller.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/encryption/seal",
    operation_id = "encryption_seal",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses(
        (status = NO_CONTENT, description = "Answers under way are stopped and the plaintext no longer changes. Read it, write it back encrypted, then finish. What was encrypted before is deleted"),
        (status = UNPROCESSABLE_ENTITY, description = "No key (`ENCRYPTION_OFF`), the caller shares tool servers (`SHARES_TOOL_SERVERS`), an answer does not stop (`ANSWER_RUNNING`), or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn seal(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    session: Session,
) -> Result<StatusCode, HttpError> {
    let user = caller.user_id;
    if state.gate.vault.kid(user).await?.is_none() {
        return Err(Vault::off().into());
    }
    state.encryption.check_seal(user).await?;
    whole(async move {
        // With a key, new requests are refused. Those under way still end.
        drop(state.gate.alone(user).await);
        state.app.sessions.check(&session).await?;
        state.encryption.seal(user).await?;
        stop_answers(&state, user).await
    })
    .await
}

/// Stops what still writes for `user` without a request. The scheduler starts nothing more once
/// the account is being sealed.
async fn stop_answers(state: &ServerState, user: UserId) -> DomainResult<()> {
    let wait = Duration::from_secs(SHUTDOWN_DRAIN_SECS);
    for chat in state.app.runs.chats(user) {
        if !state.app.runs.stop(chat, wait).await {
            tracing::warn!(chat_id = %chat, "api.encryption.seal.run-live");
            return Err(DomainError::business_rule(
                "An answer is still being written. Try again in a moment.",
                "ANSWER_RUNNING",
            ));
        }
    }
    state.app.compactions.stop_all(user);
    Ok(())
}

#[utoipa::path(
    delete,
    path = "/encryption/seal",
    operation_id = "encryption_cancel_seal",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses(
        (status = NO_CONTENT, description = "What was encrypted is deleted. The plaintext is as before and is used again once the key is deleted"),
        (status = UNPROCESSABLE_ENTITY, description = "Not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn cancel_seal(
    State(state): State<ServerState>,
    Caller(caller): Caller,
) -> Result<StatusCode, HttpError> {
    state.encryption.cancel_seal(caller.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/encryption/seal/finish",
    operation_id = "encryption_finish_seal",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses(
        (status = NO_CONTENT, description = "Every record is encrypted, and the plaintext is deleted"),
        (status = UNPROCESSABLE_ENTITY, description = "Records are missing (`RECORDS_MISSING`), or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn finish_seal(
    State(state): State<ServerState>,
    Caller(caller): Caller,
) -> Result<StatusCode, HttpError> {
    whole(async move { state.encryption.finish_seal(caller.user_id).await }).await
}

#[utoipa::path(
    get,
    path = "/encryption/plain",
    operation_id = "encryption_plain",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(PlainQuery),
    responses(
        (status = OK, description = "The next plaintext records of a kind by id, only while they are being encrypted: at most 200 or 8 MiB. More may follow until an answer is empty", body = ListResponse<PlainRecord>),
        (status = BAD_REQUEST, description = "No such kind", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn plain(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Params(query): Params<PlainQuery>,
) -> Result<Json<ListResponse<PlainRecord>>, HttpError> {
    let kind = kind(query.kind)?;
    let records = state.encryption.plain(caller.user_id, kind, query.after);
    let items: Vec<PlainRecord> = records
        .await?
        .into_iter()
        .map(|record| PlainRecord {
            kind: record.kind.number(),
            id: record.id,
            rows: record.rows,
        })
        .collect();
    let total = items.len() as u64;
    Ok(Json(ListResponse { items, total }))
}

fn kind(number: i16) -> DomainResult<RecordKind> {
    RecordKind::plain(number).ok_or_else(|| {
        DomainError::validation("There is no such kind of record.").with_field("kind")
    })
}

#[utoipa::path(
    get,
    path = "/encryption/plain/files/{id}",
    operation_id = "encryption_plain_file",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    responses(
        (status = OK, description = "The content of a file, only while it is being encrypted", content_type = "application/octet-stream"),
        (status = NOT_FOUND, description = "The caller has no such file", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn plain_file(
    State(state): State<ServerState>,
    caller: Caller,
    id: Id,
) -> Result<Response, HttpError> {
    state.encryption.check_plain(caller.0.user_id).await?;
    files::content(State(state.app), caller, id).await
}

#[utoipa::path(
    post,
    path = "/encryption/open",
    operation_id = "encryption_open",
    tag = "encryption",
    security(("bearerAuth" = [])),
    request_body = OpenRequest,
    responses(
        (status = NO_CONTENT, description = "The encrypted records no longer change. Send all of them in plaintext, then finish. What was sent before is deleted"),
        (status = UNPROCESSABLE_ENTITY, description = "There is a later version, or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn open(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<OpenRequest>,
) -> Result<StatusCode, HttpError> {
    state.encryption.open(caller.user_id, body.version).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/encryption/open",
    operation_id = "encryption_cancel_open",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses(
        (status = NO_CONTENT, description = "The plaintext that was sent is deleted, and the account is encrypted as before"),
        (status = UNPROCESSABLE_ENTITY, description = "Not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn cancel_open(
    State(state): State<ServerState>,
    Caller(caller): Caller,
) -> Result<StatusCode, HttpError> {
    state.encryption.cancel_open(caller.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/encryption/open/records",
    operation_id = "encryption_open_records",
    tag = "encryption",
    security(("bearerAuth" = [])),
    request_body = OpenRecordsRequest,
    responses(
        (status = NO_CONTENT, description = "Kept until the end. A record that is there already is replaced"),
        (status = BAD_REQUEST, description = "Too many records, or a malformed one", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Full storage (`STORAGE_FULL`), or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn open_records(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<OpenRecordsRequest>,
) -> Result<StatusCode, HttpError> {
    let records = body.records.into_iter().map(|record| {
        Ok(copilot_core::PlainRecord {
            kind: kind(record.kind)?,
            id: record.id,
            rows: record.rows,
        })
    });
    let records = records.collect::<DomainResult<Vec<_>>>()?;
    state.encryption.stage(caller.user_id, records).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/encryption/open/files/{id}",
    operation_id = "encryption_open_file",
    tag = "encryption",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = NO_CONTENT, description = "Kept until the end"),
        (status = PAYLOAD_TOO_LARGE, description = "Larger than a file may be", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The storage is full (`STORAGE_FULL`), or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn open_file(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
    body: Body,
) -> Result<StatusCode, HttpError> {
    let _slot = state.app.uploads.acquire(caller.user_id).await;
    let bytes = files::whole(body, state.encryption.max_file()).await?;
    state.app.sessions.check(&session).await?;
    let stored = state.encryption.stage_file(caller.user_id, id, bytes);
    stored.await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/encryption/open/finish",
    operation_id = "encryption_finish_open",
    tag = "encryption",
    security(("bearerAuth" = [])),
    request_body = OpenRequest,
    responses(
        (status = NO_CONTENT, description = "The plaintext is back. Excess schedules are turned off. The encrypted records are deleted and the key is left to delete"),
        (status = UNPROCESSABLE_ENTITY, description = "The records do not fit together or a file is missing (`RECORDS_INVALID`), too many assistants and agents (`PERSONA_LIMIT`), or not in this phase (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn finish_open(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<OpenRequest>,
) -> Result<StatusCode, HttpError> {
    whole(async move {
        let done = state.encryption.finish_open(caller.user_id, body.version);
        done.await?;
        state.app.texts_changed();
        Ok(())
    })
    .await
}

#[utoipa::path(
    get,
    path = "/encryption/disable",
    operation_id = "encryption_check_disable",
    tag = "encryption",
    security(("bearerAuth" = [])),
    responses(
        (status = NO_CONTENT, description = "The key can be deleted. Ask before signing its end, which cannot be taken back"),
        (status = UNPROCESSABLE_ENTITY, description = "There is no key, or records are still encrypted (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn check_disable(
    State(state): State<ServerState>,
    owner: Owner,
) -> Result<StatusCode, HttpError> {
    state.encryption.check_disable(owner.id()).await?;
    state.gate.vault.check_disable(&owner).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/encryption/disable",
    operation_id = "encryption_disable",
    tag = "encryption",
    security(("bearerAuth" = [])),
    request_body = VaultProof,
    responses(
        (status = NO_CONTENT, description = "The key is deleted, and encryption is off"),
        (status = UNPROCESSABLE_ENTITY, description = "Records are still encrypted (`ENCRYPTION_PHASE`)", body = ErrorResponse)
    )
)]
pub async fn disable(
    State(state): State<ServerState>,
    owner: Owner,
    JsonBody(proof): JsonBody<VaultProof>,
) -> Result<StatusCode, HttpError> {
    whole(async move {
        state.encryption.check_disable(owner.id()).await?;
        state.gate.vault.disable(&owner, &proof).await?;
        state.encryption.forget(owner.id()).await
    })
    .await
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Bytes;
    use axum::http::{Method, Request, StatusCode};
    use copilot_core::RecordKind;
    use copilot_database::DbPool;
    use serde_json::{Value, json};
    use uuid::Uuid;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::helpers::auth::testing::Key;
    use crate::helpers::testing::{
        TestResponse, app, app_for, live_app, model, multipart, other_user, provider, read,
        register, request, send, sign_out_during,
    };

    struct Client {
        app: Router,
        token: String,
    }

    impl Client {
        async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
            let request = request(method, &format!("/api{uri}"), Some(&self.token), body);
            send(self.app.clone(), request).await
        }

        async fn done(&self, method: Method, uri: &str, body: Option<Value>) -> Value {
            let mut response = self.call(method, uri, body).await;
            assert!(response.status.is_success(), "{uri}: {}", response.body);
            match response.body.get_mut("data") {
                Some(data) => data.take(),
                None => response.body,
            }
        }

        async fn refused(&self, method: Method, uri: &str, body: Option<Value>, code: &str) {
            let response = self.call(method.clone(), uri, body).await;
            assert_eq!(response.body["code"], code, "{method} {uri}");
        }

        async fn encrypt(&self) -> Key {
            let next = self.done(Method::GET, "/auth/vault/next", None).await;
            let key = Key::new(next["epoch"].as_i64().expect("an epoch"));
            let body = Some(key.2.clone());
            self.done(Method::POST, "/auth/vault", body).await;
            key
        }

        async fn put(&self, uri: &str, kid: Option<&str>, bytes: &'static [u8]) -> TestResponse {
            let mut request = Request::put(format!("/api{uri}"))
                .header("authorization", format!("Bearer {}", self.token));
            if let Some(kid) = kid {
                request = request.header(KEY_ID, kid);
            }
            let request = request.body(Body::from(bytes)).expect("a request");
            send(self.app.clone(), request).await
        }

        async fn get(&self, uri: &str) -> (StatusCode, HeaderMap, String) {
            let uri = format!("/api{uri}");
            let request = request(Method::GET, &uri, Some(&self.token), None);
            read(self.app.clone(), request).await
        }

        async fn plain(&self) -> Vec<Value> {
            let mut all = Vec::new();
            for kind in RecordKind::PLAIN.map(RecordKind::number) {
                let mut after = String::new();
                loop {
                    let uri = format!("/encryption/plain?kind={kind}{after}");
                    let page = self.done(Method::GET, &uri, None).await;
                    let items = page["items"].as_array().expect("items");
                    let Some(last) = items.last() else { break };
                    after = format!("&after={}", last["id"].as_str().expect("an id"));
                    all.extend(items.iter().cloned());
                }
            }
            all
        }
    }

    fn change(key: &Key, base: i64, record: &Value) -> Value {
        let id = record["id"].as_str().expect("an id");
        let kind = record["kind"].as_i64().expect("a kind");
        let text = record["rows"].to_string();
        let (kid, sealed) = key.seal(&kind.to_string(), id, &text);
        json!({ "base": base, "kind": kind, "id": id, "kid": kid, "sealed": sealed })
    }

    #[tokio::test]
    async fn an_encrypted_account_reaches_nothing_with_its_own_data() {
        let app = app().await;
        let token = register(&app, "alice").await;
        let alice = Client { app, token };
        alice.encrypt().await;
        let document = crate::helpers::testing::document().await;
        let id = Uuid::now_v7().to_string();
        let mut gated = 0;
        for (path, item) in document["paths"].as_object().expect("paths") {
            let uri = path.strip_prefix("/api").unwrap_or_default();
            let is_open = ["/auth", "/admin", "/oauth/", "/encryption"]
                .iter()
                .any(|open| uri.starts_with(open))
                || matches!(
                    uri,
                    "" | "/providers" | "/providers/{id}/access" | "/users/{id}/access"
                );
            if is_open {
                continue;
            }
            let uri = uri.split('/').map(|part| match part.strip_prefix('{') {
                Some(_) => id.as_str(),
                None => part,
            });
            let uri = uri.collect::<Vec<_>>().join("/");
            for method in item.as_object().expect("a path item").keys() {
                let method: Method = method.to_uppercase().parse().expect("a method");
                alice
                    .refused(method, &uri, None, "ENCRYPTION_REQUIRED")
                    .await;
                gated += 1;
            }
        }
        assert!(gated > 50, "{gated}");
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn server_text_is_sealed_and_rotates_with_its_account(pool: DbPool) {
        use crate::helpers::auth::testing::{ENCRYPTION_KEY, with_keys};
        use crate::helpers::testing::{config, live_app_with};

        let app = live_app(pool.clone()).await;
        let token = register(&app, "owner").await;
        let owner = Client { app, token };
        let settings = json!({"instructions": "Review my astronomy log."});
        owner
            .done(Method::PATCH, "/settings", Some(settings.clone()))
            .await;
        let input = json!({
            "name": "Planet journal", "icon": "🔭", "purpose": "Record planets",
            "instructions": "Use the local timezone."
        });
        let persona = owner
            .done(Method::POST, "/personas", Some(input.clone()))
            .await;
        let id: Uuid = persona["id"].as_str().unwrap().parse().unwrap();
        let columns = async || {
            sqlx::query_scalar::<_, Vec<Vec<u8>>>(
                "SELECT ARRAY[s.instructions, p.name, p.icon, p.purpose, p.instructions] \
                 FROM personas p JOIN user_settings s USING (user_id) WHERE p.id = $1",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        let original = columns().await;
        assert_eq!(original.len(), 5);
        for (stored, value) in original.iter().zip([
            &settings["instructions"],
            &input["name"],
            &input["icon"],
            &input["purpose"],
            &input["instructions"],
        ]) {
            let marker = value.as_str().unwrap().as_bytes();
            assert!(stored.len() > marker.len());
            assert!(!stored.windows(marker.len()).any(|part| part == marker));
        }

        let next = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
        let both = with_keys(next, Some(ENCRYPTION_KEY));
        let mut staging = pool.begin().await.unwrap();
        sqlx::query("LOCK TABLE opening_records IN ROW EXCLUSIVE MODE")
            .execute(&mut *staging)
            .await
            .unwrap();
        assert!(both.reseal(&pool).await.is_err());
        assert_eq!(columns().await, original);
        staging.rollback().await.unwrap();

        both.reseal(&pool).await.unwrap();
        let rotated = columns().await;
        assert!(original.iter().zip(&rotated).all(|(a, b)| a != b));
        both.reseal(&pool).await.unwrap();
        assert_eq!(columns().await, rotated);

        let mut config = config();
        config.identity = with_keys(next, None);
        let owner = Client {
            app: live_app_with(pool.clone(), config).await,
            token: owner.token,
        };
        let read = owner.done(Method::GET, "/settings", None).await;
        assert_eq!(read["instructions"], settings["instructions"]);
        let uri = format!("/personas/{id}");
        let read = owner.done(Method::GET, &uri, None).await;
        for key in ["name", "icon", "purpose", "instructions"] {
            assert_eq!(read[key], input[key]);
        }

        // Even swapping two fields on the same row must fail without exposing their values.
        sqlx::query("UPDATE personas SET instructions = purpose WHERE id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let failed = owner.call(Method::GET, &uri, None).await;
        assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(failed.body["code"], "INTERNAL_ERROR");
        assert!(!failed.body.to_string().contains("Record planets"));
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn an_account_is_encrypted_and_opened_again(pool: DbPool) {
        const RECORDS: &str = "/encryption/records";
        let app = live_app(pool.clone()).await;
        let token = register(&app, "alice").await;
        let bob = other_user(&app, &token, "bob").await;
        let bob = Client {
            app: app.clone(),
            token: bob,
        };
        let alice = Client { app, token };
        alice
            .done(
                Method::PATCH,
                "/settings",
                Some(json!({
                    "instructions": "Speak softly."
                })),
            )
            .await;
        let persona = json!({
            "name": "Secret plans", "icon": "🔬", "purpose": "Quiet research", "instructions": "Whisper."
        });
        let persona = alice.done(Method::POST, "/personas", Some(persona)).await;
        let files = format!("/personas/{}/files", persona["id"].as_str().unwrap());
        let uri = format!("/api{files}");
        let upload = multipart(&uri, &alice.token, &[("file", "plan.txt", b"the plan")]);
        let file = send(alice.app.clone(), upload).await.body["data"].take();
        let file = file["id"].as_str().expect("a file").to_owned();
        let server = json!({
            "name": "Tracker", "url": "https://tracker.example/mcp",
            "authMode": "headers", "headers": { "X-Key": "tracker-token" },
        });
        alice
            .done(Method::POST, "/tool-servers", Some(server))
            .await;
        let schedule = json!({
            "name": "Morning", "prompt": "News", "cron": "0 9 * * *", "timezone": "UTC",
        });
        alice.call(Method::POST, "/schedules", Some(schedule)).await;
        let lists = [
            "/personas",
            &files,
            "/tool-servers",
            "/schedules",
            "/settings",
        ];
        let everything = async || {
            let mut all = Vec::new();
            for uri in lists {
                all.push(alice.done(Method::GET, uri, None).await);
            }
            all
        };
        let before = everything().await;

        alice
            .refused(Method::POST, "/encryption/seal", None, "ENCRYPTION_OFF")
            .await;
        let off = json!({ "kid": null, "phase": null, "version": 0 });
        assert_eq!(alice.done(Method::GET, "/encryption", None).await, off);

        // Changing one's mind costs nothing.
        let key = alice.encrypt().await;
        alice.done(Method::POST, "/encryption/seal", None).await;
        let proof = Some(key.disable());
        let raw = "/auth/vault/disable";
        alice
            .refused(Method::POST, raw, proof.clone(), "ENCRYPTION_IN_USE")
            .await;
        let disable = "/encryption/disable";
        alice
            .refused(Method::POST, disable, proof.clone(), "ENCRYPTION_PHASE")
            .await;
        alice
            .refused(Method::GET, disable, None, "ENCRYPTION_PHASE")
            .await;
        alice.done(Method::DELETE, "/encryption/seal", None).await;
        alice.done(Method::GET, disable, None).await;
        alice.done(Method::POST, disable, proof).await;
        assert_eq!(alice.done(Method::GET, "/encryption", None).await, off);
        assert_eq!(everything().await, before);

        let key = alice.encrypt().await;
        let missing = "/encryption/plain?kind=6";
        alice
            .refused(Method::GET, missing, None, "ENCRYPTION_PHASE")
            .await;
        alice.done(Method::POST, "/encryption/seal", None).await;
        let plain = alice.plain().await;
        // "tracker-token" in the form in which Postgres writes bytes.
        let credential = "747261636b65722d746f6b656e";
        let text = json!(plain).to_string();
        assert!(text.contains(credential), "the credentials move too");
        let markers = [
            "Speak softly.",
            "Secret plans",
            "🔬",
            "Quiet research",
            "Whisper.",
        ];
        for marker in markers {
            assert!(text.contains(marker), "portable text was not opened");
        }
        let finish = "/encryption/seal/finish";
        alice
            .refused(Method::POST, finish, None, "RECORDS_MISSING")
            .await;
        let changes: Vec<Value> = plain.iter().map(|record| change(&key, 0, record)).collect();
        let kid = changes[0]["kid"].as_str().unwrap().to_owned();
        let written = json!({ "changes": changes });
        let written = alice.done(Method::POST, RECORDS, Some(written)).await;
        assert!(
            written["versions"]
                .as_array()
                .unwrap()
                .iter()
                .all(Value::is_i64)
        );
        let content = format!("/encryption/plain/files/{file}");
        assert_eq!(alice.get(&content).await.2, "the plan");
        let sealed = format!("/encryption/files/{file}");
        let refused = alice.put(&sealed, None, b"the plan").await;
        assert_eq!(refused.body["code"], "ENCRYPTION_REQUIRED");
        let refused = alice.put(&sealed, Some("another"), b"sealed plan").await;
        assert_eq!(refused.body["code"], "ENCRYPTION_KEY_REPLACED");
        let stored = alice.put(&sealed, Some(&kid), b"sealed plan").await;
        assert_eq!(stored.status, StatusCode::NO_CONTENT);
        alice.done(Method::POST, finish, None).await;
        alice.done(Method::POST, finish, None).await;
        let (status, headers, body) = alice.get(&sealed).await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, "sealed plan"));
        assert_eq!(headers[KEY_ID], kid);
        assert_eq!(bob.get(&sealed).await.0, StatusCode::NOT_FOUND);
        let left: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM personas) + (SELECT count(*) FROM file_contents) \
             + (SELECT count(*) FROM tool_servers)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(left, 0);

        let page = alice
            .done(Method::GET, "/encryption/records?after=0", None)
            .await;
        assert_eq!(page["total"], plain.len());
        let known = page["items"][0]["version"].as_i64().unwrap();
        let record = json!({
            "kind": page["items"][0]["kind"], "id": page["items"][0]["id"], "rows": {},
        });
        let again = Some(json!({ "changes": [change(&key, known, &record)] }));
        let first = alice.done(Method::POST, RECORDS, again.clone()).await;
        assert!(first["versions"][0].is_i64());
        let second = alice.done(Method::POST, RECORDS, again.clone()).await;
        assert_eq!(
            second["versions"],
            json!([null]),
            "another device was faster"
        );
        bob.refused(Method::POST, RECORDS, again, "ENCRYPTION_OFF")
            .await;
        let theirs = bob
            .done(Method::GET, "/encryption/records?after=0", None)
            .await;
        assert_eq!(theirs["total"], 0);

        let status = alice.done(Method::GET, "/encryption", None).await;
        assert_eq!(status["phase"], "sealed");
        let version = status["version"].as_i64().unwrap();
        let open = |version: i64| Some(json!({ "version": version }));
        let uri = "/encryption/open";
        alice
            .refused(Method::POST, uri, open(version - 1), "ENCRYPTION_PHASE")
            .await;
        alice.done(Method::POST, uri, open(version)).await;
        alice
            .refused(
                Method::POST,
                "/encryption/open/records",
                Some(json!({ "records": [{ "kind": 2, "id": file, "rows": {} }] })),
                "VALIDATION_ERROR",
            )
            .await;
        let records = Some(json!({ "records": plain }));
        alice
            .done(Method::POST, "/encryption/open/records", records)
            .await;
        let staged: Vec<(Value, i32)> =
            sqlx::query_as("SELECT rows, logical_bytes FROM opening_records WHERE kind = ANY($1)")
                .bind([RecordKind::Settings.number(), RecordKind::Persona.number()])
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(staged.len() >= 2);
        for (rows, bytes) in staged {
            assert!(bytes > 0);
            let text = rows.to_string();
            assert!(markers.iter().all(|marker| !text.contains(marker)));
        }
        let config = crate::helpers::auth::testing::config();
        let pending = config.reseal(&pool).await.unwrap_err();
        assert!(
            pending
                .to_string()
                .contains("database.reseal.restore-pending")
        );
        let finish = "/encryption/open/finish";
        alice
            .refused(Method::POST, finish, open(version), "RECORDS_INVALID")
            .await;
        let content = format!("/encryption/open/files/{file}");
        let stored = alice.put(&content, None, b"the plan").await;
        assert_eq!(stored.status, StatusCode::NO_CONTENT);
        alice.done(Method::POST, finish, open(version)).await;
        alice.done(Method::POST, finish, open(version)).await;
        config
            .reseal(&pool)
            .await
            .expect("the restore has finished");
        alice.done(Method::POST, disable, Some(key.disable())).await;
        assert_eq!(alice.done(Method::GET, "/encryption", None).await, off);
        assert_eq!(everything().await, before);
        assert_eq!(
            alice.get(&format!("/files/{file}/content")).await.2,
            "the plan"
        );
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn large_bodies_arrive_and_end_with_the_session(pool: DbPool) {
        const LARGE: usize = 3 << 20;
        let content = Bytes::from(vec![b'a'; LARGE]);
        let app = live_app(pool.clone()).await;
        let admin = register(&app, "admin").await;
        let token = other_user(&app, &admin, "alice").await;
        let mut alice = Client { app, token };
        let persona = alice.done(Method::POST, "/personas", Some(json!({ "name": "Plans" })));
        let id = persona.await["id"].as_str().expect("an id").to_owned();
        let uri = format!("/api/personas/{id}/files");
        let upload = multipart(&uri, &alice.token, &[("file", "plan.txt", &content)]);
        let file = send(alice.app.clone(), upload).await.body["data"]["id"].clone();
        let file = file.as_str().expect("a file");

        let key = alice.encrypt().await;
        alice.done(Method::POST, "/encryption/seal", None).await;
        let plain = alice.plain().await;
        let changes: Vec<Value> = plain.iter().map(|record| change(&key, 0, record)).collect();
        let kid = changes[0]["kid"].as_str().expect("a key id").to_owned();
        let spaces = " ".repeat(LARGE);
        let json = |body: Value| Bytes::from(format!("{body}{spaces}"));
        let request = |token: &str, method: Method, uri: &str, body: &Bytes| {
            Request::builder()
                .method(method)
                .uri(format!("/api{uri}"))
                .header("authorization", format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .header(KEY_ID, &kid)
                .body(Body::from(body.clone()))
                .expect("a request")
        };

        let sealed = format!("/encryption/files/{file}");
        let put = request(&alice.token, Method::PUT, &sealed, &content);
        alice.token = sign_out_during(&alice.app, "alice", put).await;
        assert_eq!(alice.get(&sealed).await.0, StatusCode::NOT_FOUND);
        let put = request(&alice.token, Method::PUT, &sealed, &content);
        let put = send(alice.app.clone(), put).await;
        assert!(put.status.is_success(), "{}", put.body);

        let records = "/encryption/records";
        let changes = json(json!({ "changes": changes }));
        let write = request(&alice.token, Method::POST, records, &changes);
        alice.token = sign_out_during(&alice.app, "alice", write).await;
        let finish = "/encryption/seal/finish";
        alice
            .refused(Method::POST, finish, None, "RECORDS_MISSING")
            .await;
        let write = request(&alice.token, Method::POST, records, &changes);
        let write = send(alice.app.clone(), write).await;
        assert!(write.status.is_success(), "{}", write.body);
        alice.done(Method::POST, finish, None).await;

        let status = alice.done(Method::GET, "/encryption", None).await;
        let version = Some(json!({ "version": status["version"] }));
        let open = "/encryption/open";
        alice.done(Method::POST, open, version.clone()).await;
        let steps = [
            (
                Method::PUT,
                format!("/encryption/open/files/{file}"),
                content,
            ),
            (
                Method::POST,
                "/encryption/open/records".to_owned(),
                json(json!({ "records": plain })),
            ),
        ];
        for (method, uri, body) in &steps {
            let sent = request(&alice.token, method.clone(), uri, body);
            alice.token = sign_out_during(&alice.app, "alice", sent).await;
        }
        let stored: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM personas) + (SELECT count(*) FROM opening_files)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stored, 0);
        for (method, uri, body) in &steps {
            let sent = request(&alice.token, method.clone(), uri, body);
            let sent = send(alice.app.clone(), sent).await;
            assert!(sent.status.is_success(), "{uri}: {}", sent.body);
        }
        let finish = "/encryption/open/finish";
        alice.done(Method::POST, finish, version).await;
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn sealing_stops_the_answers_under_way(pool: DbPool) {
        let server = provider().await;
        // A provider that takes long to answer keeps the run live.
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let app = app_for(pool.clone(), &server).await;
        let token = register(&app, "alice").await;
        let model = model(&app, &token).await;
        let alice = Client { app, token };
        let chat = json!({ "modelId": model });
        let chat = alice.done(Method::POST, "/chats", Some(chat)).await;
        let uri = format!("/api/chats/{}/messages", chat["id"].as_str().unwrap());
        let message = json!({ "text": "Hello" });
        let message = request(Method::POST, &uri, Some(&alice.token), Some(message));
        let turn = tokio::spawn(read(alice.app.clone(), message));
        let is_asked = async || {
            let requests = server.received_requests().await.unwrap_or_default();
            requests
                .iter()
                .any(|request| request.url.path() == "/v1/chat/completions")
        };
        let asked = async {
            while !is_asked().await {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), asked)
            .await
            .expect("a run");

        alice.encrypt().await;
        alice.done(Method::POST, "/encryption/seal", None).await;
        let ended = tokio::time::timeout(Duration::from_secs(5), turn);
        ended.await.expect("stopped").expect("no panic");
        let streaming: i64 =
            sqlx::query_scalar("SELECT count(*) FROM messages WHERE status = 'streaming'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(streaming, 0, "what is sealed no longer changes");
    }
}
