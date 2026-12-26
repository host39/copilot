//! Who may use connections and shared items (`AccessService`, administrators only): per
//! `selected` connection (`/providers/{id}/access`, granted model by model), per tool server
//! (`/tool-servers/{id}/access`), and per user (`/users/{id}/access`). A plain user gets `403`;
//! an item the caller may not see is `404`.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use copilot_contracts::{
    DetailsResponse, ErrorResponse, ModelGrant, ProviderAccessRequest, ProviderAccessResponse,
    ToolServerAccessRequest, ToolServerAccessResponse, UserAccessRequest, UserAccessResponse,
};
use copilot_core::shared::constants::SHUTDOWN_DRAIN_SECS;
use copilot_core::{
    Actor, ChatId, ModelId, ProviderAccess, ProviderId, ServerAccess, ToolServerId, UserGrants,
    UserId,
};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::config::ServerState;
use crate::helpers::caller::Caller;
use crate::routes::path::Id;
use crate::wire::convert::{ToCore, ToDto};

/// What administrators decide about the operator's connections. Nothing of it is anybody's own
/// data, so an administrator with an encrypted account can do it too.
pub fn connections() -> OpenApiRouter<ServerState> {
    OpenApiRouter::new()
        .routes(routes!(provider, set_provider))
        .routes(routes!(user, set_user))
}

/// Who may use a shared tool server.
pub fn servers() -> OpenApiRouter<ServerState> {
    OpenApiRouter::new().routes(routes!(server, set_server))
}

/// Stops `chat`'s run, waiting for it to save its answer as `cancelled`.
async fn stop(state: &ServerState, chat: ChatId) {
    if !state
        .app
        .runs
        .stop(chat, Duration::from_secs(SHUTDOWN_DRAIN_SECS))
        .await
    {
        tracing::warn!(chat_id = %chat, "api.access.stop.run-live");
    }
}

/// Stops the runs whose chat's model the running user may no longer use (`users`: only theirs;
/// `None`: everyone's), after grants changed.
async fn stop_revoked(state: &ServerState, users: Option<UserId>) {
    for (chat, user) in state.app.runs.all() {
        if users.is_some_and(|only| only != user) {
            continue;
        }
        let actor = Actor::user(user);
        let model = match state.app.chats.get(&actor, chat).await {
            Ok(found) => found.model_id(),
            Err(_) => continue,
        };
        let usable = match model {
            Some(model) => state.app.models.get(&actor, model).await.is_ok(),
            None => false,
        };
        if !usable {
            stop(state, chat).await;
        }
    }
}

fn provider_response(access: ProviderAccess) -> ProviderAccessResponse {
    let mut grants: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
    for (user, model) in access.grants {
        grants.entry(user.uuid()).or_default().push(model.uuid());
    }
    ProviderAccessResponse {
        audience: access.audience.to_dto(),
        grants: grants
            .into_iter()
            .map(|(user_id, model_ids)| ModelGrant { user_id, model_ids })
            .collect(),
    }
}

fn server_response(access: ServerAccess) -> ToolServerAccessResponse {
    ToolServerAccessResponse {
        audience: access.audience.map(ToDto::to_dto),
        credentials: access.credentials.to_dto(),
        user_ids: access.users.iter().map(|user| user.uuid()).collect(),
    }
}

fn user_response(grants: UserGrants) -> UserAccessResponse {
    UserAccessResponse {
        model_ids: grants.models.iter().map(|id| id.uuid()).collect(),
        tool_server_ids: grants.servers.iter().map(|id| id.uuid()).collect(),
    }
}

#[utoipa::path(
    get,
    path = "/providers/{id}/access",
    operation_id = "access_provider",
    tag = "access",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    responses(
        (status = OK, description = "Its audience and, per user, the models granted", body = DetailsResponse<ProviderAccessResponse>),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such connection", body = ErrorResponse)
    )
)]
pub async fn provider(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ProviderAccessResponse>>, HttpError> {
    let access = state.access.provider(&caller, ProviderId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: provider_response(access),
    }))
}

