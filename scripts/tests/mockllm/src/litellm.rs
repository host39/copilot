//! A stand-in for a LiteLLM proxy under `/litellm`: every model route again, answered the way
//! a LiteLLM proxy in front of an upstream provider answers
//! (<https://docs.litellm.ai/docs/proxy/response_headers>).
//!
//! - **Headers.** A successful answer carries `x-litellm-call-id`, `x-litellm-model-id`,
//!   `x-litellm-model-api-base`, `x-litellm-model-group` (the requested model),
//!   `x-litellm-attempted-fallbacks: 1`, `x-litellm-attempted-retries: 0`,
//!   `x-litellm-overhead-duration-ms`, `x-litellm-response-duration-ms`, `x-litellm-response-cost`
//!   ([`HEADER_COST`]), `x-litellm-version`, and the request's `x-litellm-tags` echoed back.
//! - **Model list.** `GET /v1/model/info` names each deployment (`model_info.id`), so
//!   [`MODEL_ID`] is [`ROUTED_NAME`].
//! - **Body.** The model it names is the upstream's ([`served`]: `upstream/<requested>`), and
//!   its usage reports cached tokens (half the prompt, rounded up) and, on the OpenAI-compatible
//!   formats, a `cost` ([`cost`]) that differs from the header's. A whole answer always carries
//!   the cost; a streamed one only when the request sends [`STREAM_COST`]`: true`, as a proxy
//!   without `include_cost_in_streaming_usage` in its settings answers. Chat Completions streams
//!   always end with usage, as with LiteLLM's `always_include_stream_usage`.

use std::time::Instant;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use futures_util::stream::{self, StreamExt};
use serde_json::{Value, json};

use crate::BODY_MAX_BYTES;
use crate::reply::TAGS_HEADER;

/// The cost the response header reports; a body with usage reports [`cost`] instead.
pub const HEADER_COST: &str = "0.0001";
/// The request header that asks for `usage.cost` in a streamed answer (LiteLLM's
/// `x-litellm-include-cost-in-streaming-usage`, which takes only `true`).
pub const STREAM_COST: &str = "x-litellm-include-cost-in-streaming-usage";
/// The deployment every answer names.
pub const MODEL_ID: &str = "mockllm-deployment-1";
/// The model name `GET /v1/model/info` gives [`MODEL_ID`]: what a router sent the request to.
pub const ROUTED_NAME: &str = "Mock Routed Model";
/// The upstream API base every answer names.
pub const API_BASE: &str = "https://upstream.mockllm.invalid/v1";

/// `GET /v1/model/info`: the proxy's deployments, each with its model name and `model_info.id`.
pub async fn model_info() -> axum::Json<Value> {
    axum::Json(json!({"data": [
        {"model_name": ROUTED_NAME, "litellm_params": {}, "model_info": {"id": MODEL_ID}},
        {"model_name": "Unrelated Model", "litellm_params": {}, "model_info": {"id": "other"}},
    ]}))
}

/// The model the upstream reports for `requested`.
pub fn served(requested: &str) -> String {
    format!("upstream/{requested}")
}

/// The cost of a call, in US dollars: 1 per million prompt tokens, 4 per million output tokens.
pub fn cost(prompt: u64, output: u64) -> f64 {
    (prompt as f64 + 4.0 * output as f64) / 1_000_000.0
}

