//! Route modules. Each exposes `router()` with its OpenAPI-documented handlers; mount it here.
//!
//! [`api`] and [`streamed`] have the routes with a person's own data. For the server, [`router`] puts `/health` at the root and everything else under `/api`: rsauth's routes
//! and Copilot's, which [`Identity::api`] puts behind the guard. [`convert`] maps
//! core values to their wire forms, [`path::Id`] reads `{id}`, and [`path::MessageIds`] reads
//! `{id}` and `{messageId}`.

#[cfg(feature = "accounts")]
pub mod access;
pub mod capabilities;
#[cfg(feature = "retrieval")]
pub mod chat_access;
pub mod chats;
pub mod devices;
#[cfg(feature = "accounts")]
pub mod docs;
#[cfg(feature = "rag")]
pub mod embedding;
#[cfg(feature = "accounts")]
pub mod encryption;
pub mod events;
pub mod files;
#[cfg(feature = "accounts")]
pub mod health;
#[cfg(feature = "memory")]
pub mod memories;
pub mod models;
pub mod notes;
#[cfg(feature = "accounts")]
pub mod oauth;
#[cfg(feature = "rag")]
pub mod passages;
pub mod path;
pub mod personas;
#[cfg(feature = "plugins")]
pub mod plugins;
pub mod providers;
#[cfg(feature = "rag")]
pub mod reading;
pub mod retention;
pub mod schedules;
pub mod search;
pub mod settings;
#[cfg(feature = "accounts")]
pub mod shared;
pub mod sse;
pub mod statistics;
pub mod tool_servers;
#[cfg(feature = "accounts")]
pub mod web;

#[cfg(feature = "accounts")]
use axum::middleware::from_fn_with_state;
#[cfg(any(feature = "memory", feature = "retrieval", feature = "plugins"))]
use copilot_core::DomainError;
#[cfg(any(feature = "memory", feature = "retrieval", feature = "plugins"))]
use copilot_middleware::HttpError;
#[cfg(feature = "accounts")]
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;

use crate::config::AppState;
#[cfg(feature = "accounts")]
use crate::config::ServerState;
#[cfg(feature = "accounts")]
use crate::helpers::auth::{Identity, Routes};
#[cfg(feature = "accounts")]
use crate::helpers::gate::plaintext_only;
#[cfg(feature = "accounts")]
use crate::routes::docs::ApiDoc;

/// Every documented route of the server, collected into one router plus the OpenAPI document. The sign-in
/// callback and client document (`oauth`) are public, outside the guard.
#[cfg(feature = "accounts")]
pub fn router(identity: &Identity, state: &ServerState) -> OpenApiRouter<ServerState> {
    let gate = from_fn_with_state(state.gate.clone(), plaintext_only);
    let usual = api()
        .merge(shared::router())
        .with_state(state.app.clone())
        .merge(access::servers())
        .route_layer(gate.clone())
        .merge(encryption::router())
        .merge(access::connections())
        .merge(providers::router().with_state(state.app.clone()));
    let streamed = streamed()
        .with_state(state.app.clone())
        .route_layer(gate)
        .merge(encryption::streamed());
    let routes = Routes {
        usual,
        large: (encryption::large(), encryption::RECORDS_BODY_MAX),
        streamed,
    };
    // utoipa fills `info.license` from the workspace `license` in Cargo.toml.
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .merge(health::router())
        .nest("/api", identity.api(routes).merge(oauth::router()))
}

/// The routes with a person's own data, one module per route family. An encrypted account has
/// none here, so [`plaintext_only`] refuses it.
pub fn api() -> OpenApiRouter<AppState> {
    let api = OpenApiRouter::new()
        .merge(settings::router())
        .merge(retention::router())
        .merge(notes::router())
        .merge(statistics::router())
        .merge(capabilities::router())
        .merge(models::router())
        .merge(personas::router())
        .merge(files::router())
        .merge(chats::router())
        .merge(search::router())
        .merge(tool_servers::router())
        .merge(devices::router())
        .merge(schedules::router())
        .merge(events::router());
    #[cfg(feature = "memory")]
    let api = api.merge(memories::router());
    #[cfg(feature = "retrieval")]
    let api = api.merge(chat_access::router());
    #[cfg(feature = "rag")]
    let api = api
        .merge(passages::router())
        .merge(reading::router())
        .merge(embedding::router());
    #[cfg(feature = "plugins")]
    let api = api.merge(plugins::router());
    api
}

/// Like [`api`], for the routes that read large bodies themselves, and check the session again
/// before they change anything.
pub fn streamed() -> OpenApiRouter<AppState> {
    files::uploads().merge(devices::replies())
}

