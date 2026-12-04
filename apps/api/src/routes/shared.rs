//! `/api/shared`: the connections and tool servers other users shared with the caller, as the
//! caller sees them (names, types, granted models, tools with their modes, and the caller's own
//! credentials and sign-in), never their addresses, programs, keys, headers, or tags. The caller
//! enters their own bearer token and headers here, and signs in to a shared OAuth server with
//! their own account (each user's sign-in is theirs alone; the callback is the same public
//! `/api/oauth/callback`).

use axum::extract::State;
use axum::http::StatusCode;
use copilot_contracts::{
    Credentials, DetailsResponse, ErrorResponse, ListResponse, OAuthConfirmRequest,
    OAuthStartRequest, OAuthStartResponse, SharedModel, SharedProviderResponse, SharedTool,
    SharedToolServerResponse,
};
use copilot_core::{CredentialChange, LinkState, ToolServer, ToolServerId};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::auth::Caller;
use crate::routes::path::Id;
use crate::wire::convert::ToDto;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(providers))
        .routes(routes!(servers))
        .routes(routes!(server))
        .routes(routes!(set_credentials, clear_credentials))
        .routes(routes!(sign_in))
        .routes(routes!(confirm))
        .routes(routes!(sign_out))
}

/// A shared server as one of its users sees it.
fn shown(state: &AppState, server: &ToolServer) -> Result<SharedToolServerResponse, HttpError> {
    let tools = server
        .cache()
        .map(|cache| {
            cache
                .tools
                .iter()
                .map(|tool| SharedTool {
                    name: tool.name.clone(),
                    title: tool.title.clone(),
                    description: tool.description.clone(),
                    mode: server.mode(&tool.name).to_dto(),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(SharedToolServerResponse {
        id: server.id().uuid(),
        name: server.name().to_owned(),
        slug: server.slug().as_str().to_owned(),
        transport: server.transport().to_dto(),
        auth_mode: server.auth().to_dto(),
        credentials: server.credentials().to_dto(),
        enabled: server.enabled(),
        tools,
        own_credentials: state.tools.own_credentials(server)?.map(ToDto::to_dto),
        sign_in: state.tools.sign_in_state(server).map(ToDto::to_dto),
        sign_in_expires_at: server.sign_in().and_then(|sign_in| sign_in.expires_at),
    })
}

#[utoipa::path(
    get,
    path = "/shared/providers",
    operation_id = "shared_providers",
    tag = "shared",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "Connections other users shared with the caller, oldest first, with the enabled models granted to the caller", body = ListResponse<SharedProviderResponse>)
    )
)]
pub async fn providers(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<SharedProviderResponse>>, HttpError> {
    let shared = state.providers.shared_with(&caller).await?;
    let items: Vec<SharedProviderResponse> = shared
        .iter()
        .map(|(provider, models)| SharedProviderResponse {
            id: provider.id().uuid(),
            name: provider.name().to_owned(),
            kind: provider.kind().to_dto(),
            preset: provider.preset().to_dto(),
            models: models
                .iter()
                .map(|model| SharedModel {
                    id: model.id().uuid(),
                    display_name: model.display_name().to_owned(),
                })
                .collect(),
        })
        .collect();
    Ok(axum::Json(ListResponse {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    get,
    path = "/shared/tool-servers",
    operation_id = "shared_tool_servers",
    tag = "shared",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "Tool servers other users shared with the caller, oldest first, with the caller's own credentials and sign-in", body = ListResponse<SharedToolServerResponse>)
    )
)]
pub async fn servers(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<SharedToolServerResponse>>, HttpError> {
    let servers = state.tools.shared_with(&caller).await?;
    let items = servers
        .iter()
        .map(|server| shown(&state, server))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(axum::Json(ListResponse {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    get,
    path = "/shared/tool-servers/{id}",
    operation_id = "shared_tool_server",
    tag = "shared",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    responses(
        (status = OK, description = "The server as the caller uses it", body = DetailsResponse<SharedToolServerResponse>),
        (status = NOT_FOUND, description = "No such server the caller may use", body = ErrorResponse)
    )
)]
pub async fn server(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<SharedToolServerResponse>>, HttpError> {
    let server = state
        .tools
        .shared_one(&caller, ToolServerId::new(id))
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: shown(&state, &server)?,
    }))
}

#[utoipa::path(
    put,
    path = "/shared/tool-servers/{id}/credentials",
    operation_id = "shared_set_credentials",
    tag = "shared",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    request_body = Credentials,
    responses(
        (status = OK, description = "The caller's own bearer token and headers are stored, sealed for them alone; nobody else, administrators included, can read them", body = DetailsResponse<SharedToolServerResponse>),
        (status = BAD_REQUEST, description = "A header is not valid, or the server takes no bearer token or headers of the caller's own (`field` `credentials`)", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such server the caller may use", body = ErrorResponse)
    )
)]
pub async fn set_credentials(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<Credentials>,
) -> Result<axum::Json<DetailsResponse<SharedToolServerResponse>>, HttpError> {
    let server = state
        .tools
        .set_own_credentials(
            &caller,
            ToolServerId::new(id),
            CredentialChange::Set {
                bearer: body.bearer,
                headers: body.headers,
            },
        )
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: shown(&state, &server)?,
    }))
}

