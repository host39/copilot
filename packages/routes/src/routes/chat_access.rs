//! `/api/chats/{id}/access` and `/api/personas/{id}/access`: which other chats a chat, or every
//! chat of a persona, may read (`RetrievalService`).

use axum::extract::State;
use copilot_contracts::{ChatAccess, DetailsResponse, ErrorResponse};
use copilot_core::{ChatAccess as CoreAccess, ChatId, PersonaId, Reader, RetrievalService};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::feature_off;
use crate::routes::path::Id;
use crate::wire::convert::{ToCore, ToDto};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get, set, reset))
        .routes(routes!(persona_get, persona_set, persona_reset))
}

fn service(state: &AppState) -> Result<&RetrievalService, HttpError> {
    state
        .retrieval
        .as_deref()
        .ok_or_else(|| feature_off("Search over files and chats"))
}

fn chosen(body: ChatAccess) -> CoreAccess {
    CoreAccess {
        mode: body.mode.to_core(),
        chats: body.chat_ids.into_iter().map(ChatId::new).collect(),
    }
}

fn response(access: &CoreAccess) -> axum::Json<DetailsResponse<ChatAccess>> {
    axum::Json(DetailsResponse {
        data: ChatAccess {
            mode: access.mode.to_dto(),
            chat_ids: access.chats.iter().map(|id| id.uuid()).collect(),
        },
    })
}

#[utoipa::path(
    get,
    path = "/chats/{id}/access",
    operation_id = "chats_access",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "Which other chats a model may read from this chat", body = DetailsResponse<ChatAccess>),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ChatAccess>>, HttpError> {
    let access = service(&state)?
        .access(&caller, Reader::Chat(ChatId::new(id)))
        .await?;
    Ok(response(&access))
}

#[utoipa::path(
    put,
    path = "/chats/{id}/access",
    operation_id = "chats_set_access",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    request_body = ChatAccess,
    responses(
        (status = OK, description = "The saved choice", body = DetailsResponse<ChatAccess>),
        (status = BAD_REQUEST, description = "Too many chats are picked", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat, or not every picked one", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn set(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<ChatAccess>,
) -> Result<axum::Json<DetailsResponse<ChatAccess>>, HttpError> {
    let access = chosen(body);
    let access = service(&state)?
        .set_access(&caller, Reader::Chat(ChatId::new(id)), Some(access))
        .await?;
    Ok(response(&access))
}

#[utoipa::path(
    delete,
    path = "/chats/{id}/access",
    operation_id = "chats_reset_access",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The persona's choice, or the default", body = DetailsResponse<ChatAccess>),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn reset(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ChatAccess>>, HttpError> {
    let access = service(&state)?
        .set_access(&caller, Reader::Chat(ChatId::new(id)), None)
        .await?;
    Ok(response(&access))
}

#[utoipa::path(
    get,
    path = "/personas/{id}/access",
    operation_id = "personas_access",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The persona's id")),
    responses(
        (status = OK, description = "Which other chats a model may read from the persona's chats", body = DetailsResponse<ChatAccess>),
        (status = NOT_FOUND, description = "The caller has no such persona", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn persona_get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ChatAccess>>, HttpError> {
    let access = service(&state)?
        .access(&caller, Reader::Persona(PersonaId::new(id)))
        .await?;
    Ok(response(&access))
}

#[utoipa::path(
    put,
    path = "/personas/{id}/access",
    operation_id = "personas_set_access",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The persona's id")),
    request_body = ChatAccess,
    responses(
        (status = OK, description = "The saved choice", body = DetailsResponse<ChatAccess>),
        (status = BAD_REQUEST, description = "Too many chats are picked", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such persona, or not every picked one", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn persona_set(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<ChatAccess>,
) -> Result<axum::Json<DetailsResponse<ChatAccess>>, HttpError> {
    let access = chosen(body);
    let access = service(&state)?
        .set_access(&caller, Reader::Persona(PersonaId::new(id)), Some(access))
        .await?;
    Ok(response(&access))
}

#[utoipa::path(
    delete,
    path = "/personas/{id}/access",
    operation_id = "personas_reset_access",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The persona's id")),
    responses(
        (status = OK, description = "The default, the persona's own chats", body = DetailsResponse<ChatAccess>),
        (status = NOT_FOUND, description = "The caller has no such persona", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn persona_reset(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ChatAccess>>, HttpError> {
    let access = service(&state)?
        .set_access(&caller, Reader::Persona(PersonaId::new(id)), None)
        .await?;
    Ok(response(&access))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::json;

    use crate::helpers::testing::{live_app, other_user, register, request, send};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_chat_reads_what_its_user_picks(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let mut chats = Vec::new();
        for token in [&alice, &alice, &bob] {
            let created = send(
                app.clone(),
                request(Method::POST, "/api/chats", Some(token), Some(json!({}))),
            )
            .await;
            chats.push(created.body["data"]["id"].as_str().unwrap().to_owned());
        }
        let path = format!("/api/chats/{}/access", chats[0]);
        let call = async |method: Method, token: &str, body| {
            send(app.clone(), request(method, &path, Some(token), body)).await
        };
        let default = json!({ "mode": "persona", "chatIds": [] });
        assert_eq!(call(Method::GET, &alice, None).await.body["data"], default);
        let picked = json!({ "mode": "selected", "chatIds": [chats[1]] });
        let saved = call(Method::PUT, &alice, Some(picked.clone())).await;
        assert_eq!(saved.status, StatusCode::OK);
        assert_eq!(saved.body["data"], picked);

        let foreign = json!({ "mode": "selected", "chatIds": [chats[2]] });
        let refused = call(Method::PUT, &alice, Some(foreign)).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND);
        assert_eq!(call(Method::GET, &alice, None).await.body["data"], picked);
        for (method, body) in [
            (Method::GET, None),
            (Method::PUT, Some(default.clone())),
            (Method::DELETE, None),
        ] {
            let response = call(method, &bob, body).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND);
        }
        assert_eq!(
            call(Method::DELETE, &alice, None).await.body["data"],
            default
        );
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_persona_decides_for_its_chats(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let call = async |method: Method, path: &str, token: &str, body| {
            send(app.clone(), request(method, path, Some(token), body)).await
        };
        let persona = json!({ "name": "Coordinator" });
        let persona = call(Method::POST, "/api/personas", &alice, Some(persona)).await;
        let persona = persona.body["data"]["id"].clone();
        let chat = json!({ "personaId": persona });
        let chat = call(Method::POST, "/api/chats", &alice, Some(chat)).await;
        let chat = format!(
            "/api/chats/{}/access",
            chat.body["data"]["id"].as_str().unwrap()
        );
        let persona = format!("/api/personas/{}/access", persona.as_str().unwrap());
        let inside = json!({ "mode": "persona", "chatIds": [] });
        let all = json!({ "mode": "account", "chatIds": [] });

        let read =
            async |path: &str| call(Method::GET, path, &alice, None).await.body["data"].clone();
        assert_eq!(read(&persona).await, inside);
        let saved = call(Method::PUT, &persona, &alice, Some(all.clone())).await;
        assert_eq!(saved.status, StatusCode::OK);
        assert_eq!(
            (read(&persona).await, read(&chat).await),
            (all.clone(), all.clone())
        );
        for (method, body) in [
            (Method::GET, None),
            (Method::PUT, Some(inside.clone())),
            (Method::DELETE, None),
        ] {
            let response = call(method, &persona, &bob, body).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND);
        }
        call(Method::DELETE, &persona, &alice, None).await;
        assert_eq!(read(&chat).await, inside);
    }
}
