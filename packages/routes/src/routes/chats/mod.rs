//! `/api/chats`: chats, messages, turns (server-sent `ChatStreamEvent`s), approvals, and read
//! state (`ChatService`, `ChatEngine`, `RunRegistry`). Besides the non-streaming handlers it
//! covers regenerate, retry, decisions, reattaching (`stream`), and stop. Attachments are in
//! `routes::files`. Deleting a chat stops its live run first, so no run writes into a chat that
//! is gone.
//!
//! Every turn route loads the caller's chat first (another user's chat is a `404`, never
//! `CHAT_BUSY`), reserves the chat, prepares the turn (a failure answers `4xx` and frees the
//! chat), and only then switches to server-sent events. The run goes on when the client
//! disconnects; it reattaches with `GET /chats/{id}/stream?after=<seq>`.
//!
//! The caller's `GET /api/events` streams hear of it: `chat.updated` when a chat is created,
//! changed, read, or deleted here, and the run's sink sends `run.started`, `approval.pending`
//! (a run that paused for an approval), and `run.finished` for every run.

pub mod cursor;
#[cfg(test)]
pub(crate) mod flows;

#[cfg(test)]
mod responses;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod tools;
#[cfg(test)]
mod voice;

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use copilot_contracts::{
    ChatListQuery, ChatResponse, ChatStreamEvent, ChatSummaryResponse, CreateChatRequest,
    DecisionsRequest, DetailsResponse, ErrorResponse, ForkChatRequest, HistorySummaryResponse,
    MessageListQuery, MessageListResponse, PageResponse, PersonaResponse, SendMessageRequest,
    StreamQuery, ToolOverride, UpdateChatRequest, UserEvent,
};
use copilot_core::shared::constants::{DEFAULT_PAGE_SIZE, SHUTDOWN_DRAIN_SECS};
use copilot_core::{
    Actor, CallDecision, CallId, ChatId, ChatQuery, ChatUpdate, CompactionTrigger, DomainError,
    FileId, MessageId, MessageRange, ModelId, NewChat, PersonaId, PreparedTurn, RUN_DELETED,
    RunOutcome, ScheduleId, ServerOverride, ToolServerId, TurnInput, UserId,
};
use copilot_middleware::{HttpError, JsonBody};
use futures_util::StreamExt;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::{Caller, Session};
use crate::helpers::runs::{Reservation, Subscription};
use crate::helpers::turns;
use crate::routes::path::{Id, MessageIds, Params};
use crate::routes::{personas, sse};
use crate::wire::convert::ToCore;
use crate::wire::serializer;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(get, update, delete))
        .routes(routes!(fork))
        .routes(routes!(compact))
        .routes(routes!(summary, delete_summary))
        .routes(routes!(read))
        .routes(routes!(close))
        .routes(routes!(reopen))
        .routes(routes!(messages, send))
        .routes(routes!(regenerate))
        .routes(routes!(retry))
        .routes(routes!(decide))
        .routes(routes!(stream))
        .routes(routes!(stop))
        .routes(routes!(save_instructions))
}

/// Loads the caller's chat, reserves it, prepares the turn `input` asks for, and starts it: the
/// response is the turn's event stream. Another user's chat is a `404`, never `CHAT_BUSY`; a
/// failed `prepare` frees the chat.
///
/// `prepare` and the launch run on a task of their own, which the handler awaits: once `prepare`
/// may have written (the user message, a decision), a client that disconnects can no longer keep
/// the turn from starting (dropping a `JoinHandle` does not cancel its task).
async fn start(
    state: &AppState,
    caller: &Actor,
    session: Session,
    chat: ChatId,
    input: TurnInput,
) -> Result<Response, HttpError> {
    let found = state.chats.get(caller, chat).await?;
    let reservation = state.runs.reserve(caller.user_id, chat)?;
    if found.closed_at().is_some() {
        // The notes it is given: the turn opens the thread again.
        state.compactions.stop(chat);
    }
    let task = tokio::spawn({
        let state = state.clone();
        let caller = *caller;
        async move {
            let turn = state.chats.prepare(&caller, chat, input).await?;
            Ok::<_, DomainError>(run(&state, reservation, turn))
        }
    });
    let events = task
        .await
        .map_err(|error| DomainError::internal("api.chats.prepare.panicked", error))??;
    Ok(stream_response(state, session, events))
}

