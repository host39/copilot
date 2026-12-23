//! `/api/retention`: which old chats and messages the caller wants removed (`RetentionService`).

use axum::extract::State;
use copilot_contracts::{
    DetailsResponse, ErrorResponse, RetentionPreviewResponse, RetentionResponse, RetentionRules,
    RetentionRun,
};
use copilot_core::Retention;
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get, update))
        .routes(routes!(preview))
}

fn response(retention: &Retention) -> DetailsResponse<RetentionResponse> {
    let Retention { rules, removed, .. } = retention;
    DetailsResponse {
        data: RetentionResponse {
            rules: RetentionRules {
                chat_days: rules.chat_days,
                message_days: rules.message_days,
                limit_mb: rules.limit_mb,
            },
            starts_at: retention.starts_at,
            last_run: retention.ran_at.map(|at| RetentionRun {
                at,
                chats: removed.chats,
                messages: removed.messages,
            }),
        },
    }
}

fn rules(body: RetentionRules) -> copilot_core::RetentionRules {
    copilot_core::RetentionRules {
        chat_days: body.chat_days,
        message_days: body.message_days,
        limit_mb: body.limit_mb,
    }
}

#[utoipa::path(
    get,
    path = "/retention",
    operation_id = "retention_get",
    tag = "retention",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's rules and what their last run removed", body = DetailsResponse<RetentionResponse>)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<DetailsResponse<RetentionResponse>>, HttpError> {
    let retention = state.retention.get(&caller).await?;
    Ok(axum::Json(response(&retention)))
}

#[utoipa::path(
    put,
    path = "/retention",
    operation_id = "retention_update",
    tag = "retention",
    security(("bearerAuth" = [])),
    request_body = RetentionRules,
    responses(
        (status = OK, description = "The saved rules. Stricter ones remove nothing for a week", body = DetailsResponse<RetentionResponse>),
        (status = BAD_REQUEST, description = "A number is out of range", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<RetentionRules>,
) -> Result<axum::Json<DetailsResponse<RetentionResponse>>, HttpError> {
    let retention = state.retention.set_rules(&caller, rules(body)).await?;
    Ok(axum::Json(response(&retention)))
}

#[utoipa::path(
    post,
    path = "/retention/preview",
    operation_id = "retention_preview",
    tag = "retention",
    security(("bearerAuth" = [])),
    request_body = RetentionRules,
    responses(
        (status = OK, description = "What these rules would remove now, and what all chats take", body = DetailsResponse<RetentionPreviewResponse>),
        (status = BAD_REQUEST, description = "A number is out of range", body = ErrorResponse)
    )
)]
pub async fn preview(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<RetentionRules>,
) -> Result<axum::Json<DetailsResponse<RetentionPreviewResponse>>, HttpError> {
    let preview = state.retention.preview(&caller, rules(body)).await?;
    Ok(axum::Json(DetailsResponse {
        data: RetentionPreviewResponse {
            chats: preview.removed.chats,
            messages: preview.removed.messages,
            used_bytes: preview.used_bytes,
        },
    }))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::{Value, json};

    use crate::helpers::testing::{live_app, other_user, register, request, send};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn each_user_sets_their_own_rules_and_nothing_is_removed_until_then(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let call = async |token: &str, method, path: &str, body| {
            let uri = format!("/api/retention{path}");
            send(app.clone(), request(method, &uri, Some(token), body)).await
        };
        let off = json!({
            "rules": { "chatDays": null, "messageDays": null, "limitMb": null },
            "startsAt": null,
            "lastRun": null,
        });

        let empty = call(&alice, Method::GET, "", None).await;
        assert_eq!(empty.status, StatusCode::OK);
        assert_eq!(empty.body["data"], off);

        let rules = json!({ "chatDays": 90, "messageDays": null, "limitMb": 500 });
        let preview = call(&alice, Method::POST, "/preview", Some(rules.clone())).await;
        let nothing = json!({ "chats": 0, "messages": 0, "usedBytes": 0 });
        assert_eq!(preview.body["data"], nothing);

        let saved = call(&alice, Method::PUT, "", Some(rules.clone())).await;
        assert_eq!(saved.status, StatusCode::OK);
        assert_eq!(saved.body["data"]["rules"], rules);
        assert_ne!(saved.body["data"]["startsAt"], Value::Null);
        let read = call(&alice, Method::GET, "", None).await;
        assert_eq!(read.body["data"], saved.body["data"]);

        let wrong = json!({ "chatDays": 1, "messageDays": null, "limitMb": null });
        let refused = call(&alice, Method::PUT, "", Some(wrong)).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        assert_eq!(refused.body["field"], "chatDays");

        let other = call(&bob, Method::GET, "", None).await;
        assert_eq!(other.body["data"], off);
    }
}
