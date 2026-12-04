//! `/api/providers`: provider connections, their models, refreshes, and API detection
//! (`ProviderService`, `ModelService`).

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use copilot_contracts::{
    CreateProviderRequest, DetailsResponse, DetectApiResponse, ErrorResponse, ListResponse,
    ModelResponse, ProviderDetailsResponse, ProviderResponse, ProviderSharing, ProviderUsage,
    RefreshResponse, UpdateProviderRequest,
};
use copilot_core::shared::constants::SHUTDOWN_DRAIN_SECS;
use copilot_core::{
    Actor, KeyChange, KeyState, ModelQuery, NewProvider, Provider, ProviderId, ProviderUpdate,
};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::auth::Caller;
use crate::routes::models;
use crate::routes::path::Id;
use crate::wire::convert::{ToCore, ToDto, access};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(get, update, delete))
        .routes(routes!(refresh))
        .routes(routes!(detect))
        .routes(routes!(models))
}

/// What a response says about a connection's secrets: whether the key and the custom headers
/// are stored (and, for details, still open), and the headers' names.
struct Secrets {
    key: KeyState,
    headers: KeyState,
    header_names: Vec<String>,
}

/// A connection as the API shows it. `secrets` come from the caller: lists and writes report
/// `set` for any stored key or headers without checking that they open.
fn response(caller: &Actor, provider: &Provider, secrets: Secrets) -> ProviderResponse {
    ProviderResponse {
        id: provider.id().uuid(),
        kind: provider.kind().to_dto(),
        preset: provider.preset().to_dto(),
        api: provider.api().map(ToDto::to_dto),
        name: provider.name().to_owned(),
        base_url: provider.base_url().as_str().to_owned(),
        enabled: provider.enabled(),
        key: secrets.key.to_dto(),
        header_names: secrets.header_names,
        headers: secrets.headers.to_dto(),
        tags: provider.tags().to_vec(),
        shared: provider.audience().map(|audience| ProviderSharing {
            audience: audience.to_dto(),
        }),
        access: access(caller, provider.user_id()),
        created_at: provider.created_at(),
        updated_at: provider.updated_at(),
    }
}

/// A connection with whether its key and headers are stored, without checking that they open;
/// the headers open for their names.
fn shown(state: &AppState, caller: &Actor, provider: &Provider) -> ProviderResponse {
    response(
        caller,
        provider,
        Secrets {
            key: KeyState::stored(provider.api_key_sealed()),
            headers: KeyState::stored(provider.headers_sealed()),
            header_names: state.providers.header_names(provider),
        },
    )
}