/// Starts the prepared turn in its reserved slot and returns its events. The run goes on when
/// the client disconnects; it stops on shutdown. The slot is released when the run ends.
fn run(state: &AppState, reservation: Reservation, turn: PreparedTurn) -> Subscription {
    let events = reservation.subscribe();
    turns::launch(state, reservation, turn);
    events
}

/// Tells the owner's event streams that `chat` changed.
fn changed(state: &AppState, owner: UserId, chat: ChatId) {
    state.runs.publish(
        owner,
        UserEvent::ChatUpdated {
            chat_id: chat.into(),
        },
    );
}

/// A run's events as server-sent events, each with its `seq` as the event id. The body ends
/// after `done`, when the server shuts down, or once the caller's session has ended.
fn stream_response(state: &AppState, session: Session, events: Subscription) -> Response {
    let events = events
        .into_stream()
        .map(|event| sse::event(&event, Some(event.seq())));
    sse::respond(state, session, events)
}

/// A chat's tool server overrides as core reads them.
fn overrides(rows: Vec<ToolOverride>) -> Vec<ServerOverride> {
    rows.into_iter()
        .map(|row| ServerOverride {
            server_id: ToolServerId::new(row.server_id),
            enabled: row.enabled,
        })
        .collect()
}

#[utoipa::path(
    get,
    path = "/chats",
    operation_id = "chats_list",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(ChatListQuery),
    responses(
        (status = OK, description = "One page of the caller's chats, most recently updated first", body = PageResponse<ChatSummaryResponse>),
        (status = BAD_REQUEST, description = "A query parameter or the cursor is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such persona or schedule", body = ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Params(query): Params<ChatListQuery>,
) -> Result<axum::Json<PageResponse<ChatSummaryResponse>>, HttpError> {
    let cursor = query.cursor.as_deref().map(cursor::decode).transpose()?;
    let page = state
        .chats
        .list(
            &caller,
            ChatQuery {
                persona: query.persona_id.map(PersonaId::new),
                schedule: query.schedule_id.map(ScheduleId::new),
                pinned: query.pinned,
                scheduled: query.scheduled,
                delegated: query.delegated,
                main: query.main,
                closed: query.closed,
                cursor,
                limit: query.limit.unwrap_or(DEFAULT_PAGE_SIZE),
            },
        )
        .await?;
    Ok(axum::Json(PageResponse {
        items: page.items.iter().map(serializer::summary).collect(),
        next: page.next.map(cursor::encode),
    }))
}

#[utoipa::path(
    post,
    path = "/chats",
    operation_id = "chats_create",
    tag = "chats",
    security(("bearerAuth" = [])),
    request_body = CreateChatRequest,
    responses(
        (status = CREATED, description = "The new chat", body = DetailsResponse<ChatResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such persona, model, or tool server", body = ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Caller(caller): Caller,
    JsonBody(body): JsonBody<CreateChatRequest>,
) -> Result<(StatusCode, axum::Json<DetailsResponse<ChatResponse>>), HttpError> {
    let input = NewChat {
        persona_id: body.persona_id.map(PersonaId::new),
        model_id: body.model_id.map(ModelId::new),
        instructions: body.instructions.unwrap_or_default(),
        reasoning: body.reasoning.map(ToCore::to_core),
        builtin_tools: body
            .builtin_tools
            .map(|tools| tools.into_iter().map(ToCore::to_core).collect()),
        tool_overrides: overrides(body.tool_overrides.unwrap_or_default()),
        voice_replies: body.voice_replies.unwrap_or(false),
        tags: body.tags,
    };
    let chat = state.chats.create(&caller, input).await?;
    changed(&state, caller.user_id, chat.id());
    let data = serializer::chat(&chat);
    Ok((StatusCode::CREATED, axum::Json(DetailsResponse { data })))
}

#[utoipa::path(
    get,
    path = "/chats/{id}",
    operation_id = "chats_get",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The chat", body = DetailsResponse<ChatResponse>),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<ChatResponse>>, HttpError> {
    let chat = state.chats.get(&caller, ChatId::new(id)).await?;
    Ok(axum::Json(DetailsResponse {
        data: serializer::chat(&chat),
    }))
}

#[utoipa::path(
    patch,
    path = "/chats/{id}",
    operation_id = "chats_update",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    request_body = UpdateChatRequest,
    responses(
        (status = OK, description = "The saved chat", body = DetailsResponse<ChatResponse>),
        (status = BAD_REQUEST, description = "A field is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat, model, or tool server", body = ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<UpdateChatRequest>,
) -> Result<axum::Json<DetailsResponse<ChatResponse>>, HttpError> {
    let changes = ChatUpdate {
        title: body.title,
        model_id: body.model_id.map(|id| id.map(ModelId::new)),
        instructions: body.instructions,
        reasoning: body.reasoning.map(|level| level.map(ToCore::to_core)),
        builtin_tools: body
            .builtin_tools
            .map(|tools| tools.map(|tools| tools.into_iter().map(ToCore::to_core).collect())),
        tool_overrides: body.tool_overrides.map(overrides),
        pinned: body.pinned,
        voice_replies: body.voice_replies,
        tags: body.tags,
    };
    let chat = state
        .chats
        .update(&caller, ChatId::new(id), changes)
        .await?;
    changed(&state, caller.user_id, chat.id());
    Ok(axum::Json(DetailsResponse {
        data: serializer::chat(&chat),
    }))
}

#[utoipa::path(
    delete,
    path = "/chats/{id}",
    operation_id = "chats_delete",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = NO_CONTENT, description = "Deleted with its messages and attachments; a running answer stops first"),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let chat = ChatId::new(id);
    // The caller's chat first: another user's chat is a 404 and its run is never touched.
    let found = state.chats.get(&caller, chat).await?;
    if !state
        .runs
        .stop(chat, Duration::from_secs(SHUTDOWN_DRAIN_SECS))
        .await
    {
        tracing::warn!(chat_id = %chat, "api.chats.delete.run-live");
    }
    state.chats.delete(&caller, chat).await?;
    changed(&state, caller.user_id, chat);
    // A scheduled run's chat deleted while it waited for approval.
    turns::follow_up(
        &state,
        &caller,
        &found,
        RunOutcome::Ended(RUN_DELETED.to_owned()),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/chats/{id}/fork",
    operation_id = "chats_fork",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    request_body = ForkChatRequest,
    responses(
        (status = CREATED, description = "The new chat, with a copy of the messages, tool history, and files up to and including `messageId`. An answer that is still streaming is left out, and tool calls that wait for approval are skipped in the copy", body = DetailsResponse<ChatResponse>),
        (status = BAD_REQUEST, description = "The chat has no messages yet", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat, or the chat no such message", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The copied files do not fit the caller's storage (`STORAGE_FULL`)", body = ErrorResponse)
    )
)]
pub async fn fork(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    JsonBody(body): JsonBody<ForkChatRequest>,
) -> Result<(StatusCode, axum::Json<DetailsResponse<ChatResponse>>), HttpError> {
    let last = body.message_id.map(MessageId::new);
    let chat = state.chats.fork(&caller, ChatId::new(id), last).await?;
    state.texts_changed();
    changed(&state, caller.user_id, chat.id());
    let data = serializer::chat(&chat);
    Ok((StatusCode::CREATED, axum::Json(DetailsResponse { data })))
}

