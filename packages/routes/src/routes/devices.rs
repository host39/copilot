//! `/api/devices`: the link of the desktop app, over which tool servers that run on the user's own
//! computer answer. The app opens one server-sent event stream for the tool servers it has
//! programs for, starts and feeds them as the events say, and posts what they write. The links
//! live in the MCP adapter ([`Devices`]), which speaks MCP over them.

use std::time::Duration;

use axum::extract::{DefaultBodyLimit, FromRequest, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use copilot_contracts as dto;
use copilot_contracts::{DeviceEvent, DeviceLinkQuery, ErrorResponse};
use copilot_core::shared::constants::{DEVICE_LINK_SERVERS_MAX, MCP_RESPONSE_MAX_BYTES};
use copilot_core::{DomainError, ToolServerId};
use copilot_mcp::{DeviceCommand, DeviceReply, DeviceStop};
use copilot_middleware::{HttpError, JsonBody};
use futures_util::{StreamExt, stream};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::config::AppState;
use crate::helpers::caller::{Caller, Session};
use crate::routes::path::{Id, Params};
use crate::routes::sse;

/// The body limit of a reply: the largest MCP message with every character escaped in JSON.
const REPLY_BODY_MAX: usize = 2 * MCP_RESPONSE_MAX_BYTES + 1_024;
const REPLY_BODY_DEADLINE: Duration = Duration::from_secs(60);

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(link))
}

pub fn replies() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(reply))
        .layer(DefaultBodyLimit::max(REPLY_BODY_MAX))
}

/// The ids of the query, each a UUID.
fn servers(text: &str) -> Result<Vec<ToolServerId>, DomainError> {
    let ids: Vec<ToolServerId> = text
        .split(',')
        .map(|id| Uuid::parse_str(id.trim()).map(ToolServerId::new))
        .collect::<Result<_, _>>()
        .map_err(|_| {
            DomainError::validation("Name each tool server by its id.").with_field("servers")
        })?;
    if ids.len() > DEVICE_LINK_SERVERS_MAX {
        return Err(DomainError::validation(format!(
            "One computer runs at most {DEVICE_LINK_SERVERS_MAX} tool servers."
        ))
        .with_field("servers"));
    }
    Ok(ids)
}

fn event(command: DeviceCommand) -> DeviceEvent {
    match command {
        DeviceCommand::Open { session, server_id } => DeviceEvent::Open {
            session_id: session,
            server_id: server_id.uuid(),
        },
        DeviceCommand::Message { session, data } => DeviceEvent::Message {
            session_id: session,
            data,
        },
        DeviceCommand::Close { session } => DeviceEvent::Close {
            session_id: session,
        },
    }
}

fn stop(reason: dto::DeviceStop) -> DeviceStop {
    match reason {
        dto::DeviceStop::Unknown => DeviceStop::Unknown,
        dto::DeviceStop::NotFound => DeviceStop::NotFound,
        dto::DeviceStop::NotStarted => DeviceStop::NotStarted,
        dto::DeviceStop::Exited => DeviceStop::Exited,
    }
}

#[utoipa::path(
    get,
    path = "/devices/link",
    operation_id = "devices_link",
    tag = "devices",
    security(("bearerAuth" = [])),
    params(DeviceLinkQuery),
    responses(
        (status = OK, description = "`linked` with the link's id, then what the computer's programs should do. The tool servers named are online while the stream is open; it ends when the session does, on shutdown, or when a newer link takes its place", content_type = "text/event-stream", body = DeviceEvent),
        (status = BAD_REQUEST, description = "An id is not a UUID, or there are too many (`field` `servers`)", body = ErrorResponse)
    )
)]
pub async fn link(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    Params(query): Params<DeviceLinkQuery>,
) -> Result<Response, HttpError> {
    let link = state.devices.link(caller.user_id, servers(&query.servers)?);
    let linked = DeviceEvent::Linked { link_id: link.id() };
    let commands = stream::unfold(link, async |mut link| {
        let command = link.next().await?;
        Some((event(command), link))
    });
    let events = stream::iter([linked])
        .chain(commands)
        .map(|event| sse::event(&event, None));
    Ok(sse::respond(&state, session, events))
}

