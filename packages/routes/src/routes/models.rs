//! `/api/models`: the model picker (`ModelService`).

use axum::extract::State;
use copilot_contracts::{ListResponse, ModelResponse};
use copilot_core::ModelView;
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::wire::convert::ToDto;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list))
}

fn response(view: &ModelView) -> ModelResponse {
    let model = &view.model;
    ModelResponse {
        id: model.id().uuid(),
        provider_id: model.provider_id().uuid(),
        provider_name: view.provider_name.clone(),
        kind: view.kind.to_dto(),
        preset: view.preset.to_dto(),
        remote_id: model.remote_id().to_owned(),
        display_name: model.display_name().to_owned(),
        context_window: model.context_window(),
        max_output_tokens: model.max_output_tokens(),
        capabilities: view.capabilities.to_dto(),
        reasoning_off_with_tools: view.reasoning_off_with_tools,
        is_default: view.is_default,
    }
}

#[utoipa::path(
    get,
    path = "/models",
    operation_id = "models_list",
    tag = "models",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The models the caller may use, by connection and name; none while no connection is configured", body = ListResponse<ModelResponse>)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<ListResponse<ModelResponse>>, HttpError> {
    let views = state.models.list(&caller).await?;
    Ok(axum::Json(ListResponse {
        total: views.len() as u64,
        items: views.iter().map(response).collect(),
    }))
}