#[utoipa::path(
    post,
    path = "/chats/{id}/compact",
    operation_id = "chats_compact",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "Everything before the last turn is folded into the chat's summary, which later requests send in its place. The chat's model writes it, and the chat cannot answer meanwhile; it goes on when the client disconnects", body = DetailsResponse<HistorySummaryResponse>),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The chat is answering (`CHAT_BUSY`) or has no earlier messages to summarize (`NOTHING_TO_SUMMARIZE`)", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The model failed", body = ErrorResponse)
    )
)]
pub async fn compact(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<HistorySummaryResponse>>, HttpError> {
    let chat = ChatId::new(id);
    state.chats.get(&caller, chat).await?;
    let reservation = state.runs.reserve(caller.user_id, chat)?;
    state.compactions.stop(chat);
    let task = tokio::spawn(async move {
        let planned = state
            .chats
            .compaction(&caller, chat, CompactionTrigger::Manual)
            .await?;
        let Some(compaction) = planned else {
            return Err(DomainError::business_rule(
                "This chat has no earlier messages to summarize yet.",
                "NOTHING_TO_SUMMARIZE",
            ));
        };
        let written = state
            .engine
            .compact(&compaction, &reservation.cancel())
            .await?;
        changed(&state, caller.user_id, chat);
        written.ok_or_else(|| {
            DomainError::business_rule("The summary was stopped.", "SUMMARY_STOPPED")
        })
    });
    let written = task
        .await
        .map_err(|error| DomainError::internal("api.chats.compact.panicked", error))??;
    let data = serializer::history_summary(&written);
    Ok(axum::Json(DetailsResponse { data }))
}

#[utoipa::path(
    get,
    path = "/chats/{id}/summary",
    operation_id = "chats_summary",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The summary that stands in for the chat's earlier messages, with what writing it cost and how long it took; `null` without one", body = DetailsResponse<Option<HistorySummaryResponse>>),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn summary(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<Option<HistorySummaryResponse>>>, HttpError> {
    let summary = state.chats.summary(&caller, ChatId::new(id)).await?;
    let data = summary.as_ref().map(serializer::history_summary);
    Ok(axum::Json(DetailsResponse { data }))
}

