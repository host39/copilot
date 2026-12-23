//! The OpenAPI document (`/api/doc`) and Swagger UI (`/api/ui`), compiled with the `docs` feature
//! and served only in `local`: the page shares the web app's origin, where the browser keeps the
//! session token.

#[cfg(feature = "docs")]
use axum::Router;
#[cfg(feature = "docs")]
use axum::http::{HeaderValue, header::CONTENT_SECURITY_POLICY};
#[cfg(feature = "docs")]
use axum::{middleware::map_response, response::Response};
use copilot_contracts::ErrorResponse;
use utoipa::OpenApi;
#[cfg(feature = "docs")]
use utoipa::openapi::OpenApi as OpenApiDocument;
#[cfg(feature = "docs")]
use utoipa_swagger_ui::{Config, SwaggerUi};

#[cfg(feature = "docs")]
use crate::config::ServerState;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Copilot API",
        description = "The API of Copilot, a self-hosted chat app: providers, chats, projects, files, tools, and schedules."
    ),
    tags(
        (name = "health", description = "Liveness and readiness checks"),
        (name = "settings", description = "The caller's personal instructions and what the server lets them do"),
        (name = "retention", description = "What the caller wants removed after a time or above a size"),
        (name = "statistics", description = "How fast, costly, and reliable the caller's answers were"),
        (name = "providers", description = "The connections of the providers file (administrators)"),
        (name = "models", description = "Models for the picker"),
        (name = "projects", description = "Projects: instructions, files, default model, tools"),
        (name = "files", description = "Project files and chat attachments"),
        (name = "chats", description = "Chats, messages, turns, and approvals"),
        (name = "search", description = "Search over chat titles and messages"),
        (name = "tool-servers", description = "MCP tool servers"),
        (name = "devices", description = "The desktop app's link for tool servers on the user's computer"),
        (name = "shared", description = "Tool servers other users shared with the caller"),
        (name = "access", description = "Who may use connections and shared tool servers (administrators)"),
        (name = "schedules", description = "Prompts that run at set times"),
        (name = "encryption", description = "End-to-end encrypted accounts, for the Linux and Android apps"),
        (name = "events", description = "The caller's live updates")
    ),
    components(schemas(ErrorResponse))
)]
pub struct ApiDoc;

/// `/api/doc` and `/api/ui`, outside the guard. Swagger UI is compiled in, so the page loads
/// nothing from another host, and `validator_url("none")` keeps it from sending the document's
/// address to one.
#[cfg(feature = "docs")]
pub fn router(openapi: OpenApiDocument) -> Router<ServerState> {
    let swagger = SwaggerUi::new("/api/ui")
        .url("/api/doc", openapi)
        .config(Config::from("/api/doc").validator_url("none"));
    Router::from(swagger).layer(map_response(ui_policy))
}

/// Swagger UI runs its own scripts and styles and calls the API. It sets one inline style, which
/// a browser blocks without `'unsafe-inline'`.
#[cfg(feature = "docs")]
const UI_POLICY: &str = "default-src 'none'; script-src 'self'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; \
    base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

