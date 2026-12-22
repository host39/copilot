//! `/api/providers`: the connections of the providers file, for administrators
//! (`ProviderService`). Their keys and header values never come out.

use axum::extract::State;
use copilot_contracts::{
    ErrorResponse, ListResponse, ProviderModel, ProviderResponse, ProviderStatus,
};
use copilot_core::ProviderDetails;
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::wire::convert::ToDto;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list))
}

pub fn response(details: ProviderDetails) -> ProviderResponse {
    let ProviderDetails {
        provider,
        status,
        models,
    } = details;
    ProviderResponse {
        id: provider.id().uuid(),
        key: provider.key().to_owned(),
        name: provider.name().to_owned(),
        kind: provider.kind().to_dto(),
        preset: provider.preset().to_dto(),
        api: provider.api().map(ToDto::to_dto),
        base_url: provider.base_url().as_str().to_owned(),
        has_api_key: provider.has_key(),
        header_names: provider.header_names(),
        tags: provider.tags().to_vec(),
        audience: provider.audience().to_dto(),
        status: status.map(|status| ProviderStatus {
            checked_at: status.checked_at,
            error: status.error,
        }),
        models: models
            .iter()
            .map(|model| ProviderModel {
                id: model.id().uuid(),
                remote_id: model.remote_id().to_owned(),
                display_name: model.display_name().to_owned(),
                available: model.available(),
            })
            .collect(),
    }
}

#[utoipa::path(
    get,
    path = "/providers",
    operation_id = "providers_list",
    tag = "providers",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The connections, in the providers file's order, with how the last read of each model list went", body = ListResponse<ProviderResponse>),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<ProviderResponse>>, HttpError> {
    let items: Vec<ProviderResponse> = state
        .providers
        .list(&caller)
        .await?
        .into_iter()
        .map(response)
        .collect();
    Ok(axum::Json(ListResponse {
        total: items.len() as u64,
        items,
    }))
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::{Method, StatusCode};
    use copilot_core::{Audience, ModelRule, NewProvider, Preset};
    use copilot_database::DbPool;
    use serde_json::{Value, json};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::helpers::testing::{
        TestResponse, config_with, live_app, live_app_with, mock, other_user, register, request,
        send,
    };

    async fn get(app: &Router, token: &str, uri: &str) -> TestResponse {
        send(app.clone(), request(Method::GET, uri, Some(token), None)).await
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn administrators_see_every_connection_and_never_its_secrets(pool: DbPool) {
        let server = MockServer::start().await;
        // A gateway behind Cloudflare Access: nothing answers without the Access header.
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("cf-access-client-secret", "TOPSECRET"))
            .and(header("authorization", "Bearer sk-hidden"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{ "id": "gateway-1", "object": "model" }],
            })))
            .mount(&server)
            .await;
        let gateway = NewProvider {
            api_key: Some("sk-hidden".to_owned()),
            headers: [("CF-Access-Client-Secret".to_owned(), "TOPSECRET".to_owned())].into(),
            ..mock(&format!("{}/v1", server.uri()))
        };
        let broken = NewProvider {
            base_url: Some(format!("{}/nothing", server.uri())),
            audience: Audience::Selected,
            models: vec![ModelRule::new("claude-example")],
            ..NewProvider::new("claude", Preset::Anthropic)
        };
        let app = live_app_with(pool, config_with(vec![gateway, broken])).await;
        let admin = register(&app, "admin").await;

        let listed = get(&app, &admin, "/api/providers").await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
        assert_eq!(listed.body["total"], 2);
        let text = listed.body.to_string();
        assert!(!text.contains("TOPSECRET") && !text.contains("sk-hidden"));
        let [gateway, broken] = [&listed.body["items"][0], &listed.body["items"][1]];
        assert_eq!(gateway["key"], "mock");
        assert_eq!(gateway["hasApiKey"], true);
        assert_eq!(gateway["headerNames"], json!(["CF-Access-Client-Secret"]));
        assert_eq!(gateway["api"], "chat_completions");
        assert_eq!(gateway["status"]["error"], Value::Null);
        assert_eq!(gateway["models"][0]["remoteId"], "gateway-1");
        assert_eq!(broken["api"], Value::Null);
        assert_eq!(broken["hasApiKey"], false);
        assert_eq!(broken["audience"], "selected");
        assert!(broken["status"]["error"].is_string(), "{broken}");
        assert_eq!(
            broken["models"][0]["remoteId"], "claude-example",
            "the file's models are offered while the list cannot be read"
        );

        let bob = other_user(&app, &admin, "bob").await;
        let refused = get(&app, &bob, "/api/providers").await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
        let models = get(&app, &bob, "/api/models").await;
        assert_eq!(models.body["total"], 1, "the connection for everyone");
        assert_eq!(models.body["items"][0]["remoteId"], "gateway-1");
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn without_a_connection_there_is_no_ai(pool: DbPool) {
        let app = live_app(pool).await;
        let admin = register(&app, "admin").await;
        let capabilities = get(&app, &admin, "/api/capabilities").await;
        assert_eq!(capabilities.body["data"]["ai"], false);
        assert_eq!(get(&app, &admin, "/api/providers").await.body["total"], 0);
        assert_eq!(get(&app, &admin, "/api/models").await.body["total"], 0);
    }
}
