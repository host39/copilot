//! A LiteLLM proxy in front of each answer protocol (Chat Completions, Responses, Messages): the
//! turn's tags go out as one `x-litellm-tags` header on every answer request (and none without
//! tags), and the answer reports the allow-listed routing headers first, then the model the
//! body names, the token counts (cached ones included), and the body's cost; a refused answer
//! still reports the routing headers before its error. Every answer request to an own server
//! asks for the cost in a streamed answer's usage (`x-litellm-include-cost-in-streaming-usage:
//! true`); a hosted provider never gets that header. The mock listens on loopback over plain
//! `http`, which only a private-scope connection may reach.

use copilot_core::{
    BaseUrl, Dialect, DomainResult, LlmEvent, LlmGateway, LlmMessage, LlmPart, LlmRequest,
    ModelTarget, NetworkScope, OpenAiApi, Preset, ProviderId, ProviderKind, ProviderTarget, Role,
    Routing, Secret, Served, Tags, Usage,
};
use copilot_providers::Gateway;
use copilot_security::{Purpose, clients};
use futures_util::StreamExt;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn gateway() -> Gateway {
    Gateway::new(clients(Purpose::Providers).expect("clients build"))
}

fn target(base: &str, kind: ProviderKind, api: Option<OpenAiApi>, tags: &[&str]) -> ModelTarget {
    with_preset(base, kind, Preset::Custom, api, tags)
}

fn with_preset(
    base: &str,
    kind: ProviderKind,
    preset: Preset,
    api: Option<OpenAiApi>,
    tags: &[&str],
) -> ModelTarget {
    let tags: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
    ModelTarget {
        provider: ProviderTarget {
            provider_id: ProviderId::of_key("test"),
            kind,
            preset,
            api,
            base_url: BaseUrl::parse(base, NetworkScope::Private).expect("a loopback URL"),
            api_key: Some(Secret::new("sk-test")),
            headers: Vec::new(),
            network: NetworkScope::Private,
        },
        remote_id: "gpt-requested".to_owned(),
        dialect: Dialect::new(kind, preset),
        tags: Tags::parse(&tags).expect("valid tags"),
    }
}

fn request() -> LlmRequest {
    LlmRequest {
        model: "gpt-requested".to_owned(),
        system: String::new(),
        messages: vec![LlmMessage {
            role: Role::User,
            parts: vec![LlmPart::Text("Hello".to_owned())],
            replay: None,
        }],
        tools: Vec::new(),
        max_output_tokens: 64,
        reasoning: None,
        can_reason: false,
        audio_out: None,
        image_out: None,
        cache_breakpoints: false,
    }
}

/// An event stream of `events` (name, data) with LiteLLM's response headers.
fn proxied(events: &[(Option<&str>, Value)], done: bool) -> ResponseTemplate {
    let mut body = String::new();
    for (name, data) in events {
        if let Some(name) = name {
            body.push_str(&format!("event: {name}\n"));
        }
        body.push_str(&format!("data: {data}\n\n"));
    }
    if done {
        body.push_str("data: [DONE]\n\n");
    }
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/event-stream")
        .insert_header("x-litellm-call-id", "call-7f3a")
        .insert_header("x-litellm-model-id", "deployment-2")
        .insert_header(
            "x-litellm-model-api-base",
            "https://api.upstream.example/v1?key=x",
        )
        .insert_header("x-litellm-model-group", "gpt-requested")
        .insert_header("x-litellm-attempted-fallbacks", "1")
        .insert_header("x-litellm-attempted-retries", "0")
        .insert_header("x-litellm-overhead-duration-ms", "3.5")
        .insert_header("x-litellm-response-duration-ms", "412.25")
        .insert_header("x-litellm-response-cost", "0.0001")
        .insert_header("x-litellm-key-spend", "99.5")
        .set_body_string(body)
}

