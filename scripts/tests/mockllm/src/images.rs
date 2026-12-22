//! OpenAI's Images API for `fake-image`: `POST /v1/images/generations` (JSON) and
//! `POST /v1/images/edits` (a form with the images to change). Both answer with the one picture
//! the fake has, whole, as `data[0].b64_json` with usage. Of the keywords only `failed` counts.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::http::now;
use crate::openai::{error, failure, refusal};
use crate::reply::DRAWING;
use crate::script::Script;
use crate::{AppState, model};

/// `POST /v1/images/generations`.
pub(crate) async fn generate(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(response) = refusal(&state, &headers) {
        return response;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or_default();
    let field = |name: &str| request.get(name).and_then(Value::as_str);
    draw(field("model"), field("prompt"))
}

/// `POST /v1/images/edits`.
pub(crate) async fn edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(response) = refusal(&state, &headers) {
        return response;
    }
    let form = String::from_utf8_lossy(&body);
    if !form.contains("name=\"image[]\"; filename=") {
        return invalid("Missing required parameter: 'image'.");
    }
    draw(field(&form, "model"), field(&form, "prompt"))
}

/// A text field of a multipart form.
fn field<'a>(form: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = form.split_once(&format!("name=\"{name}\"\r\n\r\n"))?;
    rest.split_once("\r\n--").map(|(value, _)| value)
}

fn draw(name: Option<&str>, prompt: Option<&str>) -> Response {
    if !name.and_then(model).is_some_and(|model| model.draws_only) {
        return invalid("The model does not support the Images API.");
    }
    let Some(prompt) = prompt else {
        return invalid("Missing required parameter: 'prompt'.");
    };
    if let Some(status) = Script::parse(prompt).failed {
        return failure(status);
    }
    tracing::info!(model = name, "mockllm.images.drawn");
    axum::Json(json!({
        "created": now(),
        "data": [{ "b64_json": STANDARD.encode(DRAWING) }],
        "usage": { "input_tokens": 12, "output_tokens": 272, "total_tokens": 284 },
    }))
    .into_response()
}

fn invalid(message: &str) -> Response {
    error(
        StatusCode::BAD_REQUEST,
        message,
        "invalid_request_error",
        None,
    )
}