/// The middleware of the `/litellm` routes.
pub async fn proxy(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let (mut parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, BODY_MAX_BYTES).await else {
        return next.run(Request::from_parts(parts, Body::empty())).await;
    };
    let mut json: Option<Value> = serde_json::from_slice(&bytes).ok();
    let requested = json
        .as_ref()
        .and_then(|body| body.get("model"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    // LiteLLM's `always_include_stream_usage`: streamed Chat Completions end with usage.
    let completions = parts.uri.path().ends_with("/chat/completions");
    let bytes = match json.as_mut() {
        Some(body) if completions && body.get("stream") == Some(&Value::Bool(true)) => {
            body["stream_options"] = json!({ "include_usage": true });
            parts.headers.remove(header::CONTENT_LENGTH);
            Bytes::from(body.to_string())
        }
        _ => bytes,
    };
    let tags = parts.headers.get(TAGS_HEADER).cloned();
    let stream_cost = parts
        .headers
        .get(STREAM_COST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
    let response = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    if !response.status().is_success() {
        return response;
    }
    let Some(requested) = requested else {
        return response;
    };
    let (mut parts, body) = response.into_parts();
    let call = ["x-request-id", "request-id"]
        .into_iter()
        .find_map(|name| parts.headers.get(name)?.to_str().ok())
        .unwrap_or("req_fake")
        .to_owned();
    let elapsed = started.elapsed().as_secs_f64() * 1_000.0;
    let headers = &mut parts.headers;
    let mut add = |name: &'static str, value: &str| {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(HeaderName::from_static(name), value);
        }
    };
    add("x-litellm-call-id", &format!("litellm-{call}"));
    add("x-litellm-model-id", MODEL_ID);
    add("x-litellm-model-api-base", API_BASE);
    add("x-litellm-model-group", &requested);
    add("x-litellm-attempted-fallbacks", "1");
    add("x-litellm-attempted-retries", "0");
    add("x-litellm-overhead-duration-ms", "1.5");
    add("x-litellm-response-duration-ms", &format!("{elapsed:.3}"));
    add("x-litellm-response-cost", HEADER_COST);
    add("x-litellm-version", "0.0.0-mockllm");
    if let Some(tags) = tags {
        headers.insert(HeaderName::from_static(TAGS_HEADER), tags);
    }
    tracing::info!(model = %requested, "mockllm.litellm.proxied");
    let served = served(&requested);
    let body = if is_stream(&parts.headers) {
        events(body, served, stream_cost)
    } else {
        parts.headers.remove(header::CONTENT_LENGTH);
        match to_bytes(body, BODY_MAX_BYTES).await {
            Ok(bytes) => Body::from(rewrite_document(&bytes, &served)),
            Err(_) => Body::empty(),
        }
    };
    Response::from_parts(parts, body)
}

fn is_stream(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"))
}

/// A whole JSON answer, rewritten.
fn rewrite_document(bytes: &[u8], served: &str) -> Vec<u8> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(mut value) => {
            rewrite(&mut value, served, true);
            value.to_string().into_bytes()
        }
        Err(_) => bytes.to_vec(),
    }
}

/// An event stream, rewritten event by event as it streams; its usage reports the cost when
/// `cost` says the request asked for it.
fn events(body: Body, served: String, cost: bool) -> Body {
    struct State {
        inner: axum::body::BodyDataStream,
        buffer: Vec<u8>,
        served: String,
        cost: bool,
        done: bool,
    }
    let state = State {
        inner: body.into_data_stream(),
        buffer: Vec::new(),
        served,
        cost,
        done: false,
    };
    let rewritten = stream::unfold(state, |mut state| async move {
        loop {
            if let Some(end) = state.buffer.windows(2).position(|pair| pair == b"\n\n") {
                let block: Vec<u8> = state.buffer.drain(..end + 2).collect();
                let text = String::from_utf8_lossy(&block);
                let out = rewrite_event(&text, &state.served, state.cost);
                return Some((Ok::<_, axum::Error>(Bytes::from(out)), state));
            }
            if state.done {
                if state.buffer.is_empty() {
                    return None;
                }
                let rest = std::mem::take(&mut state.buffer);
                return Some((Ok(Bytes::from(rest)), state));
            }
            match state.inner.next().await {
                Some(Ok(bytes)) => state.buffer.extend_from_slice(&bytes),
                Some(Err(error)) => {
                    state.done = true;
                    return Some((Err(error), state));
                }
                None => state.done = true,
            }
        }
    });
    Body::from_stream(rewritten)
}

/// One SSE event (its lines and the blank line after them) with its JSON data rewritten.
fn rewrite_event(event: &str, served: &str, cost: bool) -> String {
    let mut out = String::with_capacity(event.len());
    for line in event.split_inclusive('\n') {
        let content = line.trim_end_matches('\n');
        let data = content
            .strip_prefix("data: ")
            .or_else(|| content.strip_prefix("data:"));
        match data.and_then(|data| serde_json::from_str::<Value>(data).ok()) {
            Some(mut value) => {
                rewrite(&mut value, served, cost);
                out.push_str("data: ");
                out.push_str(&value.to_string());
                out.push('\n');
            }
            None => out.push_str(line),
        }
    }
    out
}

