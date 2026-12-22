//! The Responses API adapter: `POST {base}/responses` with `store: false` and typed SSE events,
//! for `openai` connections whose API is Responses (`copilot_core::OpenAiApi`; the `openai`
//! preset by default, the `custom` preset by choice). The model list stays Chat Completions'
//! `GET {base}/models` (`crate::openai`), and so do the key (`Authorization: Bearer`) and the
//! base URL.

mod decode;
mod replay;
mod request;

use std::collections::VecDeque;

use copilot_core::{DomainResult, LlmEvent, LlmRequest, ModelTarget, Outbound};
use futures_util::stream::{self, BoxStream, StreamExt};
use reqwest::Client;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue};

use crate::http::{bearer, client};
use crate::responses::decode::{Decoder, Flow};
use crate::served;
use crate::sse::{event_limit, events, is_json, json_reply};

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
        events: events(
            provider.provider_id,
            event_limit(&request),
            response.bytes_stream(),
        ),
        decoder: Decoder::new(provider.provider_id),
        done: false,
    };
    Ok(stream::unfold(state, next).boxed())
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