/// The routing report every proxied answer starts with.
fn routing() -> Served {
    Served {
        model: None,
        cost: Some(0.0001),
        routing: Routing {
            call_id: Some("call-7f3a".to_owned()),
            model_id: Some("deployment-2".to_owned()),
            api_base: Some("https://api.upstream.example".to_owned()),
            model_group: Some("gpt-requested".to_owned()),
            routed_to: None,
            attempted_fallbacks: Some(1),
            attempted_retries: Some(0),
            fallback_reason: None,
            overhead_ms: Some(3.5),
            duration_ms: Some(412.25),
        },
    }
}

async fn answer(target: &ModelTarget) -> Vec<LlmEvent> {
    gateway()
        .stream(target, request())
        .await
        .expect("sent")
        .map(|event| event.expect("no failure"))
        .collect()
        .await
}

fn served(events: &[LlmEvent]) -> Vec<Served> {
    events
        .iter()
        .filter_map(|event| match event {
            LlmEvent::Served(served) => Some((**served).clone()),
            _ => None,
        })
        .collect()
}

fn usage(events: &[LlmEvent]) -> Usage {
    let mut usage = Usage::default();
    for event in events {
        if let LlmEvent::Usage(reported) = event {
            usage.merge(*reported);
        }
    }
    usage
}

fn model(name: &str) -> Served {
    Served {
        model: Some(name.to_owned()),
        ..Served::default()
    }
}

fn cost(value: f64) -> Served {
    Served {
        cost: Some(value),
        ..Served::default()
    }
}

/// The tags each request carried, one entry per request.
async fn sent_tags(server: &MockServer) -> Vec<Vec<String>> {
    let requests: Vec<Request> = server.received_requests().await.unwrap_or_default();
    requests
        .iter()
        .map(|request| {
            request
                .headers
                .get_all("x-litellm-tags")
                .iter()
                .map(|value| value.to_str().expect("ascii").to_owned())
                .collect()
        })
        .collect()
}

/// The `x-litellm-include-cost-in-streaming-usage` value each request carried, one entry per
/// request (`None` without the header).
async fn sent_cost(server: &MockServer) -> Vec<Option<String>> {
    let requests: Vec<Request> = server.received_requests().await.unwrap_or_default();
    requests
        .iter()
        .map(|request| {
            request
                .headers
                .get("x-litellm-include-cost-in-streaming-usage")
                .map(|value| value.to_str().expect("ascii").to_owned())
        })
        .collect()
}