#[utoipa::path(
    put,
    path = "/providers/{id}/access",
    operation_id = "access_set_provider",
    tag = "access",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The connection's id")),
    request_body = ProviderAccessRequest,
    responses(
        (status = OK, description = "The grants now; answers of users who lost their model stop", body = DetailsResponse<ProviderAccessResponse>),
        (status = BAD_REQUEST, description = "The connection is for everyone, or a grant names a model of another connection or an unknown or disabled user", body = ErrorResponse),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such connection", body = ErrorResponse)
    )
)]
pub async fn set_provider(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<ProviderAccessRequest>,
) -> Result<axum::Json<DetailsResponse<ProviderAccessResponse>>, HttpError> {
    let grants = body
        .grants
        .into_iter()
        .flat_map(|grant| {
            let user = UserId::new(grant.user_id);
            grant
                .model_ids
                .into_iter()
                .map(move |model| (user, ModelId::new(model)))
        })
        .collect();
    let access = state
        .access
        .set_provider(&caller, ProviderId::new(id), grants)
        .await?;
    stop_revoked(&state, None).await;
    Ok(axum::Json(DetailsResponse {
        data: provider_response(access),
    }))
}

#[utoipa::path(
    get,
    path = "/tool-servers/{id}/access",
    operation_id = "access_tool_server",
    tag = "access",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    responses(
        (status = OK, description = "Its audience (`null`: not shared), where its credentials come from, and the users granted it", body = DetailsResponse<ToolServerAccessResponse>),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such tool server of the caller's, and no such shared one", body = ErrorResponse)
    )
)]
pub async fn server(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ToolServerAccessResponse>>, HttpError> {
    let access = state.access.server(&caller, ToolServerId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: server_response(access),
    }))
}

#[utoipa::path(
    put,
    path = "/tool-servers/{id}/access",
    operation_id = "access_set_tool_server",
    tag = "access",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The tool server's id")),
    request_body = ToolServerAccessRequest,
    responses(
        (status = OK, description = "Shared with the audience, credentials, and grants, or no longer shared (`audience` `null`: other users' personas and chats lose it, and every user's own credentials and sign-ins are deleted)", body = DetailsResponse<ToolServerAccessResponse>),
        (status = BAD_REQUEST, description = "Grants without an audience, an unknown or disabled user, `per_user` credentials for a stdio server, or `shared` credentials for an OAuth server", body = ErrorResponse),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such tool server of the caller's, and no such shared one", body = ErrorResponse)
    )
)]
pub async fn set_server(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<ToolServerAccessRequest>,
) -> Result<axum::Json<DetailsResponse<ToolServerAccessResponse>>, HttpError> {
    let access = state
        .access
        .set_server(
            &caller,
            ToolServerId::new(id),
            ServerAccess {
                audience: body.audience.map(ToCore::to_core),
                credentials: body.credentials.to_core(),
                users: body.user_ids.into_iter().map(UserId::new).collect(),
            },
        )
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: server_response(access),
    }))
}

#[utoipa::path(
    get,
    path = "/users/{id}/access",
    operation_id = "access_user",
    tag = "access",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The user's id")),
    responses(
        (status = OK, description = "The shared models and tool servers granted to the user", body = DetailsResponse<UserAccessResponse>),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such active user", body = ErrorResponse)
    )
)]
pub async fn user(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<UserAccessResponse>>, HttpError> {
    let grants = state.access.user(&caller, UserId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: user_response(grants),
    }))
}

