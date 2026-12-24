//! `/api/settings`: the caller's personal settings (`SettingsService`). A user without a row
//! reads empty instructions; the first `PATCH` writes the row.

use axum::extract::State;
use copilot_contracts::{DetailsResponse, ErrorResponse, SettingsResponse, UpdateSettingsRequest};
use copilot_core::{SettingsUpdate, UserSettings};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get, update))
}

fn response(settings: &UserSettings) -> DetailsResponse<SettingsResponse> {
    let switches = settings.switches();
    DetailsResponse {
        data: SettingsResponse {
            instructions: settings.instructions().to_owned(),
            message_tokens: settings.message_tokens(),
            memories: switches.memories,
            propose_memories: switches.propose_memories,
            search: switches.search,
            documents: switches.documents,
            specialists: switches.specialists,
            plugins: switches.plugins,
            statistics: switches.statistics,
        },
    }
}

#[utoipa::path(
    get,
    path = "/settings",
    operation_id = "settings_get",
    tag = "settings",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's settings", body = DetailsResponse<SettingsResponse>)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<DetailsResponse<SettingsResponse>>, HttpError> {
    let settings = state.settings.get(&caller).await?;
    Ok(axum::Json(response(&settings)))
}

#[utoipa::path(
    patch,
    path = "/settings",
    operation_id = "settings_update",
    tag = "settings",
    security(("bearerAuth" = [])),
    request_body = UpdateSettingsRequest,
    responses(
        (status = OK, description = "The saved settings", body = DetailsResponse<SettingsResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<UpdateSettingsRequest>,
) -> Result<axum::Json<DetailsResponse<SettingsResponse>>, HttpError> {
    let changes = SettingsUpdate {
        instructions: body.instructions,
        message_tokens: body.message_tokens,
        memories: body.memories,
        propose_memories: body.propose_memories,
        search: body.search,
        documents: body.documents,
        specialists: body.specialists,
        plugins: body.plugins,
        statistics: body.statistics,
    };
    let settings = state.settings.update(&caller, changes).await?;
    if settings.switches().documents {
        state.texts_changed();
    }
    Ok(axum::Json(response(&settings)))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::json;

    use crate::helpers::testing::{live_app, other_user, register, request, send};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn each_user_reads_and_saves_their_own_instructions(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;

        let empty = send(
            app.clone(),
            request(Method::GET, "/api/settings", Some(&alice), None),
        )
        .await;
        assert_eq!(empty.status, StatusCode::OK);
        assert_eq!(
            empty.body["data"],
            json!({
                "instructions": "",
                "messageTokens": 50_000,
                "memories": true,
                "proposeMemories": false,
                "search": false,
                "documents": false,
                "specialists": false,
                "plugins": true,
                "statistics": false,
            })
        );

        let saved = send(
            app.clone(),
            request(
                Method::PATCH,
                "/api/settings",
                Some(&alice),
                Some(json!({
                    "instructions": "  Answer in French.  ",
                    "messageTokens": 100_000,
                    "memories": false,
                    "proposeMemories": true,
                    "search": true,
                    "documents": false,
                    "specialists": true,
                    "plugins": true,
                    "statistics": true,
                })),
            ),
        )
        .await;
        assert_eq!(saved.status, StatusCode::OK);
        assert_eq!(saved.body["data"]["instructions"], "Answer in French.");

        let unchanged = send(
            app.clone(),
            request(
                Method::PATCH,
                "/api/settings",
                Some(&alice),
                Some(json!({})),
            ),
        )
        .await;
        assert_eq!(
            unchanged.status,
            StatusCode::OK,
            "an empty patch keeps them"
        );
        assert_eq!(unchanged.body["data"]["instructions"], "Answer in French.");

        let read = send(
            app.clone(),
            request(Method::GET, "/api/settings", Some(&alice), None),
        )
        .await;
        assert_eq!(
            read.body["data"],
            json!({
                "instructions": "Answer in French.",
                "messageTokens": 100_000,
                "memories": false,
                "proposeMemories": true,
                "search": true,
                "documents": false,
                "specialists": true,
                "plugins": true,
                "statistics": true,
            })
        );

        let other = send(
            app.clone(),
            request(Method::GET, "/api/settings", Some(&bob), None),
        )
        .await;
        assert_eq!(other.status, StatusCode::OK);
        assert_eq!(
            other.body["data"]["instructions"], "",
            "another user never reads them"
        );
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_body_that_is_not_settings_is_a_validation_error(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let response = send(
            app,
            request(
                Method::PATCH,
                "/api/settings",
                Some(&alice),
                Some(json!({ "instructions": 42 })),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
        assert_eq!(response.body["code"], "VALIDATION_ERROR");
    }
}
