//! `/api/files/{id}/reading`: how far reading a document has come, and reading it again, and
//! `/api/files/{id}/scan`: reading its scanned pages (`DocumentService`).

use axum::extract::State;
use copilot_contracts::{DetailsResponse, ErrorResponse, FileResponse};
use copilot_core::{DocumentService, FileId};
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::path::Id;
use crate::routes::{feature_off, files};

type Answer = Result<axum::Json<DetailsResponse<FileResponse>>, HttpError>;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get, retry))
        .routes(routes!(scan))
}

fn service(state: &AppState) -> Result<&DocumentService, HttpError> {
    let documents = state.documents.as_deref();
    let documents = documents.ok_or_else(|| feature_off("Reading documents"))?;
    Ok(documents.service())
}

#[utoipa::path(
    get,
    path = "/files/{id}/reading",
    operation_id = "files_reading",
    tag = "files",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    responses(
        (status = OK, description = "The file with how far reading it has come", body = DetailsResponse<FileResponse>),
        (status = NOT_FOUND, description = "The caller has no such file", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn get(State(state): State<AppState>, Caller(caller): Caller, Id(id): Id) -> Answer {
    let file = service(&state)?.get(&caller, FileId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: files::response(&state, &file),
    }))
}

#[utoipa::path(
    post,
    path = "/files/{id}/reading",
    operation_id = "files_read_again",
    tag = "files",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    responses(
        (status = OK, description = "The file: one that could not be read waits to be read again, any other is as it was", body = DetailsResponse<FileResponse>),
        (status = NOT_FOUND, description = "The caller has no such file", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn retry(State(state): State<AppState>, Caller(caller): Caller, Id(id): Id) -> Answer {
    let file = service(&state)?.retry(&caller, FileId::new(id)).await?;
    state.files_changed();
    Ok(axum::Json(DetailsResponse {
        data: files::response(&state, &file),
    }))
}

#[utoipa::path(
    post,
    path = "/files/{id}/scan",
    operation_id = "files_scan",
    tag = "files",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The file's id")),
    responses(
        (status = OK, description = "The file: its scanned pages are read from now on, however many there are", body = DetailsResponse<FileResponse>),
        (status = BAD_REQUEST, description = "The server has no model that reads scanned pages", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such file", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The server has the feature turned off (`FEATURE_OFF`)", body = ErrorResponse)
    )
)]
pub async fn scan(State(state): State<AppState>, Caller(caller): Caller, Id(id): Id) -> Answer {
    let file = service(&state)?.scan(&caller, FileId::new(id)).await?;
    state.files_changed();
    Ok(axum::Json(DetailsResponse {
        data: files::response(&state, &file),
    }))
}
