//! `/api/notes` (`NoteService`), the caller's only.

use axum::extract::State;
use axum::http::StatusCode;
use copilot_contracts::{
    DetailsResponse, ErrorResponse, NoteListQuery, NoteResponse, PageResponse, UpdateNoteRequest,
};
use copilot_core::{ChatId, DomainError, NoteEntry, NoteId, NoteQuery, PersonaId};
use copilot_middleware::{HttpError, JsonBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;
use crate::routes::path::{Id, Params};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(update, delete))
}

fn response(entry: NoteEntry) -> NoteResponse {
    let NoteEntry {
        note,
        chat_title,
        persona_id,
        chat_ended,
    } = entry;
    NoteResponse {
        id: note.id.uuid(),
        chat_id: note.chat_id.uuid(),
        chat_title,
        persona_id: persona_id.uuid(),
        chat_ended,
        starts_at: note.starts_at,
        ends_at: note.ends_at,
        content: note.content,
        created_at: note.created_at,
        corrected_at: note.corrected_at,
    }
}

#[utoipa::path(
    get,
    path = "/notes",
    operation_id = "notes_list",
    tag = "notes",
    security(("bearerAuth" = [])),
    params(NoteListQuery),
    responses(
        (status = OK, description = "One page of the caller's notes, newest first", body = PageResponse<NoteResponse>),
        (status = BAD_REQUEST, description = "A query parameter or the cursor is not valid", body = ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Params(query): Params<NoteListQuery>,
) -> Result<axum::Json<PageResponse<NoteResponse>>, HttpError> {
    let before = query.cursor.map(|cursor| {
        let cursor = cursor.parse::<NoteId>();
        cursor.map_err(|_| DomainError::validation("The cursor is not valid.").with_field("cursor"))
    });
    let query = NoteQuery {
        persona: query.persona_id.map(PersonaId::new),
        chat: query.chat_id.map(ChatId::new),
        text: query.q,
        before: before.transpose()?,
    };
    let (notes, next) = state.notes.list(&caller, &query).await?;
    Ok(axum::Json(PageResponse {
        items: notes.into_iter().map(response).collect(),
        next: next.map(|id| id.to_string()),
    }))
}

#[utoipa::path(
    patch,
    path = "/notes/{id}",
    operation_id = "notes_update",
    tag = "notes",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The note's id")),
    request_body = UpdateNoteRequest,
    responses(
        (status = OK, description = "The corrected note. The chat's summary follows when it is next written", body = DetailsResponse<NoteResponse>),
        (status = BAD_REQUEST, description = "The text is empty or longer than 8,000 characters", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such note", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdateNoteRequest>,
) -> Result<axum::Json<DetailsResponse<NoteResponse>>, HttpError> {
    let note = state
        .notes
        .correct(&caller, NoteId::new(id), &body.content)
        .await?;
    let data = response(note);
    Ok(axum::Json(DetailsResponse { data }))
}

#[utoipa::path(
    delete,
    path = "/notes/{id}",
    operation_id = "notes_delete",
    tag = "notes",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The note's id")),
    responses(
        (status = NO_CONTENT, description = "The note is deleted. The chat's summary leaves out what it says when it is next written"),
        (status = NOT_FOUND, description = "The caller has no such note", body = ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    state.notes.delete(&caller, NoteId::new(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}
