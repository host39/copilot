//! `/api/memories` and `/api/chats/{id}/memories` (`MemoryService`), the caller's only.

use axum::extract::State;
use axum::http::StatusCode;
use copilot_contracts::{
    ChatMemoryRequest, ChatMemoryResponse, CreateMemoryRequest, DetailsResponse, ErrorResponse,
    ListResponse, MemoryLevel, MemoryListQuery, MemoryResponse, UpdateMemoryRequest,
};
use copilot_core::{
    ChatId, ChatMemory, Memory, MemoryId, MemoryQuery, MemoryService, MemoryUpdate, NewMemory,
    PersonaId,
};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::feature_off;
use crate::routes::path::{Id, MemoryIds, Params};
use crate::wire::convert::ToDto;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(update, delete))
        .routes(routes!(of_chat))
        .routes(routes!(set_for_chat))
}

fn service(state: &AppState) -> Result<&MemoryService, HttpError> {
    state
        .memories
        .as_deref()
        .ok_or_else(|| feature_off("Memory"))
}

fn response(memory: &Memory) -> MemoryResponse {
    let parts = memory.parts();
    MemoryResponse {
        id: parts.id.uuid(),
        persona_id: parts.persona_id.map(|id| id.uuid()),
        chat_id: parts.chat_id.map(|id| id.uuid()),
        content: parts.content.clone(),
        source: parts.source.to_dto(),
        accepted: parts.accepted,
        enabled: parts.enabled,
        created_at: parts.created_at,
        updated_at: parts.updated_at,
    }
}

fn chat_response(memories: &[ChatMemory]) -> ListResponse<ChatMemoryResponse> {
    ListResponse {
        total: memories.len() as u64,
        items: memories
            .iter()
            .map(|entry| ChatMemoryResponse {
                memory: response(&entry.memory),
                enabled: entry.enabled,
            })
            .collect(),
    }
}