#[utoipa::path(
    get,
    path = "/providers",
    operation_id = "providers_list",
    tag = "providers",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's connections, oldest first", body = ListResponse<ProviderResponse>)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<ProviderResponse>>, HttpError> {
    let providers = state.providers.list(&caller).await?;
    let items: Vec<ProviderResponse> = providers
        .iter()
        .map(|provider| shown(&state, &caller, provider))
        .collect();
    Ok(axum::Json(ListResponse {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    post,
    path = "/providers",
    operation_id = "providers_create",
    tag = "providers",
    security(("bearerAuth" = [])),
    request_body = CreateProviderRequest,
    responses(
        (status = CREATED, description = "The new connection", body = DetailsResponse<ProviderResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<CreateProviderRequest>,
) -> Result<(StatusCode, axum::Json<DetailsResponse<ProviderResponse>>), HttpError> {
    let provider = state
        .providers
        .create(
            &caller,
            NewProvider {
                kind: body.kind.to_core(),
                preset: body.preset.to_core(),
                api: body.api.map(ToCore::to_core),
                name: body.name,
                base_url: body.base_url,
                api_key: body.api_key,
                headers: body.headers.unwrap_or_default(),
                tags: body.tags.unwrap_or_default(),
            },
        )
        .await?;
    let data = shown(&state, &caller, &provider);
    Ok((StatusCode::CREATED, axum::Json(DetailsResponse { data })))
}

#[utoipa::path(
    get,
    path = "/providers/{id}",
    operation_id = "providers_get",
    tag = "providers",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    responses(
        (status = OK, description = "The connection with its usage counts", body = DetailsResponse<ProviderDetailsResponse>),
        (status = NOT_FOUND, description = "The caller has no such connection", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ProviderDetailsResponse>>, HttpError> {
    let details = state.providers.get(&caller, ProviderId::new(id)).await?;
    let usage = details.usage;
    let secrets = Secrets {
        key: details.key,
        headers: details.headers,
        header_names: state.providers.header_names(&details.provider),
    };
    Ok(axum::Json(DetailsResponse {
        data: ProviderDetailsResponse {
            provider: response(&caller, &details.provider, secrets),
            usage: ProviderUsage {
                chats: usage.chats,
                projects: usage.projects,
                schedules: usage.schedules,
            },
        },
    }))
}

#[utoipa::path(
    patch,
    path = "/providers/{id}",
    operation_id = "providers_update",
    tag = "providers",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    request_body = UpdateProviderRequest,
    responses(
        (status = OK, description = "The saved connection", body = DetailsResponse<ProviderResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such connection", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdateProviderRequest>,
) -> Result<axum::Json<DetailsResponse<ProviderResponse>>, HttpError> {
    let changes = ProviderUpdate {
        name: body.name,
        api: body.api.map(ToCore::to_core),
        base_url: body.base_url,
        // A blank key clears the stored one (`ProviderService` seals only non-blank keys).
        api_key: body.api_key.map(KeyChange::Set),
        headers: body.headers,
        tags: body.tags,
        enabled: body.enabled,
    };
    let provider = state
        .providers
        .update(&caller, ProviderId::new(id), changes)
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: shown(&state, &caller, &provider),
    }))
}

#[utoipa::path(
    delete,
    path = "/providers/{id}",
    operation_id = "providers_delete",
    tag = "providers",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    responses(
        (status = NO_CONTENT, description = "Deleted with its models, after the caller's answers on them stop; schedules that ran one are turned off"),
        (status = NOT_FOUND, description = "The caller has no such connection", body = ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let id = ProviderId::new(id);
    state.providers.get(&caller, id).await?;
    // Answers stop before their model goes, so each saves as `cancelled`, never half-written.
    for chat in state.runs.chats_on(id) {
        if !state
            .runs
            .stop(chat, Duration::from_secs(SHUTDOWN_DRAIN_SECS))
            .await
        {
            tracing::warn!(chat_id = %chat, provider_id = %id, "api.providers.delete.run-live");
        }
    }
    state.providers.delete(&caller, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/providers/{id}/refresh",
    operation_id = "providers_refresh",
    tag = "providers",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    responses(
        (status = OK, description = "What the refresh changed", body = DetailsResponse<RefreshResponse>),
        (status = NOT_FOUND, description = "The caller has no such connection", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The provider could not list its models", body = ErrorResponse)
    )
)]
pub async fn refresh(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<RefreshResponse>>, HttpError> {
    let report = state
        .providers
        .refresh(&caller, ProviderId::new(id))
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: RefreshResponse {
            added: report.added,
            updated: report.updated,
            unavailable: report.unavailable,
            enabled: report.enabled,
        },
    }))
}

#[utoipa::path(
    post,
    path = "/providers/{id}/detect-api",
    operation_id = "providers_detect_api",
    tag = "providers",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    responses(
        (status = OK, description = "The connection on the API its server has (Chat Completions when the server's answer does not tell)", body = DetailsResponse<DetectApiResponse>),
        (status = BAD_REQUEST, description = "Not an OpenAI-compatible connection of the custom preset", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such connection", body = ErrorResponse)
    )
)]
pub async fn detect(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<DetectApiResponse>>, HttpError> {
    let found = state.providers.detect(&caller, ProviderId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: DetectApiResponse {
            provider: shown(&state, &caller, &found.provider),
            detected: found.detected,
        },
    }))
}

#[utoipa::path(
    get,
    path = "/providers/{id}/models",
    operation_id = "providers_models",
    tag = "providers",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    responses(
        (status = OK, description = "Every known model of the connection", body = ListResponse<ModelResponse>),
        (status = NOT_FOUND, description = "The caller has no such connection", body = ErrorResponse)
    )
)]
pub async fn models(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<ListResponse<ModelResponse>>, HttpError> {
    let views = state
        .models
        .list(&caller, ModelQuery::provider(ProviderId::new(id)))
        .await?;
    Ok(axum::Json(models::list_response(&caller, &views)))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use axum::Router;
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::{Value, json};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    use crate::helpers::testing::{
        TestResponse, live_app, model, other_user, provider, read, register, request, send,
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

    /// A connection of `token`'s user with a key; its id.
    async fn connection(app: &Router, token: &str) -> String {
        let created = call(
            app,
            token,
            Method::POST,
            "/api/providers",
            Some(json!({
                "kind": "openai",
                "preset": "custom",
                "name": "Gateway",
                "baseUrl": "https://api.example.com/v1",
                "apiKey": "sk-test",
            })),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
        created.body["data"]["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "runs in the Postgres step of make check"]
    async fn a_connection_is_read_changed_and_deleted_by_its_owner(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let id = connection(&app, &alice).await;
        let uri = format!("/api/providers/{id}");

        let details = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(details.status, StatusCode::OK);
        assert_eq!(details.body["data"]["id"], id.as_str());
        assert_eq!(details.body["data"]["key"], "set", "the key opens");
        assert_eq!(
            details.body["data"]["usage"],
            json!({ "chats": 0, "projects": 0, "schedules": 0 })
        );

        let moved = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "baseUrl": "https://api.example.com/v2", "name": "Renamed" })),
        )
        .await;
        assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
        assert_eq!(moved.body["data"]["name"], "Renamed");
        assert_eq!(moved.body["data"]["baseUrl"], "https://api.example.com/v2");
        assert_eq!(moved.body["data"]["key"], "set", "the same origin keeps it");

        let elsewhere = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "baseUrl": "https://other.example.com/v1" })),
        )
        .await;
        assert_eq!(elsewhere.status, StatusCode::OK);
        assert_eq!(
            elsewhere.body["data"]["key"], "missing",
            "a new origin clears the key"
        );

        let keyed = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "apiKey": "sk-new", "enabled": false })),
        )
        .await;
        assert_eq!(keyed.body["data"]["key"], "set");
        assert_eq!(keyed.body["data"]["enabled"], false);
        let cleared = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "apiKey": "" })),
        )
        .await;
        assert_eq!(
            cleared.body["data"]["key"], "missing",
            "a blank key clears it"
        );

        let invalid = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "baseUrl": "ftp://example.com" })),
        )
        .await;
        assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
        assert_eq!(invalid.body["field"], "baseUrl");

        let deleted = call(&app, &alice, Method::DELETE, &uri, None).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        let gone = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND);
        let again = call(&app, &alice, Method::DELETE, &uri, None).await;
        assert_eq!(again.status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "runs in the Postgres step of make check"]
    async fn custom_headers_reach_the_server_and_only_their_names_come_back(pool: DbPool) {
        let server = wiremock::MockServer::start().await;
        // A gateway behind Cloudflare Access: nothing answers without the Access pair.
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("cf-access-client-id", "id.access"))
            .and(header("cf-access-client-secret", "TOPSECRET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{ "id": "gateway-1", "object": "model" }],
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/responses"))
            .and(header("cf-access-client-secret", "TOPSECRET"))
            .respond_with(ResponseTemplate::new(400))
            .mount(&server)
            .await;
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let created = call(
            &app,
            &alice,
            Method::POST,
            "/api/providers",
            Some(json!({
                "kind": "openai",
                "preset": "custom",
                "name": "LiteLLM",
                "baseUrl": format!("{}/v1", server.uri()),
                "headers": {
                    "CF-Access-Client-Id": "id.access",
                    "CF-Access-Client-Secret": "TOPSECRET",
                },
            })),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
        assert!(!created.body.to_string().contains("TOPSECRET"));
        let data = &created.body["data"];
        assert_eq!(data["api"], "responses", "the server validated the probe");
        assert_eq!(data["headers"], "set");
        assert_eq!(
            data["headerNames"],
            json!(["CF-Access-Client-Id", "CF-Access-Client-Secret"])
        );
        let uri = format!("/api/providers/{}", data["id"].as_str().expect("an id"));

        let refreshed = call(&app, &alice, Method::POST, &format!("{uri}/refresh"), None).await;
        assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.body);
        assert_eq!(refreshed.body["data"]["added"], 1);
        let details = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(details.body["data"]["headers"], "set", "they open");

        let reserved = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "headers": { "Authorization": "Bearer x" } })),
        )
        .await;
        assert_eq!(reserved.status, StatusCode::BAD_REQUEST);
        assert_eq!(reserved.body["field"], "headers");
        assert_eq!(
            reserved.body["error"],
            "The Authorization header is set by Copilot."
        );

        let cleared = call(
            &app,
            &alice,
            Method::PATCH,
            &uri,
            Some(json!({ "headers": {} })),
        )
        .await;
        assert_eq!(cleared.body["data"]["headers"], "missing");
        assert_eq!(cleared.body["data"]["headerNames"], json!([]));

        // Without the Access pair the probe matches no mock: a 404, so no Responses API.
        let detected = call(
            &app,
            &alice,
            Method::POST,
            &format!("{uri}/detect-api"),
            None,
        )
        .await;
        assert_eq!(detected.status, StatusCode::OK, "{}", detected.body);
        assert_eq!(detected.body["data"]["api"], "chat_completions");
        assert_eq!(detected.body["data"]["detected"], true);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "runs in the Postgres step of make check"]
    async fn another_user_gets_404_for_every_connection_route(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let id = connection(&app, &alice).await;
        let uri = format!("/api/providers/{id}");

        for (method, path, body) in [
            (Method::GET, uri.clone(), None),
            (Method::PATCH, uri.clone(), Some(json!({ "name": "Mine" }))),
            (Method::DELETE, uri.clone(), None),
            (Method::POST, format!("{uri}/refresh"), None),
            (Method::POST, format!("{uri}/detect-api"), None),
            (Method::GET, format!("{uri}/models"), None),
        ] {
            let response = call(&app, &bob, method.clone(), &path, body).await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{method} {path}");
            assert_eq!(response.body["code"], "ENTITY_NOT_FOUND", "{method} {path}");
        }
        let list = call(&app, &bob, Method::GET, "/api/providers", None).await;
        assert_eq!(list.body["total"], 0);

        let mine = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(mine.status, StatusCode::OK);
        assert_eq!(mine.body["data"]["name"], "Gateway", "unchanged");
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "runs in the Postgres step of make check"]
    async fn deleting_a_connection_counts_then_releases_what_used_its_models(pool: DbPool) {
        let server = provider().await;
        let app = live_app(pool.clone()).await;
        let alice = register(&app, "alice").await;
        let created = call(
            &app,
            &alice,
            Method::POST,
            "/api/providers",
            Some(json!({
                "kind": "openai",
                "preset": "custom",
                "name": "Mock",
                "baseUrl": format!("{}/v1", server.uri()),
            })),
        )
        .await;
        let id = created.body["data"]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        let uri = format!("/api/providers/{id}");
        let refreshed = call(&app, &alice, Method::POST, &format!("{uri}/refresh"), None).await;
        assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.body);
        let models = call(&app, &alice, Method::GET, &format!("{uri}/models"), None).await;
        let model = models.body["items"][0]["id"]
            .as_str()
            .expect("a model")
            .to_owned();

        let chat = call(
            &app,
            &alice,
            Method::POST,
            "/api/chats",
            Some(json!({ "modelId": model })),
        )
        .await;
        assert_eq!(chat.status, StatusCode::CREATED, "{}", chat.body);
        let chat = chat.body["data"]["id"].as_str().expect("a chat").to_owned();
        let schedule = uuid::Uuid::now_v7();
        sqlx::query(
            "INSERT INTO schedules (created_at, updated_at, next_run_at, id, user_id, model_id, \
             enabled, name, cron, timezone, prompt, created_by) \
             SELECT now(), now(), now(), $1, user_id, id, true, 'Daily', '0 9 * * *', 'UTC', \
             'Summarize.', 'user' FROM models WHERE id = $2",
        )
        .bind(schedule)
        .bind(uuid::Uuid::parse_str(&model).expect("a uuid"))
        .execute(&pool)
        .await
        .expect("schedule inserted");

        let bob = other_user(&app, &alice, "bob").await;
        let foreign = call(
            &app,
            &bob,
            Method::PATCH,
            &format!("/api/models/{model}"),
            Some(json!({ "enabled": false })),
        )
        .await;
        assert_eq!(
            foreign.status,
            StatusCode::NOT_FOUND,
            "another user's model"
        );
        let picker = call(&app, &bob, Method::GET, "/api/models", None).await;
        assert_eq!(picker.body["total"], 0);

        let details = call(&app, &alice, Method::GET, &uri, None).await;
        assert_eq!(
            details.body["data"]["usage"],
            json!({ "chats": 1, "projects": 0, "schedules": 1 })
        );
        assert_eq!(details.body["data"]["key"], "missing");

        let deleted = call(&app, &alice, Method::DELETE, &uri, None).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        let (enabled, reason): (bool, Option<String>) =
            sqlx::query_as("SELECT enabled, disabled_reason FROM schedules WHERE id = $1")
                .bind(schedule)
                .fetch_one(&pool)
                .await
                .expect("the schedule stays");
        assert!(!enabled, "a schedule that loses its model is turned off");
        assert_eq!(reason.as_deref(), Some("Model removed"));
        let kept = call(
            &app,
            &alice,
            Method::GET,
            &format!("/api/chats/{chat}"),
            None,
        )
        .await;
        assert_eq!(kept.status, StatusCode::OK, "the chat stays");
        assert_eq!(kept.body["data"]["modelId"], Value::Null);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "runs in the Postgres step of make check"]
    async fn deleting_a_connection_stops_its_live_answers_first(pool: DbPool) {
        let server = provider().await;
        // A provider that takes long to answer keeps the run live.
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let chosen = model(&app, &alice, &server).await;
        let connection = call(&app, &alice, Method::GET, "/api/providers", None).await;
        let connection = connection.body["items"][0]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        let chat = call(
            &app,
            &alice,
            Method::POST,
            "/api/chats",
            Some(json!({ "modelId": chosen })),
        )
        .await;
        let chat = chat.body["data"]["id"].as_str().expect("an id").to_owned();

        let turn = tokio::spawn(read(
            app.clone(),
            request(
                Method::POST,
                &format!("/api/chats/{chat}/messages"),
                Some(&alice),
                Some(json!({ "text": "Hello" })),
            ),
        ));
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

        let deleted = call(
            &app,
            &alice,
            Method::DELETE,
            &format!("/api/providers/{connection}"),
            None,
        )
        .await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        let (status, _, body) = tokio::time::timeout(Duration::from_secs(10), turn)
            .await
            .expect("the run ended with the delete, long before the provider answered")
            .expect("the turn task");
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("\"cancelled\""), "{body}");
        let messages = call(
            &app,
            &alice,
            Method::GET,
            &format!("/api/chats/{chat}/messages"),
            None,
        )
        .await;
        let answer = &messages.body["items"][1];
        assert_eq!(answer["status"], "cancelled", "saved, never left streaming");
        assert_eq!(
            answer["modelId"],
            Value::Null,
            "its model went with the connection"
        );
    }
}