#[utoipa::path(
    delete,
    path = "/chats/{id}/summary",
    operation_id = "chats_delete_summary",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = NO_CONTENT, description = "The chat has no summary now: the next turn sends as many of its messages as fit"),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn delete_summary(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let chat = ChatId::new(id);
    state.compactions.stop(chat);
    state.chats.delete_summary(&caller, chat).await?;
    changed(&state, caller.user_id, chat);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/chats/{id}/close",
    operation_id = "chats_close",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = NO_CONTENT, description = "The thread is closed and its tool approvals ended. Notes of everything in it are written in the background"),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The chat is answering or waits for an approval (`CHAT_BUSY`), or is a main thread (`MAIN_THREAD`)", body = ErrorResponse)
    )
)]
pub async fn close(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let chat = ChatId::new(id);
    state.chats.close(&caller, chat).await?;
    turns::closed(&state, &caller, chat);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/chats/{id}/reopen",
    operation_id = "chats_reopen",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = NO_CONTENT, description = "The thread is open, and the notes from closing it are gone, except those the caller corrected. Its tool approvals do not come back"),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn reopen(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let chat = ChatId::new(id);
    let found = state.chats.get(&caller, chat).await?;
    if found.closed_at().is_some() {
        state.compactions.stop(chat);
        state.chats.reopen(&caller, chat).await?;
        changed(&state, caller.user_id, chat);
        state.texts_changed();
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/chats/{id}/read",
    operation_id = "chats_read",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = NO_CONTENT, description = "Marked as read"),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn read(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let chat = ChatId::new(id);
    state.chats.mark_read(&caller, chat).await?;
    // The caller's other devices clear the unread mark.
    changed(&state, caller.user_id, chat);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/chats/{id}/messages",
    operation_id = "chats_messages",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id"), MessageListQuery),
    responses(
        (status = OK, description = "A part of the chat's messages, in whole turns, oldest first", body = MessageListResponse),
        (status = BAD_REQUEST, description = "A query parameter is not valid", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn messages(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
    Params(query): Params<MessageListQuery>,
) -> Result<axum::Json<MessageListResponse>, HttpError> {
    let range = MessageRange {
        before: query.before.map(MessageId::new),
        from: query.from.map(MessageId::new),
    };
    let page = state
        .chats
        .messages(&caller, ChatId::new(id), range)
        .await?;
    Ok(axum::Json(MessageListResponse {
        items: page.items.iter().map(serializer::message).collect(),
        earlier: page.earlier,
    }))
}

#[utoipa::path(
    post,
    path = "/chats/{id}/messages",
    operation_id = "chats_send",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    request_body = SendMessageRequest,
    responses(
        (status = OK, description = "The turn as server-sent events", content_type = "text/event-stream", body = ChatStreamEvent),
        (status = BAD_REQUEST, description = "The message or the turn is not valid (for example no model, or over the context window)", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat, message, or file", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The chat is already answering (`CHAT_BUSY`), too many chats are (`TOO_MANY_RUNS`), or the model cannot answer (`MODEL_UNAVAILABLE`)", body = ErrorResponse)
    )
)]
pub async fn send(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
    JsonBody(body): JsonBody<SendMessageRequest>,
) -> Result<Response, HttpError> {
    let input = TurnInput::Send {
        text: body.text,
        file_ids: body.file_ids.into_iter().map(FileId::new).collect(),
        edit_from: body.edit_from.map(MessageId::new),
    };
    start(&state, &caller, session, ChatId::new(id), input).await
}

#[utoipa::path(
    post,
    path = "/chats/{id}/regenerate",
    operation_id = "chats_regenerate",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The new answer as server-sent events: every message after the last user message is replaced", content_type = "text/event-stream", body = ChatStreamEvent),
        (status = BAD_REQUEST, description = "The chat has no user message, or the turn is not valid (for example no model)", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The chat is already answering (`CHAT_BUSY`), too many chats are (`TOO_MANY_RUNS`), the model cannot answer (`MODEL_UNAVAILABLE`), or the server is shutting down (`SERVER_STOPPING`)", body = ErrorResponse)
    )
)]
pub async fn regenerate(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
) -> Result<Response, HttpError> {
    let input = TurnInput::Regenerate;
    start(&state, &caller, session, ChatId::new(id), input).await
}

