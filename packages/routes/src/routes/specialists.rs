//! `/api/specialists` and `/api/projects/{id}/specialist`: the user's own assistants, and the
//! projects that chats hand work to (`SpecialistService`). Everything else about a specialist is its project's.

use axum::extract::State;
use axum::http::StatusCode;
use copilot_contracts::{
    DetailsResponse, ErrorResponse, ListResponse, SpecialistRequest, SpecialistResponse,
};
use copilot_core::{NewRole, ProjectId, Specialist, SpecialistService};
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
        .routes(routes!(list))
        .routes(routes!(assign, dismiss))
}

fn service(state: &AppState) -> Result<&SpecialistService, HttpError> {
    state
        .specialists
        .as_deref()
        .ok_or_else(|| feature_off("Specialists"))
}

fn response(specialist: Specialist) -> SpecialistResponse {
    SpecialistResponse {
        project_id: specialist.project_id.uuid(),
        name: specialist.name,
        tier: specialist.tier.to_dto(),
        parent_id: specialist.parent_id.map(ProjectId::uuid),
        purpose: specialist.purpose,
        created_at: specialist.created_at,
        updated_at: specialist.updated_at,
    }
}

#[utoipa::path(
    get,
    path = "/specialists",
    operation_id = "specialists_list",
    tag = "projects",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The caller's specialists, by name", body = ListResponse<SpecialistResponse>),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<SpecialistResponse>>, HttpError> {
    let specialists = service(&state)?.list(&caller).await?;
    let items: Vec<SpecialistResponse> = specialists.into_iter().map(response).collect();
    Ok(axum::Json(ListResponse {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    put,
    path = "/projects/{id}/specialist",
    operation_id = "projects_set_specialist",
    tag = "projects",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The project's id")),
    request_body = SpecialistRequest,
    responses(
        (status = OK, description = "The project's role", body = DetailsResponse<SpecialistResponse>),
        (status = BAD_REQUEST, description = "The role does not fit the caller's other specialists", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such project", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The caller has too many specialists (`SPECIALIST_LIMIT`), or the server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn assign(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<SpecialistRequest>,
) -> Result<axum::Json<DetailsResponse<SpecialistResponse>>, HttpError> {
    let role = NewRole {
        tier: body.tier.to_core(),
        parent_id: body.parent_id.map(ProjectId::new),
        purpose: body.purpose,
    };
    let saved = service(&state)?
        .assign(&caller, ProjectId::new(id), role)
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: response(saved),
    }))
}

#[utoipa::path(
    delete,
    path = "/projects/{id}/specialist",
    operation_id = "projects_delete_specialist",
    tag = "projects",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The project's id")),
    responses(
        (status = NO_CONTENT, description = "A plain project again, and so are the private experts of an agent"),
        (status = NOT_FOUND, description = "The caller has no such specialist", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn dismiss(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    service(&state)?
        .dismiss(&caller, ProjectId::new(id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::json;

    use crate::helpers::testing::{live_app, other_user, register, request, send};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn roles_are_their_owners(pool: DbPool) {
        let app = live_app(pool).await;
        let alice = register(&app, "alice").await;
        let bob = other_user(&app, &alice, "bob").await;
        let call = async |method: Method, path: &str, token: &str, body| {
            send(app.clone(), request(method, path, Some(token), body)).await
        };
        let mut paths = Vec::new();
        let mut ids = Vec::new();
        for name in ["Health", "Meals"] {
            let body = Some(json!({ "name": name }));
            let project = call(Method::POST, "/api/projects", &alice, body).await;
            let id = project.body["data"]["id"].as_str().unwrap().to_owned();
            paths.push(format!("/api/projects/{id}/specialist"));
            ids.push(id);
        }
        let agent = json!({ "tier": "agent", "purpose": "Meals and workouts" });
        let expert = json!({ "tier": "expert", "parentId": ids[0], "purpose": "Food log" });

        let early = call(Method::PUT, &paths[1], &alice, Some(expert.clone())).await;
        assert_eq!(early.status, StatusCode::BAD_REQUEST, "no such agent yet");
        let foreign = call(Method::PUT, &paths[0], &bob, Some(agent.clone())).await;
        assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        for (path, role) in paths.iter().zip([agent, expert]) {
            let saved = call(Method::PUT, path, &alice, Some(role)).await;
            assert_eq!(saved.status, StatusCode::OK);
        }
        let list = call(Method::GET, "/api/specialists", &alice, None).await;
        assert_eq!(list.body["total"], 2);
        assert_eq!(list.body["items"][1]["name"], "Meals");
        assert_eq!(list.body["items"][1]["parentId"], ids[0]);
        let none = call(Method::GET, "/api/specialists", &bob, None).await;
        assert_eq!(none.body["total"], 0);

        let foreign = call(Method::DELETE, &paths[0], &bob, None).await;
        assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        let gone = call(Method::DELETE, &paths[0], &alice, None).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        let list = call(Method::GET, "/api/specialists", &alice, None).await;
        assert_eq!(list.body["total"], 0, "its private expert too");
    }
}
