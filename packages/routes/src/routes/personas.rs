//! `/api/personas`: assistants and agents (`PersonaService`). Their files are in `routes::files`. Deleting a
//! persona stops the live runs of its chats first, so no run writes into a chat that the delete
//! removes.

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use copilot_contracts::{
    ChatResponse, CreatePersonaRequest, DetailsResponse, ErrorResponse, ListResponse,
    PersonaDetailsResponse, PersonaResponse, UpdatePersonaRequest,
};
use copilot_core::shared::constants::SHUTDOWN_DRAIN_SECS;
use copilot_core::{
    DomainError, ModelId, NewPersona, Persona, PersonaId, PersonaRole, PersonaUpdate, ToolServerId,
};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::path::Id;
use crate::wire::convert::{ToCore, ToDto};
use crate::wire::serializer;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(get, update, delete))
        .routes(routes!(thread))
}

/// A persona as the API shows it.
pub fn response(persona: &Persona) -> PersonaResponse {
    let role = persona.role();
    PersonaResponse {
        id: persona.id().uuid(),
        name: persona.name().to_owned(),
        icon: persona.icon().to_owned(),
        instructions: persona.instructions().to_owned(),
        default_model_id: persona.default_model_id().map(ModelId::uuid),
        reasoning: persona.reasoning().map(ToDto::to_dto),
        builtin_tools: persona
            .builtin_tools()
            .iter()
            .map(|tool| tool.to_dto())
            .collect(),
        tool_server_ids: persona
            .tool_server_ids()
            .iter()
            .map(|id| id.uuid())
            .collect(),
        pinned: persona.pinned(),
        kind: role.kind.to_dto(),
        privileged: role.privileged,
        parent_id: role.parent_id.map(PersonaId::uuid),
        purpose: role.purpose.clone(),
        created_at: persona.created_at(),
        updated_at: persona.updated_at(),
    }
}

fn servers(ids: Vec<Uuid>) -> Vec<ToolServerId> {
    ids.into_iter().map(ToolServerId::new).collect()
}

#[utoipa::path(
    get,
    path = "/personas",
    operation_id = "personas_list",
    tag = "personas",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's assistants and agents, most recently updated first", body = ListResponse<PersonaResponse>)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<PersonaResponse>>, HttpError> {
    let personas = state.personas.list(&caller).await?;
    let items: Vec<PersonaResponse> = personas.iter().map(response).collect();
    Ok(axum::Json(ListResponse {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    get,
    path = "/personas/{id}/thread",
    operation_id = "personas_thread",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The assistant's id")),
    responses(
        (status = OK, description = "The main thread of an assistant with privileges, made on first use. It never ends, has the assistant's id and settings, and offers no approval for the whole thread", body = DetailsResponse<ChatResponse>),
        (status = NOT_FOUND, description = "The caller has no such persona", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "It has no privileges (`NO_MAIN_THREAD`)", body = ErrorResponse)
    )
)]
pub async fn thread(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ChatResponse>>, HttpError> {
    let chat = state.chats.main(&caller, PersonaId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: serializer::chat(&chat),
    }))
}