#[utoipa::path(
    post,
    path = "/chats/{id}/retry",
    operation_id = "chats_retry",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The retried turn as server-sent events: the failed answer and the results of its calls are replaced; earlier rounds of the turn stay", content_type = "text/event-stream", body = ChatStreamEvent),
        (status = BAD_REQUEST, description = "The turn is not valid (for example no model)", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The turn's last answer did not fail (`NOTHING_TO_RETRY`), the chat is already answering (`CHAT_BUSY`), too many chats are (`TOO_MANY_RUNS`), the model cannot answer (`MODEL_UNAVAILABLE`), or the server is shutting down (`SERVER_STOPPING`)", body = ErrorResponse)
    )
)]
pub async fn retry(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
) -> Result<Response, HttpError> {
    let input = TurnInput::Retry;
    start(&state, &caller, session, ChatId::new(id), input).await
}

#[utoipa::path(
    post,
    path = "/chats/{id}/messages/{messageId}/decisions",
    operation_id = "chats_decide",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(
        ("id" = Uuid, Path, description = "The chat's id"),
        ("messageId" = Uuid, Path, description = "The id of the message that awaits approval")
    ),
    request_body = DecisionsRequest,
    responses(
        (status = OK, description = "The continued turn as server-sent events: the decided calls run (or get their denial) from the paused turn's snapshot, then the model answers", content_type = "text/event-stream", body = ChatStreamEvent),
        (status = BAD_REQUEST, description = "The decisions do not cover exactly the pending calls, a reason is too long, or the turn is not valid (for example no model)", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat or message", body = ErrorResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The message does not await a decision (`NOT_AWAITING_APPROVAL`, also when another decision came first), the chat is already answering (`CHAT_BUSY`), too many chats are (`TOO_MANY_RUNS`), the model cannot answer (`MODEL_UNAVAILABLE`), or the server is shutting down (`SERVER_STOPPING`)", body = ErrorResponse)
    )
)]
pub async fn decide(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    ids: MessageIds,
    JsonBody(body): JsonBody<DecisionsRequest>,
) -> Result<Response, HttpError> {
    let decisions = body
        .decisions
        .into_iter()
        .map(|decision| CallDecision {
            call_id: CallId::new(decision.call_id),
            decision: decision.decision.to_core(),
            scope: decision.scope.unwrap_or_default().to_core(),
            reason: decision.reason,
        })
        .collect();
    let input = TurnInput::Decide {
        message_id: MessageId::new(ids.message),
        decisions,
    };
    start(&state, &caller, session, ChatId::new(ids.chat), input).await
}

