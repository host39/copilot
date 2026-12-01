//! The Responses API adapter: `POST {base}/responses` with `store: false` and typed SSE events,
//! for `openai` connections whose API is Responses (`copilot_core::OpenAiApi`; the `openai`
//! preset by default, the `custom` preset by choice). The model list stays Chat Completions'
//! `GET {base}/models` (`crate::openai`), and so do the key (`Authorization: Bearer`) and the
//! base URL.

mod decode;
mod replay;
mod request;

use std::collections::VecDeque;
use std::time::Duration;

use copilot_core::shared::constants::API_PROBE_TIMEOUT_SECS;
use copilot_core::{DomainResult, LlmEvent, LlmRequest, ModelTarget, Outbound, ProviderTarget};
use futures_util::stream::{self, BoxStream, StreamExt};
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue};
use reqwest::{Client, StatusCode};
use serde_json::json;

use crate::http::{bearer, client, custom, failed};
use crate::responses::decode::{Decoder, Flow};
use crate::served;
use crate::sse::{events, is_json, json_reply};

/// Streams one answer. The request body is built before connecting, so a request the adapter
/// cannot send fails without reaching the provider.
pub(crate) async fn stream(
    clients: &Outbound<Client>,
    target: &ModelTarget,
    request: LlmRequest,
) -> DomainResult<BoxStream<'static, DomainResult<LlmEvent>>> {
    let provider = &target.provider;
    let body = request::body(&request)?;
    let client = client(clients, provider)?;
    let mut http = client
        .post(format!("{}/responses", provider.base_url.as_str()))
        .header(ACCEPT, HeaderValue::from_static("text/event-stream"))
        .json(&body);
    if let Some(value) = bearer(provider)? {
        http = http.header(AUTHORIZATION, value);
    }
    let response = match served::send(provider, served::prepare(target, http)?).await? {
        Ok(response) => response,
        Err(refused) => return Ok(refused),
    };
    if is_json(&response) {
        return Err(json_reply(provider, response).await);
    }
    let state = State {
        queue: served::headers(response.headers())
            .map(|served| Ok(LlmEvent::Served(Box::new(served))))
            .into_iter()
            .collect(),
        events: events(provider.provider_id, response.bytes_stream()),
        decoder: Decoder::new(provider.provider_id),
        done: false,
    };
    Ok(stream::unfold(state, next).boxed())
}

/// Whether the connection's server has the Responses API: `POST {base}/responses` with an empty
/// JSON object, the key, and the custom headers, which no server answers with a model reply. A
/// `404` or `405` means no such endpoint, a `400` or `422` that the server validated the body;
/// anything else (a refusal by the outbound policy, no answer within `API_PROBE_TIMEOUT_SECS`,
/// `401`, `403`, a `5xx`, even a success) does not tell.
pub(crate) async fn probe(clients: &Outbound<Client>, target: &ProviderTarget) -> Option<bool> {
    let client = client(clients, target).ok()?;
    let mut http = client
        .post(format!("{}/responses", target.base_url.as_str()))
        .timeout(Duration::from_secs(API_PROBE_TIMEOUT_SECS))
        .json(&json!({}));
    if let Some(value) = bearer(target).ok()? {
        http = http.header(AUTHORIZATION, value);
    }
    let response = match custom(target, http).ok()?.send().await {
        Ok(response) => response,
        Err(error) => {
            // Logs the refusal or failure like any provider request; the probe only cannot tell.
            failed(target, error);
            return None;
        }
    };
    let answer = answer(response.status());
    tracing::info!(
        provider_id = %target.provider_id,
        status = response.status().as_u16(),
        responses = answer,
        "provider.probe.answered"
    );
    answer
}

/// What a probe's status says about the Responses API.
fn answer(status: StatusCode) -> Option<bool> {
    match status {
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => Some(false),
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => Some(true),
        _ => None,
    }
}

/// The decoding state of one answer.
struct State {
    events: BoxStream<'static, DomainResult<sse_stream::Sse>>,
    decoder: Decoder,
    /// Decoded events not yet handed out.
    queue: VecDeque<DomainResult<LlmEvent>>,
    /// No more SSE events are read.
    done: bool,
}

async fn next(mut state: State) -> Option<(DomainResult<LlmEvent>, State)> {
    loop {
        if let Some(item) = state.queue.pop_front() {
            return Some((item, state));
        }
        if state.done {
            return None;
        }
        let mut out = Vec::new();
        match state.events.next().await {
            Some(Ok(event)) => {
                let name = event.event.as_deref();
                let data = event.data.as_deref().unwrap_or_default();
                state.done = state.decoder.feed(name, data, &mut out) == Flow::Done;
            }
            Some(Err(error)) => {
                out.push(Err(error));
                state.done = true;
            }
            // A body that ends without a terminal event: the engine saves the answer as ended
            // early.
            None => state.done = true,
        }
        state.queue.extend(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_probe_statuses() {
        for status in [404, 405] {
            assert_eq!(answer(StatusCode::from_u16(status).unwrap()), Some(false));
        }
        for status in [400, 422] {
            assert_eq!(answer(StatusCode::from_u16(status).unwrap()), Some(true));
        }
        for status in [200, 401, 403, 429, 500, 502, 503] {
            assert_eq!(
                answer(StatusCode::from_u16(status).unwrap()),
                None,
                "{status}"
            );
        }
    }
}