#[utoipa::path(
    post,
    path = "/personas",
    operation_id = "personas_create",
    tag = "personas",
    security(("bearerAuth" = [])),
    request_body = CreatePersonaRequest,
    responses(
        (status = CREATED, description = "The new persona", body = DetailsResponse<PersonaResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such model or tool server", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The caller has 100 of them (`PERSONA_LIMIT`)", body = ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<CreatePersonaRequest>,
) -> Result<(StatusCode, axum::Json<DetailsResponse<PersonaResponse>>), HttpError> {
    let input = NewPersona {
        name: body.name,
        icon: body.icon.unwrap_or_default(),
        instructions: body.instructions.unwrap_or_default(),
        default_model_id: body.default_model_id.map(ModelId::new),
        reasoning: body.reasoning.map(ToCore::to_core),
        builtin_tools: body
            .builtin_tools
            .map(|tools| tools.into_iter().map(ToCore::to_core).collect()),
        tool_server_ids: servers(body.tool_server_ids.unwrap_or_default()),
        pinned: body.pinned.unwrap_or(false),
        role: PersonaRole {
            kind: body.kind.map(ToCore::to_core).unwrap_or_default(),
            privileged: body.privileged.unwrap_or(false),
            parent_id: body.parent_id.map(PersonaId::new),
            purpose: body.purpose.unwrap_or_default(),
        },
    };
    let persona = state.personas.create(&caller, input).await?;
    let data = response(&persona);
    Ok((StatusCode::CREATED, axum::Json(DetailsResponse { data })))
}

#[utoipa::path(
    get,
    path = "/personas/{id}",
    operation_id = "personas_get",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The persona's id")),
    responses(
        (status = OK, description = "The persona with its capacity", body = DetailsResponse<PersonaDetailsResponse>),
        (status = NOT_FOUND, description = "The caller has no such persona", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<PersonaDetailsResponse>>, HttpError> {
    let id = PersonaId::new(id);
    let persona = state.personas.get(&caller, id).await?;
    let capacity = state.files.capacity(&caller, id).await?;
    Ok(axum::Json(DetailsResponse {
        data: PersonaDetailsResponse {
            persona: response(&persona),
            capacity: capacity.to_dto(),
        },
    }))
}

#[utoipa::path(
    patch,
    path = "/personas/{id}",
    operation_id = "personas_update",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The persona's id")),
    request_body = UpdatePersonaRequest,
    responses(
        (status = OK, description = "The saved persona", body = DetailsResponse<PersonaResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such persona, model, or tool server", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "It is the last privileged assistant (`LAST_ASSISTANT`), or it has agents of its own (`ASSISTANT_HAS_AGENTS`)", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdatePersonaRequest>,
) -> Result<axum::Json<DetailsResponse<PersonaResponse>>, HttpError> {
    let changes = PersonaUpdate {
        name: body.name,
        icon: body.icon,
        instructions: body.instructions,
        default_model_id: body.default_model_id.map(|id| id.map(ModelId::new)),
        reasoning: body.reasoning.map(|level| level.map(ToCore::to_core)),
        builtin_tools: body
            .builtin_tools
            .map(|tools| tools.into_iter().map(ToCore::to_core).collect()),
        tool_server_ids: body.tool_server_ids.map(servers),
        pinned: body.pinned,
        kind: body.kind.map(ToCore::to_core),
        privileged: body.privileged,
        parent_id: body.parent_id.map(|id| id.map(PersonaId::new)),
        purpose: body.purpose,
    };
    let persona = state
        .personas
        .update(&caller, PersonaId::new(id), changes)
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: response(&persona),
    }))
}

#[utoipa::path(
    delete,
    path = "/personas/{id}",
    operation_id = "personas_delete",
    tag = "personas",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The persona's id")),
    responses(
        (status = NO_CONTENT, description = "Deleted with its chats, files, and schedules"),
        (status = NOT_FOUND, description = "The caller has no such persona", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "It is the last privileged assistant (`LAST_ASSISTANT`), or it has agents of its own (`ASSISTANT_HAS_AGENTS`)", body = ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let id = PersonaId::new(id);
    state.personas.check_deletable(&caller, id).await?;
    // At most `MAX_ACTIVE_RUNS_PER_USER` live chats to look at.
    for chat in state.runs.chats(caller.user_id) {
        let in_persona = match state.chats.get(&caller, chat).await {
            Ok(found) => found.persona_id() == id,
            // Deleted meanwhile: its run is ending on its own.
            Err(DomainError::EntityNotFound { .. }) => false,
            Err(error) => return Err(error.into()),
        };
        if in_persona
            && !state
                .runs
                .stop(chat, Duration::from_secs(SHUTDOWN_DRAIN_SECS))
                .await
        {
            tracing::warn!(chat_id = %chat, persona_id = %id, "api.personas.delete.run-live");
        }
    }
    state.personas.delete(&caller, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use axum::Router;
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use crate::helpers::testing::{
        TestResponse, app_for, app_for_selected, granted_model, live_app, model, other_user,
        provider, read, register, request, send, tool_server,
    };

    async fn call(
        app: &Router,
        token: &str,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        send(app.clone(), request(method, uri, Some(token), body)).await
    }

    fn id(response: &TestResponse) -> String {
        response.body["data"]["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn personas_are_created_listed_changed_and_deleted(pool: DbPool) {
        let server = provider().await;
        let app = app_for(pool.clone(), &server).await;
        let alice = register(&app, "alice").await;
        let default_model = model(&app, &alice).await;
        let docs = tool_server(&pool, "alice", "docs").await;

        let created = call(
            &app,
            &alice,
            Method::POST,
            "/api/personas",
            Some(json!({
                "name": "  Research  ",
                "icon": "🔬",
                "instructions": "Cite sources.",
                "defaultModelId": default_model,
                "reasoning": "high",
                "builtinTools": ["schedules"],
                "toolServerIds": [docs],
                "pinned": true,
            })),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
        let data = &created.body["data"];
        assert_eq!(data["name"], "Research");
        assert_eq!(data["icon"], "🔬");
        assert_eq!(data["defaultModelId"], default_model.as_str());
        assert_eq!(data["reasoning"], "high");
        assert_eq!(data["builtinTools"], json!(["schedules"]));
        assert_eq!(data["toolServerIds"], json!([docs]));
        assert_eq!(data["pinned"], true);
        let research = id(&created);
        let plain = call(
            &app,
            &alice,
            Method::POST,
            "/api/personas",
            Some(json!({ "name": "Plain" })),
        )
        .await;
        assert_eq!(plain.body["data"]["icon"], "");
        assert_eq!(plain.body["data"]["reasoning"], Value::Null);
        assert_eq!(plain.body["data"]["toolServerIds"], json!([]));
        let plain = id(&plain);

        let all = call(&app, &alice, Method::GET, "/api/personas", None).await;
        assert_eq!(all.body["total"], 3, "with the first assistant");
        assert_eq!(all.body["items"][0]["id"], plain.as_str(), "newest first");
        let uri = format!("/api/personas/{research}");
        let details = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(details.status, StatusCode::OK);
        assert_eq!(details.body["data"]["name"], "Research");
        assert_eq!(
            details.body["data"]["capacity"],
            json!({ "used": 0, "window": null, "level": "unknown" }),
            "the mock reports no context window"
        );

        let changed = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({
                "defaultModelId": null,
                "reasoning": null,
                "toolServerIds": [],
                "pinned": false,
            })),
        )
        .await;
        assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
        let data = &changed.body["data"];
        assert_eq!(data["defaultModelId"], Value::Null);
        assert_eq!(data["reasoning"], Value::Null);
        assert_eq!(data["toolServerIds"], json!([]));
        assert_eq!(data["pinned"], false);
        assert_eq!(data["name"], "Research", "fields left out stay");
        assert_eq!(data["instructions"], "Cite sources.");

        let blank = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "name": " " })),
        )
        .await;
        assert_eq!(blank.status, StatusCode::BAD_REQUEST);

        let deleted = call(&app, &alice, Method::DELETE, &uri, None).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        let gone = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn roles_fit_together(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let list = call(&app, &alice, Method::GET, "/api/personas", None).await;
        let first = &list.body["items"][0];
        assert_eq!(
            (&first["kind"], &first["privileged"]),
            (&json!("assistant"), &json!(true))
        );
        let first = format!("/api/personas/{}", first["id"].as_str().expect("an id"));
        let last = call(&app, &alice, Method::DELETE, &first, None).await;
        assert_eq!(last.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(last.body["code"], "LAST_ASSISTANT");

        let create = async |token: &str, body: Value| {
            call(&app, token, Method::POST, "/api/personas", Some(body)).await
        };
        let health = json!({ "name": "Health", "purpose": "Meals and workouts" });
        let health = id(&create(&alice, health).await);
        let own = json!({ "name": "Meals", "kind": "agent", "parentId": health });
        let foreign = create(&bob, own.clone()).await;
        assert_eq!(foreign.status, StatusCode::BAD_REQUEST);
        assert_eq!(foreign.body["field"], "parentId");
        let meals = create(&alice, own).await;
        assert_eq!(meals.body["data"]["parentId"], health.as_str());
        let bold = json!({ "name": "Bold", "kind": "agent", "privileged": true });
        assert_eq!(create(&alice, bold).await.status, StatusCode::BAD_REQUEST);

        let health = format!("/api/personas/{health}");
        let parent = call(&app, &alice, Method::DELETE, &health, None).await;
        assert_eq!(parent.body["code"], "ASSISTANT_HAS_AGENTS");
        let shared = Some(json!({ "parentId": null, "purpose": "Food log" }));
        let meals = format!("/api/personas/{}", id(&meals));
        let shared = call(&app, &alice, Method::PATCH, &meals, shared).await;
        assert_eq!(shared.body["data"]["parentId"], Value::Null);
        assert_eq!(shared.body["data"]["purpose"], "Food log");
        let promoted = Some(json!({ "privileged": true }));
        let promoted = call(&app, &alice, Method::PATCH, &health, promoted).await;
        assert_eq!(promoted.body["data"]["privileged"], true);
        let gone = call(&app, &alice, Method::DELETE, &first, None).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT, "another one is left");
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn another_user_gets_404_for_personas_and_for_ids_in_bodies(pool: DbPool) {
        let server = provider().await;
        let app = app_for_selected(pool.clone(), &server).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let alice_model = granted_model(&app, &alice).await;
        let alice_server = tool_server(&pool, "alice", "docs").await;
        let persona = call(
            &app,
            &alice,
            Method::POST,
            "/api/personas",
            Some(json!({ "name": "Private", "instructions": "Secret plans." })),
        )
        .await;
        let persona = id(&persona);
        let uri = format!("/api/personas/{persona}");

        for (method, body) in [
            (Method::GET, None),
            (Method::PATCH, Some(json!({ "name": "Taken" }))),
            (Method::DELETE, None),
        ] {
            let response = call(&app, &bob, method.clone(), &uri, body).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{method}");
            assert_eq!(response.body["code"], "ENTITY_NOT_FOUND");
        }
        let list = call(&app, &bob, Method::GET, "/api/personas", None).await;
        assert_eq!(list.body["total"], 1);
        assert_eq!(list.body["items"][0]["name"], "Copilot");

        for body in [
            json!({ "name": "Mine", "defaultModelId": alice_model }),
            json!({ "name": "Mine", "toolServerIds": [alice_server] }),
        ] {
            let response = call(&app, &bob, Method::POST, "/api/personas", Some(body)).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.body);
        }
        let own = call(
            &app,
            &bob,
            Method::POST,
            "/api/personas",
            Some(json!({ "name": "Mine" })),
        )
        .await;
        let own = format!("/api/personas/{}", id(&own));
        for body in [
            json!({ "defaultModelId": alice_model }),
            json!({ "toolServerIds": [alice_server] }),
        ] {
            let response = call(&app, &bob, Method::PATCH, &own, Some(body)).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.body);
        }
        let chat = call(
            &app,
            &bob,
            Method::POST,
            "/api/chats",
            Some(json!({ "personaId": persona })),
        )
        .await;
        assert_eq!(chat.status, StatusCode::NOT_FOUND, "a chat in A's persona");

        let mine = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(mine.body["data"]["name"], "Private", "unchanged");
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn deleting_a_persona_stops_the_live_runs_of_its_chats_first(pool: DbPool) {
        let server = provider().await;
        // A provider that takes long to answer keeps the run live.
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let app = app_for(pool.clone(), &server).await;
        let alice = register(&app, "alice").await;
        let default_model = model(&app, &alice).await;
        let persona = call(
            &app,
            &alice,
            Method::POST,
            "/api/personas",
            Some(json!({ "name": "Busy", "defaultModelId": default_model })),
        )
        .await;
        let persona = id(&persona);
        let chat = call(
            &app,
            &alice,
            Method::POST,
            "/api/chats",
            Some(json!({ "personaId": persona, "modelId": default_model })),
        )
        .await;
        let chat = id(&chat);

        let turn = tokio::spawn(read(
            app.clone(),
            request(
                Method::POST,
                &format!("/api/chats/{chat}/messages"),
                Some(&alice),
                Some(json!({ "text": "Hello" })),
            ),
        ));
        // Wait until the run is waiting for the provider.
        let started = Instant::now();
        loop {
            let requests = server.received_requests().await.unwrap_or_default();
            if requests
                .iter()
                .any(|request| request.url.path() == "/v1/chat/completions")
            {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the run starts"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let started = Instant::now();
        let deleted = call(
            &app,
            &alice,
            Method::DELETE,
            &format!("/api/personas/{persona}"),
            None,
        )
        .await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        let (status, _, body) = tokio::time::timeout(Duration::from_secs(10), turn)
            .await
            .expect("the run ended with the delete, long before the provider answered")
            .expect("the turn task");
        assert_eq!(status, StatusCode::OK);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(body.contains("\"cancelled\""), "{body}");
        assert!(body.contains("\"type\":\"done\""), "{body}");
        let gone = call(
            &app,
            &alice,
            Method::GET,
            &format!("/api/chats/{chat}"),
            None,
        )
        .await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND, "the chat went with it");
    }
}