fn chat_completions() -> ResponseTemplate {
    proxied(
        &[
            (
                None,
                json!({ "model": "gpt-served", "choices": [{ "index": 0, "delta": { "content": "Hi" } }] }),
            ),
            (
                None,
                json!({ "model": "gpt-served", "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] }),
            ),
            (
                None,
                json!({
                    "model": "gpt-served",
                    "choices": [],
                    "usage": {
                        "prompt_tokens": 120,
                        "completion_tokens": 8,
                        "prompt_tokens_details": { "cached_tokens": 100 },
                        "completion_tokens_details": { "reasoning_tokens": 3 },
                        "cost": 0.00042,
                    },
                }),
            ),
        ],
        true,
    )
}

#[tokio::test]
async fn chat_completions_sends_tags_and_reports_how_it_was_served() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(chat_completions())
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let events = answer(&target(
        &base,
        ProviderKind::OpenAi,
        Some(OpenAiApi::ChatCompletions),
        &["restricted", "team:a"],
    ))
    .await;
    assert_eq!(
        served(&events),
        [routing(), model("gpt-served"), cost(0.00042)],
        "headers first, the model once, then the body's cost"
    );
    assert!(matches!(events[0], LlmEvent::Served(_)));
    let usage = usage(&events);
    assert_eq!(usage.input_tokens, Some(120));
    assert_eq!(usage.cache_read_tokens, Some(100));
    assert_eq!(usage.reasoning_tokens, Some(3));
    answer(&target(
        &base,
        ProviderKind::OpenAi,
        Some(OpenAiApi::ChatCompletions),
        &[],
    ))
    .await;
    assert_eq!(
        sent_tags(&server).await,
        [vec!["restricted,team:a".to_owned()], Vec::new()]
    );
    assert_eq!(
        sent_cost(&server).await,
        [Some("true".to_owned()), Some("true".to_owned())],
        "an own server is asked for the streamed cost, with tags or without"
    );
}

#[tokio::test]
async fn responses_sends_tags_and_reports_how_it_was_served() {
    let server = MockServer::start().await;
    let response = |status: &str, usage: Value| json!({ "id": "resp_1", "status": status, "model": "gpt-served", "output": [], "usage": usage });
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(proxied(
            &[
                (
                    Some("response.created"),
                    json!({ "type": "response.created", "response": response("in_progress", Value::Null) }),
                ),
                (
                    Some("response.output_item.added"),
                    json!({
                        "type": "response.output_item.added",
                        "output_index": 0,
                        "item": { "type": "message", "id": "msg_1", "role": "assistant", "content": [] },
                    }),
                ),
                (
                    Some("response.output_text.delta"),
                    json!({ "type": "response.output_text.delta", "output_index": 0, "content_index": 0, "delta": "Hi" }),
                ),
                (
                    Some("response.completed"),
                    json!({
                        "type": "response.completed",
                        "response": response("completed", json!({
                            "input_tokens": 90,
                            "input_tokens_details": { "cached_tokens": 64 },
                            "output_tokens": 5,
                            "output_tokens_details": { "reasoning_tokens": 2 },
                            "cost": 0.0003,
                        })),
                    }),
                ),
            ],
            false,
        ))
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let events = answer(&target(
        &base,
        ProviderKind::OpenAi,
        Some(OpenAiApi::Responses),
        &["restricted"],
    ))
    .await;
    assert_eq!(
        served(&events),
        [routing(), model("gpt-served"), cost(0.0003)]
    );
    let usage = usage(&events);
    assert_eq!(usage.input_tokens, Some(90));
    assert_eq!(usage.cache_read_tokens, Some(64));
    assert_eq!(usage.reasoning_tokens, Some(2));
    assert_eq!(sent_tags(&server).await, [vec!["restricted".to_owned()]]);
    assert_eq!(sent_cost(&server).await, [Some("true".to_owned())]);
}

#[tokio::test]
async fn messages_sends_tags_and_reports_how_it_was_served() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(proxied(
            &[
                (
                    Some("message_start"),
                    json!({
                        "type": "message_start",
                        "message": {
                            "id": "msg_1",
                            "type": "message",
                            "role": "assistant",
                            "model": "claude-served",
                            "content": [],
                            "usage": {
                                "input_tokens": 10,
                                "cache_read_input_tokens": 200,
                                "cache_creation_input_tokens": 30,
                                "output_tokens": 1,
                            },
                        },
                    }),
                ),
                (
                    Some("content_block_start"),
                    json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
                ),
                (
                    Some("content_block_delta"),
                    json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Hi" } }),
                ),
                (
                    Some("content_block_stop"),
                    json!({ "type": "content_block_stop", "index": 0 }),
                ),
                (
                    Some("message_delta"),
                    json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 4 } }),
                ),
                (Some("message_stop"), json!({ "type": "message_stop" })),
            ],
            false,
        ))
        .mount(&server)
        .await;
    let events = answer(&target(
        &server.uri(),
        ProviderKind::Anthropic,
        None,
        &["restricted", "team:a"],
    ))
    .await;
    assert_eq!(served(&events), [routing(), model("claude-served")]);
    let usage = usage(&events);
    assert_eq!(
        usage.input_tokens,
        Some(240),
        "uncached plus cache reads and writes"
    );
    assert_eq!(usage.cache_read_tokens, Some(200));
    assert_eq!(usage.cache_write_tokens, Some(30));
    assert_eq!(usage.output_tokens, Some(4));
    assert_eq!(
        sent_tags(&server).await,
        [vec!["restricted,team:a".to_owned()]]
    );
    assert_eq!(sent_cost(&server).await, [Some("true".to_owned())]);
}