#[cfg(feature = "docs")]
async fn ui_policy(mut response: Response) -> Response {
    let policy = HeaderValue::from_static(UI_POLICY);
    response
        .headers_mut()
        .insert(CONTENT_SECURITY_POLICY, policy);
    response
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use crate::helpers::testing::document;

    #[tokio::test]
    async fn describes_the_api() {
        let doc = document().await;
        assert_eq!(doc["info"]["title"], "Copilot API");
        assert_eq!(
            doc["info"]["version"],
            env!("CARGO_PKG_VERSION"),
            "the release version from the workspace"
        );
        assert_eq!(
            doc["info"]["license"]["name"],
            "PolyForm-Noncommercial-1.0.0"
        );
        assert!(doc["paths"]["/health/ready"].is_object());
        assert!(doc["paths"]["/"].is_null(), "the web bundle owns the root");
        assert!(doc["components"]["schemas"]["ErrorResponse"].is_object());
    }

    #[tokio::test]
    async fn documents_rsauth_and_copilot_routes_under_api() {
        let doc = document().await;
        for path in [
            "/api/auth/setup",
            "/api/auth/opaque/register/finish",
            "/api/auth/opaque/login/finish",
            "/api/admin/users",
            "/api/settings",
            "/api/providers",
            "/api/models",
            "/api/projects/{id}/files",
            "/api/files/{id}/content",
            "/api/chats/{id}/messages/{messageId}/decisions",
            "/api/search",
            "/api/tool-servers/{id}/test",
            "/api/schedules/preview",
            "/api/devices/link",
            "/api/events",
        ] {
            assert!(doc["paths"][path].is_object(), "{path} is documented");
        }
        assert!(doc["components"]["securitySchemes"]["bearerAuth"].is_object());
        assert!(
            doc["components"]["schemas"]["rsauth.SignInResponse"].is_object(),
            "rsauth's schemas join the document"
        );
    }

    #[tokio::test]
    async fn every_copilot_route_requires_the_bearer_token() {
        let doc = document().await;
        let paths = doc["paths"].as_object().expect("paths");
        let mut checked = 0;
        for (path, item) in paths {
            let rsauth = path.starts_with("/api/auth/") || path.starts_with("/api/admin/");
            // The tool server sign-in's callback and client document are public on purpose.
            let public = path.starts_with("/api/oauth/");
            if public {
                for operation in item.as_object().expect("path item").values() {
                    assert!(operation.get("security").is_none(), "{path} is public");
                }
            }
            if !path.starts_with("/api/") || rsauth || public {
                continue;
            }
            for (method, operation) in item.as_object().expect("path item") {
                assert_eq!(
                    operation["security"][0]["bearerAuth"],
                    Value::Array(Vec::new()),
                    "{method} {path} lists bearerAuth"
                );
                checked += 1;
            }
        }
        // The routes of the spec's HTTP API table; adding one is an interface change.
        let optional = if cfg!(feature = "memory") { 6 } else { 0 }
            + if cfg!(feature = "retrieval") { 6 } else { 0 }
            + if cfg!(feature = "rag") { 6 } else { 0 }
            + if cfg!(feature = "specialists") { 3 } else { 0 }
            + if cfg!(feature = "plugins") { 16 } else { 0 };
        assert_eq!(checked, 91 + optional, "every Copilot route of the spec");
    }

    #[tokio::test]
    async fn operation_ids_are_unique() {
        let doc = document().await;
        let mut ids: Vec<&str> = doc["paths"]
            .as_object()
            .expect("paths")
            .values()
            .flat_map(|item| item.as_object().expect("path item").values())
            .map(|operation| operation["operationId"].as_str().expect("an operation id"))
            .collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "duplicate operation ids");
    }

    #[cfg(feature = "docs")]
    #[tokio::test]
    async fn serves_the_document_and_swagger_ui_only_in_local() {
        use axum::http::StatusCode;
        use axum::http::header::CONTENT_SECURITY_POLICY;
        use copilot_core::Environment;

        use crate::helpers::testing::{app_with, config, get};

        for (environment, status) in [
            (Environment::Local, StatusCode::OK),
            (Environment::Development, StatusCode::NOT_FOUND),
            (Environment::Staging, StatusCode::NOT_FOUND),
            (Environment::Production, StatusCode::NOT_FOUND),
        ] {
            let mut config = config();
            config.environment = environment;
            let db = copilot_database::create_pool(&config.db);
            let app = app_with(config, db).await;
            for path in ["/api/doc", "/api/ui/", "/api/ui/swagger-ui-bundle.js"] {
                let response = get(app.clone(), path).await;
                assert_eq!(response.status, status, "{path}");
                if status == StatusCode::OK {
                    let policy = &response.headers[CONTENT_SECURITY_POLICY];
                    assert_eq!(policy, super::UI_POLICY, "{path}");
                }
            }
        }
    }
}