#[utoipa::path(
    put,
    path = "/users/{id}/access",
    operation_id = "access_set_user",
    tag = "access",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The user's id")),
    request_body = UserAccessRequest,
    responses(
        (status = OK, description = "What the user is granted now", body = DetailsResponse<UserAccessResponse>),
        (status = BAD_REQUEST, description = "A model of a connection that is for everyone, or a tool server that is not shared", body = ErrorResponse),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such active user", body = ErrorResponse)
    )
)]
pub async fn set_user(
    State(state): State<ServerState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UserAccessRequest>,
) -> Result<axum::Json<DetailsResponse<UserAccessResponse>>, HttpError> {
    let grants = UserGrants {
        models: body.model_ids.into_iter().map(ModelId::new).collect(),
        servers: body
            .tool_server_ids
            .into_iter()
            .map(ToolServerId::new)
            .collect(),
    };
    let user = UserId::new(id);
    let grants = state.access.set_user(&caller, user, grants).await?;
    stop_revoked(&state, Some(user)).await;
    Ok(axum::Json(DetailsResponse {
        data: user_response(grants),
    }))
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
        TestResponse, app_for_selected, granted_model, live_app, login, other_user, provider, read,
        register, request, send,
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

    async fn id(app: &Router, token: &str) -> String {
        let me = call(app, token, Method::GET, "/api/auth/me", None).await;
        me.body["data"]["id"].as_str().expect("an id").to_owned()
    }

    /// The models in `token`'s picker.
    async fn picker(app: &Router, token: &str) -> Vec<Value> {
        let models = call(app, token, Method::GET, "/api/models", None).await;
        assert_eq!(models.status, StatusCode::OK);
        models.body["items"].as_array().expect("items").clone()
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_selected_connection_reaches_granted_users_without_its_settings(pool: DbPool) {
        let server = provider().await;
        let app = app_for_selected(pool, &server).await;
        let admin = register(&app, "admin").await;
        let bob = other_user(&app, &admin, "bob").await;
        let carol = other_user(&app, &admin, "carol").await;
        let bob_id = id(&app, &bob).await;
        let listed = call(&app, &admin, Method::GET, "/api/providers", None).await;
        let connection = &listed.body["items"][0];
        assert_eq!(connection["audience"], "selected");
        let model_id = connection["models"][0]["id"].as_str().expect("a model");
        let access = format!(
            "/api/providers/{}/access",
            connection["id"].as_str().expect("an id")
        );
        assert!(
            picker(&app, &admin).await.is_empty(),
            "administrators need a grant too"
        );

        let body = json!({ "grants": [{ "userId": bob_id, "modelIds": [model_id] }] });
        for (method, body) in [(Method::GET, None), (Method::PUT, Some(body.clone()))] {
            let refused = call(&app, &bob, method, &access, body).await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN);
        }
        let granted = call(&app, &admin, Method::PUT, &access, Some(body)).await;
        assert_eq!(granted.status, StatusCode::OK, "{}", granted.body);
        assert_eq!(granted.body["data"]["audience"], "selected");
        assert_eq!(granted.body["data"]["grants"][0]["userId"], bob_id.as_str());
        let read = call(&app, &admin, Method::GET, &access, None).await;
        assert_eq!(read.body, granted.body);
        let user = call(
            &app,
            &admin,
            Method::GET,
            &format!("/api/users/{bob_id}/access"),
            None,
        )
        .await;
        assert_eq!(user.body["data"]["modelIds"], json!([model_id]));

        // Bob uses the granted model and sees nothing of the connection's settings.
        let picked = picker(&app, &bob).await;
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0]["id"], model_id);
        assert!(!picked[0].to_string().contains(&server.uri()));
        assert!(picker(&app, &carol).await.is_empty());

        // A revoke takes the model away.
        let revoked = call(
            &app,
            &admin,
            Method::PUT,
            &format!("/api/users/{bob_id}/access"),
            Some(json!({})),
        )
        .await;
        assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.body);
        assert!(picker(&app, &bob).await.is_empty());
        let users = call(&app, &bob, Method::GET, "/api/users/x/access", None).await;
        assert_eq!(users.status, StatusCode::BAD_REQUEST, "a malformed id");
        let users = call(
            &app,
            &bob,
            Method::GET,
            &format!("/api/users/{bob_id}/access"),
            None,
        )
        .await;
        assert_eq!(users.status, StatusCode::FORBIDDEN);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_revoked_model_stops_its_live_answer(pool: DbPool) {
        let server = provider().await;
        // A provider that takes long to answer keeps the run live.
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let app = app_for_selected(pool, &server).await;
        let admin = register(&app, "admin").await;
        let model = granted_model(&app, &admin).await;
        let chat = call(
            &app,
            &admin,
            Method::POST,
            "/api/chats",
            Some(json!({ "modelId": model })),
        )
        .await;
        let chat = chat.body["data"]["id"].as_str().expect("an id").to_owned();
        let messages = format!("/api/chats/{chat}/messages");
        let turn = tokio::spawn(read(
            app.clone(),
            request(
                Method::POST,
                &messages,
                Some(&admin),
                Some(json!({ "text": "Hello" })),
            ),
        ));
        let started = Instant::now();
        while !server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .any(|request| request.url.path() == "/v1/chat/completions")
        {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the run starts"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let user = id(&app, &admin).await;
        let revoked = call(
            &app,
            &admin,
            Method::PUT,
            &format!("/api/users/{user}/access"),
            Some(json!({})),
        )
        .await;
        assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.body);
        let (_, _, body) = tokio::time::timeout(Duration::from_secs(10), turn)
            .await
            .expect("the run ended with the grant, long before the provider answered")
            .expect("the turn task");
        assert!(body.contains("\"cancelled\""), "{body}");
        let saved = call(&app, &admin, Method::GET, &messages, None).await;
        assert_eq!(saved.body["items"][1]["status"], "cancelled");
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn reseal_preserves_owners_viewers_and_display_names(pool: DbPool) {
        use crate::helpers::auth::testing::{ENCRYPTION_KEY, with_keys};
        use crate::helpers::testing::{config, live_app_with};

        let app = live_app(pool.clone()).await;
        let admin = register(&app, "admin").await;
        let viewer = other_user(&app, &admin, "viewer").await;
        let create = |name| {
            call(
                &app,
                &admin,
                Method::POST,
                "/api/tool-servers",
                Some(
                    json!({"name": name, "url": "https://mcp.example.com/mcp", "bearer": "owner-only"}),
                ),
            )
        };
        let personal = create("Personal").await;
        let shared = create("Shared").await;
        let personal = format!(
            "/api/tool-servers/{}",
            personal.body["data"]["id"].as_str().unwrap()
        );
        let id = shared.body["data"]["id"].as_str().unwrap();
        let grant = call(
            &app,
            &admin,
            Method::PUT,
            &format!("/api/tool-servers/{id}/access"),
            Some(json!({"audience":"everyone", "credentials":"per_user", "userIds":[]})),
        )
        .await;
        assert_eq!(grant.status, StatusCode::OK);
        let shared = format!("/api/shared/tool-servers/{id}");
        let saved = call(
            &app,
            &viewer,
            Method::PUT,
            &format!("{shared}/credentials"),
            Some(json!({"bearer":"viewer-only"})),
        )
        .await;
        assert_eq!(saved.status, StatusCode::OK);
        drop(app);

        let next = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
        let both = with_keys(next, Some(ENCRYPTION_KEY));
        let current = with_keys(next, None);
        // Missing the previous key leaves the old values in place. A locked viewer
        // credential must keep the maintenance command from reporting success too.
        assert!(current.reseal(&pool).await.is_err());
        let mut locked = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM tool_server_credentials FOR UPDATE")
            .fetch_one(&mut *locked)
            .await
            .unwrap();
        assert!(both.reseal(&pool).await.is_err());
        locked.rollback().await.unwrap();

        for identity in [both.clone(), current] {
            let mut config = config();
            config.identity = identity;
            let app = live_app_with(pool.clone(), config).await;
            let owner = call(&app, &admin, Method::GET, &personal, None).await;
            assert_eq!(owner.body["data"]["credentials"], "set");
            for (token, expected) in [(&admin, "missing"), (&viewer, "set")] {
                let read = call(&app, token, Method::GET, &shared, None).await;
                assert_eq!(read.body["data"]["ownCredentials"], expected);
                assert!(!read.body.to_string().contains("viewer-only"));
            }
            let me = call(&app, &viewer, Method::GET, "/api/auth/me", None).await;
            assert_eq!(me.body["data"]["displayName"], "viewer");
            both.reseal(&pool)
                .await
                .expect("completes, then is a no-op");
        }
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn each_user_keeps_their_own_tool_server_credentials(pool: DbPool) {
        let app = live_app(pool).await;
        let admin = register(&app, "admin").await;
        let bob = other_user(&app, &admin, "bob").await;
        let bob_id = id(&app, &bob).await;
        let created = call(
            &app,
            &admin,
            Method::POST,
            "/api/tool-servers",
            Some(json!({
                "name": "Docs",
                "url": "https://mcp.example.com/mcp",
                "bearer": "admin-token",
            })),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
        let server = created.body["data"]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        let shared = call(
            &app,
            &admin,
            Method::PUT,
            &format!("/api/tool-servers/{server}/access"),
            Some(json!({
                "audience": "selected",
                "credentials": "per_user",
                "userIds": [bob_id],
            })),
        )
        .await;
        assert_eq!(shared.status, StatusCode::OK, "{}", shared.body);

        let settings = call(
            &app,
            &admin,
            Method::GET,
            &format!("/api/tool-servers/{server}"),
            None,
        )
        .await;
        assert_eq!(settings.body["data"]["credentials"], "missing");
        assert_eq!(settings.body["data"]["shared"]["credentials"], "per_user");
        let refused = call(
            &app,
            &bob,
            Method::GET,
            &format!("/api/tool-servers/{server}"),
            None,
        )
        .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);

        let own = format!("/api/shared/tool-servers/{server}/credentials");
        let saved = call(
            &app,
            &bob,
            Method::PUT,
            &own,
            Some(json!({ "bearer": "bob-token" })),
        )
        .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
        assert_eq!(saved.body["data"]["ownCredentials"], "set");
        assert!(saved.body["data"].get("url").is_none());
        assert!(!saved.body.to_string().contains("bob-token"));
        let theirs = call(
            &app,
            &admin,
            Method::GET,
            &format!("/api/shared/tool-servers/{server}"),
            None,
        )
        .await;
        assert_eq!(
            theirs.body["data"]["ownCredentials"], "missing",
            "the administrator never gets bob's"
        );
        let listed = call(&app, &bob, Method::GET, "/api/shared/tool-servers", None).await;
        assert_eq!(listed.body["total"], 1);
        let cleared = call(&app, &bob, Method::DELETE, &own, None).await;
        assert_eq!(cleared.status, StatusCode::NO_CONTENT);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn every_administrator_enters_their_own_credentials(pool: DbPool) {
        let app = live_app(pool).await;
        let admin = register(&app, "admin").await;
        let other = other_user(&app, &admin, "other").await;
        let bob = other_user(&app, &admin, "bob").await;
        let other_id = id(&app, &other).await;
        let bob_id = id(&app, &bob).await;
        let promoted = call(
            &app,
            &admin,
            Method::PATCH,
            &format!("/api/admin/users/{other_id}"),
            Some(json!({ "role": "administrator" })),
        )
        .await;
        assert_eq!(promoted.status, StatusCode::OK, "{}", promoted.body);
        // A new role ends the account's sessions: sign in again.
        let other = login(&app, "other").await;
        let created = call(
            &app,
            &admin,
            Method::POST,
            "/api/tool-servers",
            Some(json!({ "name": "Docs", "url": "https://mcp.example.com/mcp", "bearer": "t" })),
        )
        .await;
        let server = created.body["data"]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        let shared = call(
            &app,
            &admin,
            Method::PUT,
            &format!("/api/tool-servers/{server}/access"),
            Some(json!({ "audience": "selected", "credentials": "per_user", "userIds": [bob_id] })),
        )
        .await;
        assert_eq!(shared.status, StatusCode::OK, "{}", shared.body);

        // The other administrator is not granted it, and manages it all the same.
        let saved = call(
            &app,
            &other,
            Method::PUT,
            &format!("/api/shared/tool-servers/{server}/credentials"),
            Some(json!({ "bearer": "other-token" })),
        )
        .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
        assert_eq!(saved.body["data"]["ownCredentials"], "set");
        let bobs = call(
            &app,
            &bob,
            Method::GET,
            &format!("/api/shared/tool-servers/{server}"),
            None,
        )
        .await;
        assert_eq!(bobs.body["data"]["ownCredentials"], "missing");

        // A bearer token for everyone is refused while users enter their own, also with the
        // headers mode in the same request.
        let refused = call(
            &app,
            &other,
            Method::PATCH,
            &format!("/api/tool-servers/{server}"),
            Some(json!({ "authMode": "headers", "credentials": { "bearer": "everyone" } })),
        )
        .await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
        assert_eq!(refused.body["field"], "credentials");
    }
}
