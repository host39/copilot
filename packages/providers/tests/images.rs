//! The Images API for models that only draw: what each preset is sent, and what comes back.

use bytes::Bytes;
use copilot_core::{
    BaseUrl, Dialect, DomainError, DomainResult, FinishReason, ImageOut, LlmEvent, LlmGateway,
    LlmMessage, LlmPart, LlmRequest, ModelTarget, NetworkScope, OpenAiApi, PartKind, Preset,
    ProviderId, ProviderKind, ProviderTarget, Role, Secret, Usage,
};
use copilot_providers::{Gateway, UNSUPPORTED};
use copilot_security::{Purpose, clients};
use futures_util::StreamExt;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const PICTURE: &str = "iVBORw==";

fn target(server: &MockServer, preset: Preset) -> ModelTarget {
    ModelTarget {
        provider: ProviderTarget {
            provider_id: ProviderId::of_key("test"),
            kind: ProviderKind::OpenAi,
            preset,
            api: Some(OpenAiApi::Responses),
            base_url: BaseUrl::parse(&format!("{}/v1", server.uri()), NetworkScope::Private)
                .expect("a loopback URL"),
            api_key: Some(Secret::new("sk-test")),
            headers: Vec::new(),
            network: NetworkScope::Private,
        },
        remote_id: "gpt-image-2".to_owned(),
        dialect: Dialect::new(ProviderKind::OpenAi, preset),
        tags: copilot_core::Tags::default(),
    }
}

fn message(role: Role, parts: Vec<LlmPart>) -> LlmMessage {
    LlmMessage {
        role,
        parts,
        replay: None,
    }
}

fn text(text: &str) -> LlmPart {
    LlmPart::Text(text.to_owned())
}

fn picture(data: &'static [u8]) -> LlmPart {
    LlmPart::Image {
        media_type: "image/png".to_owned(),
        data: Bytes::from_static(data),
    }
}

/// A second message with `parts`, after a first one that must not be sent.
fn request(parts: Vec<LlmPart>) -> LlmRequest {
    LlmRequest {
        model: "gpt-image-2".to_owned(),
        system: "Be brief.".to_owned(),
        messages: vec![
            message(Role::User, vec![text("An earlier wish")]),
            message(Role::Assistant, vec![text("Done")]),
            message(Role::User, parts),
        ],
        tools: Vec::new(),
        max_output_tokens: 256,
        reasoning: None,
        can_reason: false,
        audio_out: None,
        image_out: Some(ImageOut::Only),
        cache_breakpoints: false,
    }
}

