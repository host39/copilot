//! `/api/embedding`: the model that searches documents by meaning, for administrators
//! (`Embeddings`).

use axum::extract::State;
use copilot_contracts::{DetailsResponse, EmbeddingResponse, ErrorResponse};
use copilot_core::{DomainError, EmbeddingStatus, Embeddings};
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::feature_off;

type Answer = Result<axum::Json<DetailsResponse<EmbeddingResponse>>, HttpError>;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get))
        .routes(routes!(confirm))
}

fn embeddings(state: &AppState) -> Result<&Embeddings, HttpError> {
    let documents = state.documents.as_deref();
    let documents = documents.ok_or_else(|| feature_off("Reading documents"))?;
    documents
        .embeddings()
        .ok_or_else(|| HttpError::Domain(DomainError::not_found("Embedding model", "[embedding]")))
}

fn response(status: EmbeddingStatus) -> axum::Json<DetailsResponse<EmbeddingResponse>> {
    axum::Json(DetailsResponse {
        data: EmbeddingResponse {
            service: status.service,
            model: status.model,
            dimensions: status.dimensions,
            confirmed: status.confirmed,
            files: status.work.files,
            tokens: status.work.tokens,
            cost: status.cost,
            error: status.error,
        },
    })
}

#[utoipa::path(
    get,
    path = "/embedding",
    operation_id = "embedding_get",
    tag = "providers",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The embedding model and the work that is left for it", body = DetailsResponse<EmbeddingResponse>),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "The providers file has no `[embedding]`", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn get(State(state): State<AppState>, Caller(caller): Caller) -> Answer {
    Ok(response(embeddings(&state)?.status(&caller).await?))
}

#[utoipa::path(
    post,
    path = "/embedding/confirm",
    operation_id = "embedding_confirm",
    tag = "providers",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "The texts are sent to this model from now on, and the vectors of the model before it are deleted", body = DetailsResponse<EmbeddingResponse>),
        (status = FORBIDDEN, description = "The caller is not an administrator", body = ErrorResponse),
        (status = NOT_FOUND, description = "The providers file has no `[embedding]`", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn confirm(State(state): State<AppState>, Caller(caller): Caller) -> Answer {
    let status = embeddings(&state)?.confirm(&caller).await?;
    state.files_changed();
    Ok(response(status))
}