#[utoipa::path(
    get,
    path = "/memories",
    operation_id = "memories_list",
    tag = "memories",
    security(("bearerAuth" = [])),
    params(MemoryListQuery),
    responses(
        (status = OK, description = "The caller's memories and the proposals that wait for them, newest first", body = ListResponse<MemoryResponse>),
        (status = BAD_REQUEST, description = "A query parameter is not valid", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Params(query): Params<MemoryListQuery>,
) -> Result<axum::Json<ListResponse<MemoryResponse>>, HttpError> {
    let query = MemoryQuery {
        persona: match (query.persona_id, query.level) {
            (Some(id), _) => Some(Some(PersonaId::new(id))),
            (None, Some(MemoryLevel::User)) => Some(None),
            (None, None) => None,
        },
        accepted: query.accepted,
        text: query.q,
    };
    let memories = service(&state)?.list(&caller, &query).await?;
    Ok(axum::Json(ListResponse {
        total: memories.len() as u64,
        items: memories.iter().map(response).collect(),
    }))
}

#[utoipa::path(
    post,
    path = "/memories",
    operation_id = "memories_create",
    tag = "memories",
    security(("bearerAuth" = [])),
    request_body = CreateMemoryRequest,
    responses(
        (status = CREATED, description = "The new memory, used from the next message on", body = DetailsResponse<MemoryResponse>),
        (status = BAD_REQUEST, description = "The text is empty or longer than 500 characters", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such persona", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The user, or the persona, has 50 memories (`MEMORY_LIMIT`), or the server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<CreateMemoryRequest>,
) -> Result<(StatusCode, axum::Json<DetailsResponse<MemoryResponse>>), HttpError> {
    let input = NewMemory {
        content: body.content,
        persona_id: body.persona_id.map(PersonaId::new),
    };
    let memory = service(&state)?.create(&caller, input).await?;
    let data = response(&memory);
    Ok((StatusCode::CREATED, axum::Json(DetailsResponse { data })))
}

#[utoipa::path(
    patch,
    path = "/memories/{id}",
    operation_id = "memories_update",
    tag = "memories",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The memory's id")),
    request_body = UpdateMemoryRequest,
    responses(
        (status = OK, description = "The changed memory", body = DetailsResponse<MemoryResponse>),
        (status = BAD_REQUEST, description = "The text is empty or longer than 500 characters", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such memory", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "Accepting a proposal while there are 50 memories (`MEMORY_LIMIT`), or the server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdateMemoryRequest>,
) -> Result<axum::Json<DetailsResponse<MemoryResponse>>, HttpError> {
    let changes = MemoryUpdate {
        content: body.content,
        enabled: body.enabled,
        accept: body.accept.unwrap_or_default(),
    };
    let memory = service(&state)?
        .update(&caller, MemoryId::new(id), changes)
        .await?;
    let data = response(&memory);
    Ok(axum::Json(DetailsResponse { data }))
}

#[utoipa::path(
    delete,
    path = "/memories/{id}",
    operation_id = "memories_delete",
    tag = "memories",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The memory's id")),
    responses(
        (status = NO_CONTENT, description = "The memory is deleted, or the proposal refused"),
        (status = NOT_FOUND, description = "The caller has no such memory", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    service(&state)?.delete(&caller, MemoryId::new(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/chats/{id}/memories",
    operation_id = "chats_memories",
    tag = "memories",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The memories that apply to the chat, with the ones turned off for it, oldest first", body = ListResponse<ChatMemoryResponse>),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn of_chat(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<ListResponse<ChatMemoryResponse>>, HttpError> {
    let memories = service(&state)?.of_chat(&caller, ChatId::new(id)).await?;
    Ok(axum::Json(chat_response(&memories)))
}

#[utoipa::path(
    put,
    path = "/chats/{id}/memories/{memoryId}",
    operation_id = "chats_set_memory",
    tag = "memories",
    security(("bearerAuth" = [])),
    params(
        ("id" = Uuid, Path, description = "The chat's id"),
        ("memoryId" = Uuid, Path, description = "The id of a memory that applies to the chat")
    ),
    request_body = ChatMemoryRequest,
    responses(
        (status = OK, description = "The memories that apply to the chat; the change counts from its next message on", body = ListResponse<ChatMemoryResponse>),
        (status = NOT_FOUND, description = "The caller has no such chat, or the memory does not apply to it", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn set_for_chat(
    State(state): State<AppState>,
    Caller(caller): Caller,
    MemoryIds { chat, memory }: MemoryIds,
    JsonBody(body): JsonBody<ChatMemoryRequest>,
) -> Result<axum::Json<ListResponse<ChatMemoryResponse>>, HttpError> {
    let memories = service(&state)?
        .set_for_chat(
            &caller,
            ChatId::new(chat),
            MemoryId::new(memory),
            body.enabled,
        )
        .await?;
    Ok(axum::Json(chat_response(&memories)))
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::{Value, json};

    use crate::config::Features;
    use crate::helpers::testing::{
        TestResponse, app_with, config, live_app, other_user, register, request, send,
    };

    async fn call(
        app: &Router,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> TestResponse {
        send(app.clone(), request(method, path, Some(token), body)).await
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn memories_are_written_changed_and_turned_off_per_chat(pool: DbPool) {
        let app = live_app(pool.clone()).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let created = call(
            &app,
            Method::POST,
            "/api/memories",
            &alice,
            Some(json!({ "content": " Vegetarian.\n" })),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED);
        let memory = &created.body["data"];
        assert_eq!(memory["content"], "Vegetarian.");
        let stored: Vec<u8> = sqlx::query_scalar("SELECT content FROM memories WHERE id = $1")
            .bind(
                memory["id"]
                    .as_str()
                    .unwrap()
                    .parse::<uuid::Uuid>()
                    .unwrap(),
            )
            .fetch_one(&pool)
            .await
            .unwrap();
        let marker = b"Vegetarian.";
        assert!(stored.len() > marker.len());
        assert!(!stored.windows(marker.len()).any(|part| part == marker));
        assert_eq!(memory["source"], "user");
        assert_eq!(memory["accepted"], true);
        let path = format!("/api/memories/{}", memory["id"].as_str().unwrap());

        let empty = json!({ "content": " " });
        let refused = call(&app, Method::POST, "/api/memories", &alice, Some(empty)).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        assert_eq!(refused.body["field"], "content");

        for (query, total) in [
            ("", 1),
            ("?level=user&q=VEGE&accepted=true", 1),
            ("?accepted=false", 0),
            ("?personaId=0196f6a4-7c1e-7d2a-9b3c-4d5e6f708192", 0),
        ] {
            let uri = format!("/api/memories{query}");
            let listed = call(&app, Method::GET, &uri, &alice, None).await;
            assert_eq!(listed.body["total"], total, "{query}");
        }

        let chat = call(&app, Method::POST, "/api/chats", &alice, Some(json!({}))).await;
        let memories = format!(
            "/api/chats/{}/memories",
            chat.body["data"]["id"].as_str().unwrap()
        );
        let off = call(
            &app,
            Method::PUT,
            &format!("{memories}/{}", memory["id"].as_str().unwrap()),
            &alice,
            Some(json!({ "enabled": false })),
        )
        .await;
        assert_eq!(off.status, StatusCode::OK);
        let applied = call(&app, Method::GET, &memories, &alice, None).await;
        assert_eq!(applied.body, off.body);
        assert_eq!(applied.body["items"][0]["enabled"], false);
        assert_eq!(applied.body["items"][0]["memory"]["enabled"], true);

        let foreign = call(&app, Method::GET, "/api/memories", &bob, None).await;
        assert_eq!(foreign.body["total"], 0);
        for (method, path, body) in [
            (Method::PATCH, &path, Some(json!({ "enabled": false }))),
            (Method::DELETE, &path, None),
            (Method::GET, &memories, None),
        ] {
            let response = call(&app, method, path, &bob, body).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{path}");
        }

        let changes = json!({ "content": "Vegan.", "enabled": false });
        let changed = call(&app, Method::PATCH, &path, &alice, Some(changes)).await;
        assert_eq!(changed.body["data"]["content"], "Vegan.");
        let applied = call(&app, Method::GET, &memories, &alice, None).await;
        assert_eq!(applied.body["total"], 0, "off everywhere");
        let deleted = call(&app, Method::DELETE, &path, &alice, None).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        let again = call(&app, Method::DELETE, &path, &alice, None).await;
        assert_eq!(again.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_server_with_the_feature_off_says_so() {
        let mut config = config();
        config.features = Features {
            memory: false,
            retrieval: false,
            rag: false,
            specialists: false,
            plugins: false,
        };
        let db = copilot_database::create_pool(&config.db);
        let app = app_with(config, db).await;
        let alice = register(&app, "alice").await;
        let capabilities = call(&app, Method::GET, "/api/capabilities", &alice, None).await;
        assert_eq!(
            capabilities.body["data"]["features"],
            json!({
                "memory": false,
                "retrieval": false,
                "rag": false,
                "specialists": false,
                "plugins": false
            })
        );
        let list = call(&app, Method::GET, "/api/memories", &alice, None).await;
        assert_eq!(list.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(list.body["code"], "FEATURE_OFF");
    }
}