#[utoipa::path(
    get,
    path = "/chats/{id}/stream",
    operation_id = "chats_stream",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id"), StreamQuery),
    responses(
        (status = OK, description = "The running turn's events after `after` (from the start without it), then live ones, ending with `done`", content_type = "text/event-stream", body = ChatStreamEvent),
        (status = NO_CONTENT, description = "No turn is running, or it is still being prepared (the caller's `GET /api/events` streams hear `run.started` when it starts): read the messages"),
        (status = BAD_REQUEST, description = "`after` is not a number", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn stream(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
    Params(query): Params<StreamQuery>,
) -> Result<Response, HttpError> {
    let chat = ChatId::new(id);
    // The caller's chat first: another user's chat is a 404 and its run is never attached.
    state.chats.get(&caller, chat).await?;
    Ok(match state.runs.attach(chat, query.after.unwrap_or(0)) {
        Some(events) => stream_response(&state, session, events),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

#[utoipa::path(
    post,
    path = "/chats/{id}/stop",
    operation_id = "chats_stop",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = NO_CONTENT, description = "The running turn stopped and saved its partial answer as `cancelled` (also when no turn was running)"),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn stop(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<StatusCode, HttpError> {
    let chat = ChatId::new(id);
    // The caller's chat first: another user's chat is a 404 and its run is never touched.
    state.chats.get(&caller, chat).await?;
    // Answers once the cancelled answer is saved, so the client reads it right after.
    if !state
        .runs
        .stop(chat, Duration::from_secs(SHUTDOWN_DRAIN_SECS))
        .await
    {
        tracing::warn!(chat_id = %chat, "api.chats.stop.run-live");
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/chats/{id}/save-instructions",
    operation_id = "chats_save_instructions",
    tag = "chats",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The chat's id")),
    responses(
        (status = OK, description = "The persona that now has the chat's instructions", body = DetailsResponse<PersonaResponse>),
        (status = BAD_REQUEST, description = "The chat has no instructions to save", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such chat", body = ErrorResponse)
    )
)]
pub async fn save_instructions(
    State(state): State<AppState>,
    Caller(caller): Caller,
    Id(id): Id,
) -> Result<axum::Json<DetailsResponse<PersonaResponse>>, HttpError> {
    let persona = state
        .chats
        .save_instructions(&caller, ChatId::new(id))
        .await?;
    Ok(axum::Json(DetailsResponse {
        data: personas::response(&persona),
    }))
}