#[utoipa::path(
    delete,
    path = "/shared/tool-servers/{id}/credentials",
    operation_id = "shared_clear_credentials",
    tag = "shared",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    responses(
        (status = NO_CONTENT, description = "The caller's own bearer token and headers are gone"),
        (status = BAD_REQUEST, description = "The server takes no bearer token or headers of the caller's own (`field` `credentials`)", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such server the caller may use", body = ErrorResponse)
    )
)]
pub async fn clear_credentials(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    state
        .tools
        .set_own_credentials(&caller, ToolServerId::new(id), CredentialChange::Clear)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/shared/tool-servers/{id}/oauth/start",
    operation_id = "shared_sign_in",
    tag = "shared",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    request_body(content = Option<OAuthStartRequest>, description = "Optional: the Linux and Android apps send `linkState`"),
    responses(
        (status = OK, description = "The authorization URL to open: the caller signs in with their own account", body = DetailsResponse<OAuthStartResponse>),
        (status = BAD_REQUEST, description = "The server's authentication is not OAuth sign-in, or `linkState` is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such server the caller may use", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Sign-in is off on this server (`SIGN_IN_UNAVAILABLE`), the server is unavailable until an administrator saves it again (`SHARED_UNAVAILABLE`), or the client rules of `POST /tool-servers/{id}/oauth/start` refuse it", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Discovery or registration failed", body = ErrorResponse)
    )
)]
pub async fn sign_in(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    body: Option<JsonBody<OAuthStartRequest>>,
) -> Result<axum::Json<DetailsResponse<OAuthStartResponse>>, HttpError> {
    let link = body
        .and_then(|JsonBody(body)| body.link_state)
        .map(|value| LinkState::parse(&value))
        .transpose()?;
    let started = state
        .tools
        .sign_in(&caller, ToolServerId::new(id), link)
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: OAuthStartResponse {
            authorization_url: started.url.to_string(),
            expires_at: started.expires_at,
        },
    }))
}

#[utoipa::path(
    post,
    path = "/shared/tool-servers/{id}/oauth/confirm",
    operation_id = "shared_confirm_sign_in",
    tag = "shared",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    request_body = OAuthConfirmRequest,
    responses(
        (status = OK, description = "The server, signed in with the caller's own tokens", body = DetailsResponse<SharedToolServerResponse>),
        (status = BAD_REQUEST, description = "No sign-in of the caller is waiting for a code, or the code does not match (`field` `code`)", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such server the caller may use", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Sign-in is off on this server (`SIGN_IN_UNAVAILABLE`)", body = ErrorResponse)
    )
)]
pub async fn confirm(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<OAuthConfirmRequest>,
) -> Result<axum::Json<DetailsResponse<SharedToolServerResponse>>, HttpError> {
    let server = state
        .tools
        .confirm(&caller, ToolServerId::new(id), &body.code)
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: shown(&state, &server)?,
    }))
}

#[utoipa::path(
    delete,
    path = "/shared/tool-servers/{id}/oauth",
    operation_id = "shared_sign_out",
    tag = "shared",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    responses(
        (status = OK, description = "The server without the caller's own sign-in", body = DetailsResponse<SharedToolServerResponse>),
        (status = NOT_FOUND, description = "No such server the caller may use", body = ErrorResponse)
    )
)]
pub async fn sign_out(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<SharedToolServerResponse>>, HttpError> {
    let server = state.tools.sign_out(&caller, ToolServerId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: shown(&state, &server)?,
    }))
}
