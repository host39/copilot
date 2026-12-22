//! `/api/files/{id}/passages/{part}`: the passage behind a source of an answer
//! (`RetrievalService::passage`).

use axum::extract::{Path, State};
use copilot_contracts::{DetailsResponse, ErrorResponse, PassageResponse};
use copilot_core::{DomainError, FileId};
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::feature_off;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get))
}

#[utoipa::path(
    get,
    path = "/files/{id}/passages/{part}",
    operation_id = "files_passage",
    tag = "files",
    security(("bearerAuth" = [])),
    params(
        ("id" = Uuid, Path, description = "The file's id"),
        ("part" = u32, Path, description = "The passage's place in the file, from 1")
    ),
    responses(
        (status = OK, description = "The passage with its file and page", body = DetailsResponse<PassageResponse>),
        (status = BAD_REQUEST, description = "Not a file's id and a number", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such file, or it has no such passage", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    path: Result<Path<(Uuid, u32)>, axum::extract::rejection::PathRejection>,
) -> Result<axum::Json<DetailsResponse<PassageResponse>>, HttpError> {
    let retrieval = state
        .retrieval
        .as_deref()
        .filter(|_| state.documents.is_some())
        .ok_or_else(|| feature_off("Reading documents"))?;
    let Path((file, part)) = path.map_err(|_| {
        HttpError::Domain(DomainError::validation("The path names no passage.").with_field("part"))
    })?;
    let passage = retrieval.passage(&caller, FileId::new(file), part).await?;
    Ok(axum::Json(DetailsResponse {
        data: PassageResponse {
            file_id: passage.file_id.uuid(),
            name: passage.name,
            part: passage.part,
            page: passage.page,
            heading: passage.heading,
            text: passage.text,
        },
    }))
}