/// Names the served model and fills in cached tokens and, when `priced`, the cost, in a Chat
/// Completions chunk or answer, a Responses event or response, or an Anthropic event or message.
fn rewrite(value: &mut Value, served: &str, priced: bool) {
    if value.get("model").is_some_and(Value::is_string) {
        value["model"] = Value::String(served.to_owned());
    }
    for nested in ["response", "message"] {
        if let Some(inner) = value.get_mut(nested).filter(|inner| inner.is_object()) {
            rewrite(inner, served, priced);
        }
    }
    if let Some(usage) = value.get_mut("usage").filter(|usage| usage.is_object()) {
        usage_with_cache_and_cost(usage, priced);
    }
}

fn usage_with_cache_and_cost(usage: &mut Value, priced: bool) {
    let count = |usage: &Value, name: &str| usage.get(name).and_then(Value::as_u64);
    if let (Some(prompt), Some(output)) = (
        count(usage, "prompt_tokens"),
        count(usage, "completion_tokens"),
    ) {
        usage["prompt_tokens_details"] = json!({ "cached_tokens": prompt.div_ceil(2) });
        if priced {
            usage["cost"] = json!(cost(prompt, output));
        }
    } else if usage.get("input_tokens_details").is_some() {
        let prompt = count(usage, "input_tokens").unwrap_or(0);
        let output = count(usage, "output_tokens").unwrap_or(0);
        usage["input_tokens_details"]["cached_tokens"] = json!(prompt.div_ceil(2));
        if priced {
            usage["cost"] = json!(cost(prompt, output));
        }
    } else if usage.get("cache_read_input_tokens").is_some() {
        // Anthropic counts cached tokens apart from `input_tokens`, which stay uncached.
        let uncached = count(usage, "input_tokens").unwrap_or(0);
        usage["cache_read_input_tokens"] = json!(uncached);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_each_format() {
        let mut chunk = json!({
            "model": "fake-chat",
            "choices": [],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5 },
        });
        let mut unpriced = chunk.clone();
        rewrite(&mut chunk, "upstream/fake-chat", true);
        assert_eq!(chunk["model"], "upstream/fake-chat");
        assert_eq!(chunk["usage"]["prompt_tokens_details"]["cached_tokens"], 5);
        assert_eq!(chunk["usage"]["cost"], json!(cost(10, 5)));
        rewrite(&mut unpriced, "upstream/fake-chat", false);
        assert_eq!(
            unpriced["usage"]["prompt_tokens_details"]["cached_tokens"],
            5
        );
        assert_eq!(unpriced["usage"].get("cost"), None);

        let mut completed = json!({ "type": "response.completed", "response": {
            "model": "fake-chat",
            "usage": { "input_tokens": 8, "input_tokens_details": { "cached_tokens": 0 }, "output_tokens": 2 },
        } });
        rewrite(&mut completed, "upstream/fake-chat", true);
        assert_eq!(completed["response"]["model"], "upstream/fake-chat");
        assert_eq!(
            completed["response"]["usage"]["input_tokens_details"]["cached_tokens"],
            4
        );
        assert_eq!(completed["response"]["usage"]["cost"], json!(cost(8, 2)));

        let mut start = json!({ "type": "message_start", "message": {
            "model": "fake-chat",
            "usage": { "input_tokens": 6, "cache_read_input_tokens": 0, "output_tokens": 1 },
        } });
        rewrite(&mut start, "upstream/fake-chat", true);
        assert_eq!(start["message"]["model"], "upstream/fake-chat");
        assert_eq!(start["message"]["usage"]["cache_read_input_tokens"], 6);
    }

    #[test]
    fn keeps_events_that_are_not_json() {
        assert_eq!(
            rewrite_event("data: [DONE]\n\n", "x", true),
            "data: [DONE]\n\n"
        );
        assert_eq!(
            rewrite_event("event: ping\ndata: {\"model\":\"m\"}\n\n", "x", false),
            "event: ping\ndata: {\"model\":\"x\"}\n\n"
        );
    }
}