async fn answers(route: &str, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(route))
        .and(header("authorization", "Bearer sk-test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn drawn() -> Value {
    json!({ "data": [{ "b64_json": PICTURE }], "usage": { "input_tokens": 9, "output_tokens": 272 } })
}

async fn open(
    target: &ModelTarget,
    request: LlmRequest,
) -> DomainResult<Vec<DomainResult<LlmEvent>>> {
    let gateway = Gateway::new(clients(Purpose::Providers).expect("clients build"));
    Ok(gateway.stream(target, request).await?.collect().await)
}

async fn draw(target: &ModelTarget, parts: Vec<LlmPart>) -> Vec<LlmEvent> {
    open(target, request(parts))
        .await
        .expect("the stream opens")
        .into_iter()
        .map(|event| event.expect("no failure"))
        .collect()
}

async fn sent(server: &MockServer) -> Request {
    let mut requests = server.received_requests().await.expect("recording");
    assert_eq!(requests.len(), 1);
    requests.remove(0)
}

#[tokio::test]
async fn the_last_message_is_the_prompt_and_the_picture_comes_whole() {
    let server = answers("/v1/images/generations", drawn()).await;
    let events = draw(&target(&server, Preset::OpenAi), vec![text("A cat")]).await;
    assert_eq!(
        events,
        [
            LlmEvent::PartStarted {
                index: 0,
                kind: PartKind::Image,
            },
            LlmEvent::Image {
                index: 0,
                data: Bytes::from_static(b"\x89PNG"),
            },
            LlmEvent::Usage(Usage {
                input_tokens: Some(9),
                output_tokens: Some(272),
                ..Usage::default()
            }),
            LlmEvent::Finished {
                reason: FinishReason::Stop,
                refusal: None,
            },
        ]
    );
    let body: Value = sent(&server).await.body_json().expect("JSON");
    assert_eq!(body, json!({ "model": "gpt-image-2", "prompt": "A cat" }));
}

#[tokio::test]
async fn gemini_is_asked_for_the_bytes() {
    let server = answers("/v1/images/generations", drawn()).await;
    draw(&target(&server, Preset::Gemini), vec![text("A cat")]).await;
    let body: Value = sent(&server).await.body_json().expect("JSON");
    assert_eq!(body["response_format"], "b64_json");
}

#[tokio::test]
async fn images_to_change_go_as_a_form_whose_boundary_nobody_can_guess() {
    let server = answers("/v1/images/edits", drawn()).await;
    let target = target(&server, Preset::Custom);
    draw(&target, vec![picture(b"PNG-1"), text("Make it blue")]).await;
    let request = sent(&server).await;
    let kind = request.headers["content-type"].to_str().expect("text");
    let boundary = kind
        .strip_prefix("multipart/form-data; boundary=")
        .expect("a form");
    assert_eq!(boundary.len(), 32);
    let part = |head: &str, value: &str| {
        format!("--{boundary}\r\nContent-Disposition: form-data; {head}\r\n\r\n{value}\r\n")
    };
    let expected = [
        part("name=\"model\"", "gpt-image-2"),
        part("name=\"prompt\"", "Make it blue"),
        part(
            "name=\"image[]\"; filename=\"image-0.png\"\r\nContent-Type: image/png",
            "PNG-1",
        ),
        format!("--{boundary}--\r\n"),
    ]
    .concat();
    assert_eq!(String::from_utf8_lossy(&request.body), expected);
}

#[tokio::test]
async fn openrouter_takes_images_to_change_as_references() {
    let server = answers("/v1/images/generations", drawn()).await;
    let target = target(&server, Preset::OpenRouter);
    draw(&target, vec![picture(b"\x89PNG"), text("Make it blue")]).await;
    let body: Value = sent(&server).await.body_json().expect("JSON");
    assert_eq!(
        body["input_references"],
        json!([{ "type": "image_url", "image_url": { "url": "data:image/png;base64,iVBORw==" } }])
    );
}

#[tokio::test]
async fn a_message_without_words_never_reaches_the_provider() {
    let server = answers("/v1/images/edits", drawn()).await;
    let error: DomainError = open(
        &target(&server, Preset::OpenAi),
        request(vec![picture(b"PNG")]),
    )
    .await
    .expect_err("refused");
    assert_eq!(error.code(), UNSUPPORTED);
    assert!(server.received_requests().await.expect("list").is_empty());
}

#[tokio::test]
async fn a_link_or_an_unreadable_reply_fails_the_answer() {
    for body in [
        json!({ "data": [{ "url": "https://example.com/cat.png" }] }),
        json!({ "data": [{ "b64_json": "not base64!" }] }),
        json!({ "data": [] }),
        json!({}),
    ] {
        let server = answers("/v1/images/generations", body.clone()).await;
        let events = open(
            &target(&server, Preset::OpenAi),
            request(vec![text("A cat")]),
        )
        .await
        .expect("the stream opens");
        assert!(events.last().expect("an event").is_err(), "{body}");
    }
}

#[tokio::test]
async fn a_refused_request_ends_with_a_readable_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "error": {} })))
        .mount(&server)
        .await;
    let events = open(
        &target(&server, Preset::OpenAi),
        request(vec![text("A cat")]),
    )
    .await
    .expect("the stream opens");
    let error = events.last().expect("an event").as_ref().expect_err("401");
    assert_eq!(error.to_string(), "The provider rejected its API key.");
}