#[tokio::test]
async fn a_hosted_provider_is_never_asked_for_the_streamed_cost() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(chat_completions())
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    for preset in [Preset::OpenRouter, Preset::OpenAi, Preset::Ollama] {
        answer(&with_preset(
            &base,
            ProviderKind::OpenAi,
            preset,
            Some(OpenAiApi::ChatCompletions),
            &["restricted"],
        ))
        .await;
    }
    assert_eq!(sent_cost(&server).await, [None, None, None]);
    assert_eq!(
        sent_tags(&server).await,
        vec![vec!["restricted".to_owned()]; 3],
        "tags still go to every connection"
    );
}

#[tokio::test]
async fn a_server_without_litellm_headers_reports_only_the_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(format!(
                    "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                    json!({ "model": "gpt-4o-2024", "choices": [{ "index": 0, "delta": { "content": "Hi" } }] }),
                    json!({ "model": "gpt-4o-2024", "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] }),
                )),
        )
        .mount(&server)
        .await;
    let events = answer(&target(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Some(OpenAiApi::ChatCompletions),
        &[],
    ))
    .await;
    assert_eq!(served(&events), [model("gpt-4o-2024")]);
}

#[tokio::test]
async fn a_refused_answer_reports_the_routing_headers_before_its_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("content-type", "application/json")
                .insert_header("retry-after", "3")
                .insert_header("x-litellm-call-id", "call-429")
                .insert_header("x-litellm-model-group", "gpt-requested")
                .insert_header("x-litellm-attempted-retries", "2")
                .insert_header("x-litellm-attempted-fallbacks", "1")
                .insert_header("x-litellm-fallback-reason", "rate limited")
                .set_body_json(
                    json!({ "error": { "message": "Rate limit reached for the team key." } }),
                ),
        )
        .mount(&server)
        .await;
    let base = format!("{}/v1", server.uri());
    let events: Vec<DomainResult<LlmEvent>> = gateway()
        .stream(
            &target(
                &base,
                ProviderKind::OpenAi,
                Some(OpenAiApi::ChatCompletions),
                &["restricted"],
            ),
            request(),
        )
        .await
        .expect("the refusal comes as events")
        .collect()
        .await;
    assert_eq!(events.len(), 2, "the report, then the error");
    let Ok(LlmEvent::Served(served)) = &events[0] else {
        panic!("a report first: {events:?}");
    };
    assert_eq!(
        served.routing,
        Routing {
            call_id: Some("call-429".to_owned()),
            model_group: Some("gpt-requested".to_owned()),
            attempted_fallbacks: Some(1),
            attempted_retries: Some(2),
            fallback_reason: Some("rate limited".to_owned()),
            ..Routing::default()
        }
    );
    let error = events[1].as_ref().expect_err("then the error");
    assert_eq!(error.code(), "PROVIDER_RATE_LIMITED");
    assert_eq!(
        error.to_string(),
        "The provider is rate limiting requests. Try again in 3 seconds."
    );
    assert!(
        !error.to_string().contains("team key"),
        "the body is never echoed"
    );
}

#[tokio::test]
async fn a_refused_answer_without_litellm_headers_fails_before_streaming() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(429).insert_header("x-request-id", "req-1"))
        .mount(&server)
        .await;
    let refused = gateway()
        .stream(
            &target(&server.uri(), ProviderKind::Anthropic, None, &[]),
            request(),
        )
        .await;
    let Err(error) = refused else {
        panic!("an error before any event");
    };
    assert_eq!(error.code(), "PROVIDER_RATE_LIMITED");
}