/// The answer of a route whose feature this server has turned off.
#[cfg(any(feature = "memory", feature = "retrieval", feature = "plugins"))]
fn feature_off(name: &str) -> HttpError {
    HttpError::Domain(DomainError::business_rule(
        format!("{name} is not enabled on this server."),
        "FEATURE_OFF",
    ))
}

#[cfg(all(test, feature = "accounts"))]
mod tests {
    use axum::http::header::WWW_AUTHENTICATE;
    use axum::http::{HeaderMap, Method, StatusCode};
    use copilot_middleware::REQUEST_ID_HEADER;
    use serde_json::Value;

    use crate::helpers::testing::{
        TestResponse, app, document, get, open, register, request, send,
    };

    const ID: &str = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708192";

    /// Every Copilot operation in the OpenAPI document, with ids filled in.
    async fn operations() -> Vec<(Method, String)> {
        let doc = document().await;
        let mut operations = Vec::new();
        for (path, item) in doc["paths"].as_object().expect("paths") {
            let rsauth = path.starts_with("/api/auth/") || path.starts_with("/api/admin/");
            if !path.starts_with("/api/") || rsauth || public(path) {
                continue;
            }
            let uri = filled(path);
            for method in item.as_object().expect("path item").keys() {
                let method = method.to_uppercase().parse().expect("an HTTP method");
                operations.push((method, uri.clone()));
            }
        }
        assert!(operations.len() > 50, "the document lists the routes");
        operations
    }

    /// A documented path with every id filled in.
    fn filled(path: &str) -> String {
        ["{id}", "{messageId}", "{memoryId}", "{pluginId}"]
            .iter()
            .fold(path.to_owned(), |path, id| path.replace(id, ID))
    }

    /// The public sign-in routes, outside the guard.
    fn public(path: &str) -> bool {
        path.starts_with("/api/oauth/")
    }

    #[tokio::test]
    async fn the_public_routes_are_only_the_sign_in_ends() {
        let doc = document().await;
        let public: Vec<&String> = doc["paths"]
            .as_object()
            .expect("paths")
            .keys()
            .filter(|path| public(path))
            .collect();
        assert_eq!(
            public,
            [
                "/api/oauth/callback",
                "/api/oauth/callback/{tag}",
                "/api/oauth/client"
            ]
        );
    }