#[utoipa::path(
    post,
    path = "/devices/links/{id}/replies",
    operation_id = "devices_reply",
    tag = "devices",
    security(("bearerAuth" = [])),
    params(("id" = Uuid, Path, description = "The link's id, from its `linked` event")),
    request_body = dto::DeviceReply,
    responses(
        (status = NO_CONTENT, description = "Taken"),
        (status = REQUEST_TIMEOUT, description = "The body took longer than a minute", body = ErrorResponse),
        (status = NOT_FOUND, description = "The caller has no such link, or it has no such session (any more): end the session's program", body = ErrorResponse)
    )
)]
pub async fn reply(
    State(state): State<AppState>,
    Caller(caller): Caller,
    session: Session,
    Id(id): Id,
    request: Request,
) -> Result<StatusCode, HttpError> {
    // Before the body, which may be large, is read.
    let _slot = state.replies.acquire(caller.user_id).await;
    let body = JsonBody::<dto::DeviceReply>::from_request(request, &state);
    let body = tokio::time::timeout(REPLY_BODY_DEADLINE, body).await;
    let JsonBody(body) = body.map_err(|_| {
        HttpError::status(
            StatusCode::REQUEST_TIMEOUT,
            "The reply was too slow.",
            "REQUEST_TIMEOUT",
        )
    })??;
    state.sessions.check(&session).await?;
    let (program, reply) = match body {
        dto::DeviceReply::Message { session_id, data } => (session_id, DeviceReply::Message(data)),
        dto::DeviceReply::Closed { session_id, reason } => {
            (session_id, DeviceReply::Closed(stop(reason)))
        }
    };
    state
        .devices
        .deliver(caller.user_id, id, program, reply)
        .await
        .map_err(|_| DomainError::not_found("Device session", program.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::BodyDataStream;
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use futures_util::StreamExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;
    use uuid::Uuid;

    use crate::helpers::testing::{live_app, other_user, register, request, send, sign_out_during};

    /// The next event of a link, skipping keep-alives.
    async fn next(stream: &mut BodyDataStream) -> Value {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.expect("a chunk");
            let text = std::str::from_utf8(&chunk).expect("text");
            if let Some(data) = text.trim().strip_prefix("data: ") {
                return serde_json::from_str(data).expect("JSON");
            }
        }
        panic!("the link ended");
    }

    /// Answers one MCP request as an older server with the tool `read` would.
    fn answer(message: &Value) -> Option<Value> {
        let id = message.get("id")?;
        let result = match message["method"].as_str()? {
            "initialize" => json!({
                "protocolVersion": message["params"]["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "files", "version": "1" },
            }),
            "tools/list" => json!({
                "tools": [{ "name": "read", "description": "Reads.", "inputSchema": { "type": "object" } }],
            }),
            _ => {
                let error = json!({ "code": -32601, "message": "Method not found" });
                return Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
            }
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    async fn post(app: &Router, token: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let answer = send(
            app.clone(),
            request(Method::POST, uri, Some(token), Some(body)),
        )
        .await;
        (answer.status, answer.body)
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_reply_may_be_large_and_ends_with_the_session(pool: DbPool) {
        let app = live_app(pool).await;
        let admin = register(&app, "admin").await;
        let token = other_user(&app, &admin, "alice").await;
        let id = Uuid::now_v7();
        let uri = format!("/api/devices/links/{id}/replies");
        let reply = json!({ "type": "message", "sessionId": id, "data": "a".repeat(3 << 20) });
        let (status, body) = post(&app, &token, &uri, reply.clone()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        let reply = request(Method::POST, &uri, Some(&token), Some(reply));
        sign_out_during(&app, "alice", reply).await;
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_program_on_the_users_computer_answers_over_the_link(pool: DbPool) {
        let app = live_app(pool.clone()).await;
        let admin = register(&app, "admin").await;
        let token = other_user(&app, &admin, "alice").await;

        let body = json!({ "name": "Files", "transport": "device", "device": "laptop" });
        let (status, created) = post(&app, &token, "/api/tool-servers", body).await;
        assert_eq!(status, StatusCode::CREATED, "any user may: {created}");
        let computer = &created["data"]["device"];
        assert_eq!(*computer, json!({ "name": "laptop", "online": false }));
        let id = created["data"]["id"].as_str().expect("an id").to_owned();
        let test = format!("/api/tool-servers/{id}/test");
        let (status, offline) = post(&app, &token, &test, json!({})).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(offline["code"], "DEVICE_OFFLINE");

        for servers in ["", "nope", &vec![id.as_str(); 65].join(",")] {
            let uri = format!("/api/devices/link?servers={servers}");
            let refused = send(app.clone(), request(Method::GET, &uri, Some(&token), None)).await;
            assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{servers}");
        }
        let uri = format!("/api/devices/link?servers={id}");
        let response = app
            .clone()
            .oneshot(request(Method::GET, &uri, Some(&token), None))
            .await
            .expect("infallible router");
        assert_eq!(response.status(), StatusCode::OK);
        let mut link = response.into_body().into_data_stream();
        let linked = next(&mut link).await;
        assert_eq!(linked["type"], "linked");
        let replies = format!(
            "/api/devices/links/{}/replies",
            linked["linkId"].as_str().expect("a link id")
        );

        let program = async {
            loop {
                let event = next(&mut link).await;
                let session = event["sessionId"].clone();
                match event["type"].as_str() {
                    Some("open") => assert_eq!(event["serverId"], id.as_str()),
                    Some("message") => {
                        let message = event["data"].as_str().expect("a line");
                        let message = serde_json::from_str(message).expect("JSON-RPC");
                        let Some(answer) = answer(&message) else {
                            continue;
                        };
                        let reply = json!({
                            "type": "message",
                            "sessionId": session,
                            "data": answer.to_string(),
                        });
                        let (status, body) = post(&app, &admin, &replies, reply.clone()).await;
                        assert_eq!(status, StatusCode::NOT_FOUND, "another user: {body}");
                        let (status, body) = post(&app, &token, &replies, reply).await;
                        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
                    }
                    Some("close") => return,
                    other => panic!("{other:?}"),
                }
            }
        };
        let ((status, tested), ()) = tokio::join!(post(&app, &token, &test, json!({})), program);
        assert_eq!(status, StatusCode::OK, "{tested}");
        let server = &tested["data"]["server"];
        assert_eq!(server["tools"][0]["name"], "read");
        assert_eq!(server["device"]["online"], true);

        drop(link);
        let uri = format!("/api/tool-servers/{id}");
        let shown = send(app.clone(), request(Method::GET, &uri, Some(&token), None)).await;
        assert_eq!(shown.body["data"]["device"]["online"], false);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_device_server_is_never_shared(pool: DbPool) {
        let app = live_app(pool.clone()).await;
        let admin = register(&app, "admin").await;
        let body = json!({ "name": "Files", "transport": "device", "device": "laptop" });
        let (_, created) = post(&app, &admin, "/api/tool-servers", body).await;
        let id = created["data"]["id"].as_str().expect("an id");
        let uri = format!("/api/tool-servers/{id}/access");
        let body = json!({ "audience": "everyone", "credentials": "shared", "users": [] });
        let refused = send(
            app.clone(),
            request(Method::PUT, &uri, Some(&admin), Some(body)),
        )
        .await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
        assert_eq!(refused.body["field"], "audience");
    }
}
