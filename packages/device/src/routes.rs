//! `/app`: what the window asks the app itself.

use std::sync::Arc;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{FromRequestParts, Path, State as Shared};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{HeaderValue, Request, Response, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use copilot_contracts::{
    AppEncryption, AppEncryptionState, AppStatus, BackgroundModels, BackgroundModelsResponse,
    ConnectRequest, ConnectionRequest, ConnectionResponse, DetailsResponse, ListResponse,
    NewKeyRequest, RecoveryKeyResponse, UnlockRequest,
};
use copilot_core::DomainError;
use copilot_middleware::JsonBody;
use copilot_routes::routes::path::Id;
use rsauth::vault::{OsRandom, RecoveryKey};
use url::Url;
use uuid::Uuid;

use crate::State;
use crate::connections::Definition;
use crate::error::DeviceError;
use crate::profile::Profile;

/// Answered here when the server cannot be reached.
const PERSON: &str = "/api/auth/me";
/// More than an account's name and roles take.
const PERSON_MAX: usize = 1024 * 1024;
/// Signing out also deletes what the device has of the account.
const LOGOUT: &str = "/api/auth/logout";

pub fn router() -> Router<Arc<State>> {
    Router::new()
        .route("/", get(status).put(connect))
        .route(
            "/encryption",
            get(encryption).post(turn_on).delete(turn_off),
        )
        .route("/encryption/recovery-key", post(recovery_key))
        .route("/encryption/key", put(replace_key))
        .route("/encryption/unlock", post(unlock))
        .route("/encryption/take-over", post(take_over))
        .route("/encryption/stay-on", post(stay_on))
        .route("/encryption/believe-off", post(believe_off))
        .route("/encryption/ways", put(add_way))
        .route("/encryption/ways/{id}", delete(remove_way))
        .route(
            "/background-models",
            get(background_models).put(save_background_models),
        )
        .route("/connections", get(connections).post(add_connection))
        .route(
            "/connections/{key}",
            put(save_connection).delete(delete_connection),
        )
}

async fn status(Shared(state): Shared<Arc<State>>) -> Json<DetailsResponse<AppStatus>> {
    let profile = state.profile.read().await;
    Json(DetailsResponse {
        data: AppStatus {
            server: profile.server.as_ref().map(address),
        },
    })
}

/// Remembers the server, once it answers as one. Another server ends what the device has of the
/// account.
async fn connect(
    Shared(state): Shared<Arc<State>>,
    JsonBody(body): JsonBody<ConnectRequest>,
) -> Result<StatusCode, DeviceError> {
    let server = parse_address(&body.server)?;
    let request = Request::get("/health").body(Bytes::new());
    let request = request.map_err(|error| DomainError::internal("device.connect.failed", error))?;
    let health = state.remote.send(&server, request).await?;
    if !health.status().is_success() {
        return Err(DomainError::validation("No Copilot server answers there.")
            .with_field("server")
            .into());
    }
    let server = Some(server);
    if state.profile.read().await.server != server {
        state.encryption.sign_out(None).await;
        state.remember(Profile { server }).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The server and the session of a request of the window.
struct Session {
    server: Url,
    token: HeaderValue,
}

impl FromRequestParts<Arc<State>> for Session {
    type Rejection = DeviceError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<State>,
    ) -> Result<Self, DeviceError> {
        let server = state.profile.read().await.server.clone();
        let token = parts.headers.get(AUTHORIZATION).cloned();
        Ok(Self {
            server: server.ok_or(DeviceError::NoServer)?,
            token: token.ok_or(DeviceError::SignedOut)?,
        })
    }
}

type Done = Result<StatusCode, DeviceError>;

async fn encryption(
    Shared(state): Shared<Arc<State>>,
    session: Session,
) -> Result<Json<DetailsResponse<AppEncryption>>, DeviceError> {
    let encryption = &state.encryption;
    let mut data = encryption.status(&session.server, &session.token).await?;
    let has_key = !matches!(data.state, AppEncryptionState::Off);
    if has_key {
        // Without the server the account still opens.
        let ways = encryption.ways(&session.server, &session.token).await;
        data.ways = ways.unwrap_or_default();
    }
    Ok(Json(DetailsResponse { data }))
}

async fn recovery_key() -> Json<DetailsResponse<RecoveryKeyResponse>> {
    let recovery_key = RecoveryKey::generate(&mut OsRandom).format();
    Json(DetailsResponse {
        data: RecoveryKeyResponse { recovery_key },
    })
}

async fn turn_on(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    JsonBody(body): JsonBody<NewKeyRequest>,
) -> Done {
    let encryption = &state.encryption;
    encryption
        .turn_on(&session.server, &session.token, body)
        .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn turn_off(Shared(state): Shared<Arc<State>>, session: Session) -> Done {
    let encryption = &state.encryption;
    encryption.turn_off(&session.server, &session.token).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn replace_key(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    JsonBody(body): JsonBody<NewKeyRequest>,
) -> Done {
    let encryption = &state.encryption;
    encryption
        .replace_key(&session.server, &session.token, body)
        .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn unlock(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    JsonBody(body): JsonBody<UnlockRequest>,
) -> Done {
    let encryption = &state.encryption;
    encryption
        .unlock(&session.server, &session.token, body)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn take_over(Shared(state): Shared<Arc<State>>, session: Session) -> Done {
    let encryption = &state.encryption;
    encryption
        .take_over(&session.server, &session.token)
        .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn stay_on(Shared(state): Shared<Arc<State>>, session: Session) -> Done {
    let encryption = &state.encryption;
    encryption.stay_on(&session.server, &session.token).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn believe_off(Shared(state): Shared<Arc<State>>, session: Session) -> Done {
    let encryption = &state.encryption;
    encryption
        .believe_off(&session.server, &session.token)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn connections(
    Shared(state): Shared<Arc<State>>,
    session: Session,
) -> Result<Json<ListResponse<ConnectionResponse>>, DeviceError> {
    let local = state.encryption.local(&session.server, &session.token);
    let items = local.await?.connections().await?;
    let total = items.len() as u64;
    Ok(Json(ListResponse { items, total }))
}

async fn add_connection(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    JsonBody(body): JsonBody<ConnectionRequest>,
) -> Done {
    let local = state.encryption.local(&session.server, &session.token);
    let definition = Definition::new(body, None)?;
    local
        .await?
        .save_connection(Uuid::new_v4(), definition)
        .await?;
    Ok(StatusCode::CREATED)
}

async fn save_connection(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    Id(id): Id,
    JsonBody(body): JsonBody<ConnectionRequest>,
) -> Done {
    let local = state.encryption.local(&session.server, &session.token);
    let local = local.await?;
    let before = local.connection(id).await?;
    local
        .save_connection(id, Definition::new(body, Some(&before))?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_connection(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    Id(id): Id,
) -> Done {
    let local = state.encryption.local(&session.server, &session.token);
    local.await?.delete_connection(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn background_models(
    Shared(state): Shared<Arc<State>>,
    session: Session,
) -> Result<Json<DetailsResponse<BackgroundModelsResponse>>, DeviceError> {
    let local = state.encryption.local(&session.server, &session.token);
    let data = local.await?.background_models().await?;
    Ok(Json(DetailsResponse { data }))
}

async fn save_background_models(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    JsonBody(body): JsonBody<BackgroundModels>,
) -> Done {
    let local = state.encryption.local(&session.server, &session.token);
    local.await?.save_background_models(body).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_way(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    JsonBody(body): JsonBody<UnlockRequest>,
) -> Done {
    let encryption = &state.encryption;
    encryption
        .add_way(&session.server, &session.token, body)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_way(
    Shared(state): Shared<Arc<State>>,
    session: Session,
    Path(id): Path<String>,
) -> Done {
    let encryption = &state.encryption;
    encryption
        .remove_way(&session.server, &session.token, &id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

impl State {
    /// Answers a request that is not for the app itself.
    pub async fn answer(&self, request: Request<Bytes>) -> Response<Body> {
        let answer = self.try_answer(request).await;
        answer.unwrap_or_else(IntoResponse::into_response)
    }

    async fn try_answer(&self, request: Request<Bytes>) -> Result<Response<Body>, DeviceError> {
        let server = self.profile.read().await.server.clone();
        let server = server.ok_or(DeviceError::NoServer)?;
        let path = request.uri().path().to_owned();
        let request = if is_own_data(&path) {
            match self.encryption.handle(&server, request).await? {
                Ok(response) => return Ok(response),
                Err(request) => request,
            }
        } else {
            request
        };
        let token = request.headers().get(AUTHORIZATION).cloned();
        let response = self.remote.send(&server, request).await;
        match (path.as_str(), response, token) {
            (LOGOUT, response, Some(token)) => {
                self.encryption.sign_out(Some((&server, &token))).await;
                response
            }
            (PERSON, Ok(response), Some(token)) if response.status().is_success() => {
                let (parts, body) = response.into_parts();
                let body = to_bytes(body, PERSON_MAX).await;
                let body = body.map_err(|error| DeviceError::Unreachable(error.to_string()))?;
                self.encryption.keep_person(&server, &token, &body).await;
                Ok(Response::from_parts(parts, body.into()))
            }
            (PERSON, Err(error @ DeviceError::Unreachable(_)), Some(token)) => {
                let person = self.encryption.person(&server, &token).await.ok_or(error)?;
                Ok(Json(person).into_response())
            }
            (_, response, _) => response,
        }
    }

    async fn remember(&self, profile: Profile) -> Result<(), DeviceError> {
        let mut current = self.profile.write().await;
        self.file
            .write(&profile)
            .map_err(|error| DomainError::internal("device.profile.write.failed", error))?;
        *current = profile;
        Ok(())
    }
}

/// What an encrypted account has only on its devices. rsauth's routes and those for what an
/// administrator decides about the server stay there.
fn is_own_data(path: &str) -> bool {
    const SERVER: [&str; 6] = [
        "/api/auth",
        "/api/admin",
        "/api/encryption",
        "/api/oauth",
        "/api/providers",
        "/api/users",
    ];
    let is_below = |start: &&str| {
        path.strip_prefix(*start)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    path.starts_with("/api/") && !SERVER.iter().any(is_below)
}

fn address(server: &Url) -> String {
    server.as_str().trim_end_matches('/').to_owned()
}

fn parse_address(text: &str) -> Result<Url, DomainError> {
    let refused = || {
        DomainError::validation(
            "Enter the full address of your server, such as https://example.com.",
        )
        .with_field("server")
    };
    let url = Url::parse(text.trim()).map_err(|_| refused())?;
    let is_plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !matches!(url.scheme(), "http" | "https") || !is_plain {
        return Err(refused());
    }
    Ok(url)
}
