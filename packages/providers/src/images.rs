//! The Images API, for models that only draw (`ImageOut::Only`): one JSON request and one JSON
//! reply, `{data: [{b64_json}], usage}`, whatever the connection's `api` says.
//!
//! The last user message is the prompt, and its images are what to change. OpenAI's API and the
//! gateways that follow it take those as a form on `images/edits`; OpenRouter takes them as
//! `input_references` in the one request it has. An image that comes as a link is refused:
//! Copilot reaches no address a provider names.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use copilot_core::shared::constants::IMAGE_RESPONSE_MAX_BYTES;
use copilot_core::{
    DomainError, DomainResult, FinishReason, LlmEvent, LlmPart, LlmRequest, ModelTarget, Outbound,
    PartKind, Preset, Role,
};
use futures_util::stream::{self, BoxStream, StreamExt};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, RequestBuilder};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::gateway::UNSUPPORTED;
use crate::http::{bad_response, bearer, body_within, client};
use crate::served;

/// Draws one image.
pub(crate) async fn stream(
    clients: &Outbound<Client>,
    target: &ModelTarget,
    request: LlmRequest,
) -> DomainResult<BoxStream<'static, DomainResult<LlmEvent>>> {
    let provider = target.provider.clone();
    let prompt = Prompt::read(&request)?;
    let mut http = prompt.request(
        client(clients, &provider)?,
        provider.preset,
        provider.base_url.as_str(),
        &request.model,
    );
    if let Some(value) = bearer(&provider)? {
        http = http.header(AUTHORIZATION, value);
    }
    let http = served::prepare(target, http)?;
    let started = stream::iter([Ok(LlmEvent::PartStarted {
        index: 0,
        kind: PartKind::Image,
    })]);
    let drawn = stream::once(async move {
        let response = match served::send(&provider, http).await {
            Ok(Ok(response)) => response,
            Ok(Err(refused)) => return refused,
            Err(error) => return stream::iter([Err(error)]).boxed(),
        };
        let headers = served::headers(response.headers());
        let reply = body_within(&provider, response, IMAGE_RESPONSE_MAX_BYTES)
            .await
            .and_then(|bytes| read(&bytes));
        if reply.is_err() {
            tracing::warn!(provider_id = %provider.provider_id, "provider.images.invalid");
        }
        let events: Vec<DomainResult<LlmEvent>> = headers
            .map(|served| Ok(LlmEvent::Served(Box::new(served))))
            .into_iter()
            .chain(match reply {
                Ok(events) => events.into_iter().map(Ok).collect(),
                Err(error) => vec![Err(error)],
            })
            .collect();
        stream::iter(events).boxed()
    })
    .flatten();
    Ok(started.chain(drawn).boxed())
}

struct Prompt<'a> {
    text: String,
    images: Vec<(&'a str, &'a Bytes)>,
}

impl<'a> Prompt<'a> {
    fn read(request: &'a LlmRequest) -> DomainResult<Self> {
        let last = request
            .messages
            .iter()
            .rfind(|message| message.role == Role::User);
        let mut texts = Vec::new();
        let mut images = Vec::new();
        for part in last.into_iter().flat_map(|message| &message.parts) {
            match part {
                LlmPart::Text(text) => texts.push(text.as_str()),
                LlmPart::Image { media_type, data } => images.push((media_type.as_str(), data)),
                _ => {
                    return Err(DomainError::upstream(
                        "This model takes only text and images.",
                        UNSUPPORTED,
                    ));
                }
            }
        }
        let text = texts.join("\n\n");
        if text.trim().is_empty() {
            return Err(DomainError::upstream(
                "Say in the message what to draw.",
                UNSUPPORTED,
            ));
        }
        Ok(Self { text, images })
    }

    fn request(&self, client: &Client, preset: Preset, base: &str, model: &str) -> RequestBuilder {
        if self.images.is_empty() || preset == Preset::OpenRouter {
            return client
                .post(format!("{base}/images/generations"))
                .json(&self.json(preset, model));
        }
        // Random, so a crafted image cannot add fields to the form.
        let boundary = Uuid::new_v4().simple().to_string();
        client
            .post(format!("{base}/images/edits"))
            .header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(self.form(model, &boundary))
    }

    fn json(&self, preset: Preset, model: &str) -> Value {
        let mut body = Map::new();
        body.insert("model".to_owned(), Value::from(model));
        body.insert("prompt".to_owned(), Value::from(self.text.as_str()));
        if preset == Preset::Gemini {
            // OpenAI's image models always answer this way and refuse the setting.
            body.insert("response_format".to_owned(), Value::from("b64_json"));
        }
        if !self.images.is_empty() {
            let references = self.images.iter().map(|(media_type, data)| {
                let url = format!("data:{media_type};base64,{}", STANDARD.encode(data));
                json!({ "type": "image_url", "image_url": { "url": url } })
            });
            body.insert("input_references".to_owned(), references.collect());
        }
        Value::Object(body)
    }

    fn form(&self, model: &str, boundary: &str) -> Vec<u8> {
        let mut form = Vec::new();
        let mut part = |head: String, value: &[u8]| {
            form.extend_from_slice(
                format!("--{boundary}\r\nContent-Disposition: form-data; {head}\r\n\r\n")
                    .as_bytes(),
            );
            form.extend_from_slice(value);
            form.extend_from_slice(b"\r\n");
        };
        part("name=\"model\"".to_owned(), model.as_bytes());
        part("name=\"prompt\"".to_owned(), self.text.as_bytes());
        for (position, (media_type, data)) in self.images.iter().enumerate() {
            let extension = media_type.rsplit('/').next().unwrap_or("png");
            part(
                format!(
                    "name=\"image[]\"; filename=\"image-{position}.{extension}\"\r\n\
                     Content-Type: {media_type}"
                ),
                data,
            );
        }
        form.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        form
    }
}

/// The events of a reply.
fn read(bytes: &[u8]) -> DomainResult<Vec<LlmEvent>> {
    let reply: Value = serde_json::from_slice(bytes).map_err(|_| bad_response())?;
    let images = reply
        .get("data")
        .and_then(Value::as_array)
        .filter(|images| !images.is_empty())
        .ok_or_else(bad_response)?;
    let mut events = Vec::new();
    for (index, image) in (0..).zip(images) {
        let data = image
            .get("b64_json")
            .and_then(Value::as_str)
            .and_then(decode)
            .ok_or_else(bad_response)?;
        events.push(LlmEvent::Image { index, data });
    }
    if let Some(usage) = reply.get("usage").filter(|usage| usage.is_object()) {
        events.push(LlmEvent::Usage(served::usage(usage)));
        if let Some(served) = served::cost(usage) {
            events.push(LlmEvent::Served(Box::new(served)));
        }
    }
    events.push(LlmEvent::Finished {
        reason: FinishReason::Stop,
        refusal: None,
    });
    Ok(events)
}

/// The bytes of an image in base64.
pub(crate) fn decode(encoded: &str) -> Option<Bytes> {
    let data = STANDARD.decode(encoded.trim()).ok()?;
    (!data.is_empty()).then(|| Bytes::from(data))
}

/// The bytes of a base64 `data:` URL.
pub(crate) fn decode_url(url: &str) -> Option<Bytes> {
    let (kind, encoded) = url.strip_prefix("data:")?.split_once(',')?;
    kind.ends_with(";base64").then(|| decode(encoded)).flatten()
}