    #[tokio::test]
    async fn the_guard_answers_every_copilot_route_without_a_token() {
        let app = app().await;
        for (method, uri) in operations().await {
            let response = send(app.clone(), request(method.clone(), &uri, None, None)).await;
            assert_eq!(response.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
            assert_eq!(response.body["code"], "UNAUTHORIZED", "{method} {uri}");
            assert_eq!(response.headers[WWW_AUTHENTICATE], "Bearer");
        }
    }

    #[tokio::test]
    async fn the_guard_refuses_an_unknown_token() {
        let response = send(
            app().await,
            request(Method::GET, "/api/settings", Some("not-a-session"), None),
        )
        .await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
    }

    /// Every operation written so far.
    const WRITTEN: &[(&str, &str)] = &[
        ("GET", "/api/settings"),
        ("PATCH", "/api/settings"),
        ("GET", "/api/retention"),
        ("PUT", "/api/retention"),
        ("POST", "/api/retention/preview"),
        ("GET", "/api/statistics"),
        ("GET", "/api/capabilities"),
        ("GET", "/api/providers"),
        ("GET", "/api/models"),
        ("GET", "/api/personas"),
        ("POST", "/api/personas"),
        ("GET", "/api/personas/{id}"),
        ("GET", "/api/personas/{id}/thread"),
        ("PATCH", "/api/personas/{id}"),
        ("DELETE", "/api/personas/{id}"),
        ("POST", "/api/personas/{id}/files"),
        ("GET", "/api/personas/{id}/files"),
        ("POST", "/api/chats/{id}/files"),
        ("PATCH", "/api/files/{id}"),
        ("DELETE", "/api/files/{id}"),
        ("POST", "/api/files/{id}/move"),
        ("GET", "/api/files/{id}/content"),
        ("GET", "/api/chats"),
        ("POST", "/api/chats"),
        ("GET", "/api/chats/{id}"),
        ("PATCH", "/api/chats/{id}"),
        ("DELETE", "/api/chats/{id}"),
        ("POST", "/api/chats/{id}/fork"),
        ("POST", "/api/chats/{id}/compact"),
        ("GET", "/api/chats/{id}/summary"),
        ("DELETE", "/api/chats/{id}/summary"),
        ("POST", "/api/chats/{id}/read"),
        ("POST", "/api/chats/{id}/close"),
        ("POST", "/api/chats/{id}/reopen"),
        ("GET", "/api/chats/{id}/messages"),
        ("POST", "/api/chats/{id}/messages"),
        ("POST", "/api/chats/{id}/regenerate"),
        ("POST", "/api/chats/{id}/retry"),
        ("POST", "/api/chats/{id}/messages/{messageId}/decisions"),
        ("GET", "/api/chats/{id}/stream"),
        ("POST", "/api/chats/{id}/stop"),
        ("POST", "/api/chats/{id}/save-instructions"),
        ("GET", "/api/search"),
        ("GET", "/api/tool-servers"),
        ("POST", "/api/tool-servers"),
        ("GET", "/api/tool-servers/{id}"),
        ("PATCH", "/api/tool-servers/{id}"),
        ("DELETE", "/api/tool-servers/{id}"),
        ("POST", "/api/tool-servers/{id}/test"),
        ("POST", "/api/tool-servers/{id}/review"),
        ("POST", "/api/tool-servers/{id}/oauth/start"),
        ("POST", "/api/tool-servers/{id}/oauth/confirm"),
        ("DELETE", "/api/tool-servers/{id}/oauth"),
        ("GET", "/api/devices/link"),
        ("POST", "/api/devices/links/{id}/replies"),
        ("GET", "/api/shared/tool-servers"),
        ("GET", "/api/shared/tool-servers/{id}"),
        ("PUT", "/api/shared/tool-servers/{id}/credentials"),
        ("DELETE", "/api/shared/tool-servers/{id}/credentials"),
        ("POST", "/api/shared/tool-servers/{id}/oauth/start"),
        ("POST", "/api/shared/tool-servers/{id}/oauth/confirm"),
        ("DELETE", "/api/shared/tool-servers/{id}/oauth"),
        ("GET", "/api/providers/{id}/access"),
        ("PUT", "/api/providers/{id}/access"),
        ("GET", "/api/tool-servers/{id}/access"),
        ("PUT", "/api/tool-servers/{id}/access"),
        ("GET", "/api/users/{id}/access"),
        ("PUT", "/api/users/{id}/access"),
        ("GET", "/api/schedules"),
        ("POST", "/api/schedules"),
        ("GET", "/api/schedules/{id}"),
        ("PATCH", "/api/schedules/{id}"),
        ("DELETE", "/api/schedules/{id}"),
        ("POST", "/api/schedules/{id}/run"),
        ("POST", "/api/schedules/preview"),
        ("GET", "/api/events"),
        ("GET", "/api/encryption"),
        ("GET", "/api/encryption/records"),
        ("POST", "/api/encryption/records"),
        ("GET", "/api/encryption/files/{id}"),
        ("PUT", "/api/encryption/files/{id}"),
        ("DELETE", "/api/encryption/files/{id}"),
        ("GET", "/api/encryption/seal"),
        ("POST", "/api/encryption/seal"),
        ("DELETE", "/api/encryption/seal"),
        ("POST", "/api/encryption/seal/finish"),
        ("GET", "/api/encryption/plain"),
        ("GET", "/api/encryption/plain/files/{id}"),
        ("POST", "/api/encryption/open"),
        ("DELETE", "/api/encryption/open"),
        ("POST", "/api/encryption/open/records"),
        ("PUT", "/api/encryption/open/files/{id}"),
        ("POST", "/api/encryption/open/finish"),
        ("GET", "/api/encryption/disable"),
        ("POST", "/api/encryption/disable"),
        ("GET", "/api/notes"),
        ("PATCH", "/api/notes/{id}"),
        ("DELETE", "/api/notes/{id}"),
        #[cfg(feature = "memory")]
        ("GET", "/api/memories"),
        #[cfg(feature = "memory")]
        ("POST", "/api/memories"),
        #[cfg(feature = "memory")]
        ("PATCH", "/api/memories/{id}"),
        #[cfg(feature = "memory")]
        ("DELETE", "/api/memories/{id}"),
        #[cfg(feature = "memory")]
        ("GET", "/api/chats/{id}/memories"),
        #[cfg(feature = "memory")]
        ("PUT", "/api/chats/{id}/memories/{memoryId}"),
        #[cfg(feature = "retrieval")]
        ("GET", "/api/chats/{id}/access"),
        #[cfg(feature = "retrieval")]
        ("PUT", "/api/chats/{id}/access"),
        #[cfg(feature = "retrieval")]
        ("DELETE", "/api/chats/{id}/access"),
        #[cfg(feature = "retrieval")]
        ("GET", "/api/personas/{id}/access"),
        #[cfg(feature = "retrieval")]
        ("PUT", "/api/personas/{id}/access"),
        #[cfg(feature = "retrieval")]
        ("DELETE", "/api/personas/{id}/access"),
        #[cfg(feature = "rag")]
        ("GET", "/api/files/{id}/passages/{part}"),
        #[cfg(feature = "rag")]
        ("GET", "/api/files/{id}/reading"),
        #[cfg(feature = "rag")]
        ("POST", "/api/files/{id}/reading"),
        #[cfg(feature = "rag")]
        ("POST", "/api/files/{id}/scan"),
        #[cfg(feature = "rag")]
        ("GET", "/api/embedding"),
        #[cfg(feature = "rag")]
        ("POST", "/api/embedding/confirm"),
        #[cfg(feature = "plugins")]
        ("GET", "/api/plugin-sources"),
        #[cfg(feature = "plugins")]
        ("POST", "/api/plugin-sources"),
        #[cfg(feature = "plugins")]
        ("PATCH", "/api/plugin-sources/{id}"),
        #[cfg(feature = "plugins")]
        ("DELETE", "/api/plugin-sources/{id}"),
        #[cfg(feature = "plugins")]
        ("POST", "/api/plugin-sources/{id}/refresh"),
        #[cfg(feature = "plugins")]
        ("POST", "/api/plugins/review"),
        #[cfg(feature = "plugins")]
        ("GET", "/api/plugins"),
        #[cfg(feature = "plugins")]
        ("POST", "/api/plugins"),
        #[cfg(feature = "plugins")]
        ("GET", "/api/plugins/{id}"),
        #[cfg(feature = "plugins")]
        ("PATCH", "/api/plugins/{id}"),
        #[cfg(feature = "plugins")]
        ("DELETE", "/api/plugins/{id}"),
        #[cfg(feature = "plugins")]
        ("GET", "/api/plugins/{id}/module"),
        #[cfg(feature = "plugins")]
        ("GET", "/api/plugins/{id}/upgrade"),
        #[cfg(feature = "plugins")]
        ("POST", "/api/plugins/{id}/upgrade"),
        #[cfg(feature = "plugins")]
        ("GET", "/api/personas/{id}/plugins"),
        #[cfg(feature = "plugins")]
        ("PUT", "/api/personas/{id}/plugins/{pluginId}"),
    ];

    fn written(method: &Method, uri: &str) -> bool {
        WRITTEN
            .iter()
            .any(|(written, path)| method.as_str() == *written && uri == filled(path))
    }

    #[tokio::test]
    async fn signed_in_callers_reach_the_handlers() {
        let app = app().await;
        let token = register(&app, "alice").await;
        let mut reached = 0;
        for (method, uri) in operations().await {
            // An event stream that opens is written; it is not read to its end.
            let response = match open(
                app.clone(),
                request(method.clone(), &uri, Some(&token), None),
            )
            .await
            {
                Ok(_) => Box::new(TestResponse {
                    status: StatusCode::OK,
                    headers: HeaderMap::new(),
                    body: Value::Null,
                }),
                Err(response) => response,
            };
            assert_ne!(response.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
            assert_ne!(
                response.status,
                StatusCode::NOT_IMPLEMENTED,
                "{method} {uri}"
            );
            assert!(written(&method, &uri), "{method} {uri} is listed");
            reached += 1;
        }
        assert_eq!(
            reached,
            WRITTEN.len(),
            "every written operation is documented"
        );
    }

    #[tokio::test]
    async fn malformed_ids_are_validation_errors() {
        let app = app().await;
        let token = register(&app, "alice").await;
        let response = send(
            app,
            request(Method::GET, "/api/chats/not-a-uuid", Some(&token), None),
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
        assert_eq!(response.body["code"], "VALIDATION_ERROR");
        assert_eq!(response.body["field"], "id");
    }

    #[tokio::test]
    async fn rsauth_routes_are_mounted_under_api() {
        let app = app().await;
        let setup = get(app.clone(), "/api/auth/setup").await;
        assert_eq!(setup.status, StatusCode::OK, "public");
        assert_eq!(setup.body["data"]["needsSetup"], true);

        let token = register(&app, "alice").await;
        let me = send(
            app.clone(),
            request(Method::GET, "/api/auth/me", Some(&token), None),
        )
        .await;
        assert_eq!(me.status, StatusCode::OK);
        assert_eq!(me.body["data"]["username"], "alice");
        assert_eq!(
            me.body["data"]["role"], "administrator",
            "the first account"
        );

        let anonymous = get(app, "/api/admin/users").await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn rsauth_errors_echo_the_generated_request_id() {
        let response = get(app().await, "/api/settings").await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
        let header = response.headers[REQUEST_ID_HEADER].to_str().expect("ascii");
        assert_eq!(response.body["requestId"], Value::from(header));
    }

    #[tokio::test]
    async fn unknown_api_paths_are_not_found() {
        let response = get(app().await, "/api/does-not-exist").await;
        assert_eq!(response.status, StatusCode::NOT_FOUND);
        assert_eq!(response.body["code"], "NOT_FOUND");
    }
}
