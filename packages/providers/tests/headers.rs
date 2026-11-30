//! A connection's custom headers reach the provider on every request kind (model lists, the
//! Gemini native list, Ollama's details, answers on Chat Completions, Responses, and Messages,
//! and the Responses API probe), never replace the adapter's own headers, and the probe maps
//! the server's answer. The mock listens on loopback over plain `http`, which only a
//! private-scope connection may reach.

use copilot_core::{
    BaseUrl, Dialect, LlmGateway, LlmMessage, LlmPart, LlmRequest, ModelTarget, NetworkScope,
    OpenAiApi, Preset, ProviderId, ProviderKind, ProviderTarget, Role, Secret,
};
use copilot_providers::Gateway;
use copilot_security::{Purpose, clients};
use futures_util::StreamExt;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn gateway() -> Gateway {
    Gateway::new(clients(Purpose::Providers).expect("clients build"))
}

/// The Cloudflare Access pair a gateway behind Access needs.
fn access() -> Vec<(String, Secret)> {
    vec![
        ("CF-Access-Client-Id".to_owned(), Secret::new("id.access")),
        ("CF-Access-Client-Secret".to_owned(), Secret::new("s3cret")),
    ]
}

fn provider(base: &str, kind: ProviderKind, preset: Preset) -> ProviderTarget {
    ProviderTarget {
        provider_id: ProviderId::generate(),
        kind,
        preset,
        api: (kind == ProviderKind::OpenAi).then_some(OpenAiApi::ChatCompletions),
        base_url: BaseUrl::parse(base, NetworkScope::Private).expect("a loopback URL"),
        api_key: Some(Secret::new("sk-test")),
        headers: access(),
        network: NetworkScope::Private,
    }
}

fn model(provider: ProviderTarget) -> ModelTarget {
    let dialect = Dialect::new(provider.kind, provider.preset);
    ModelTarget {
        provider,
        remote_id: "model-1".to_owned(),
        dialect,
        tags: copilot_core::Tags::default(),
    }
}

fn request() -> LlmRequest {
    LlmRequest {
        model: "model-1".to_owned(),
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
        cache_breakpoints: false,
    }
}

/// An event stream that ends at once: enough to send the request.
fn empty_stream() -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/event-stream")
        .set_body_string("")
}

/// Every request the mock received carries the Access pair once, and `auth` (name, value) once.
async fn assert_headers(server: &MockServer, auth: (&str, &str), expected: usize) {
    let requests: Vec<Request> = server.received_requests().await.unwrap_or_default();
    assert_eq!(requests.len(), expected, "requests sent");
    for request in requests {
        let all = |name: &str| -> Vec<String> {
            request
                .headers
                .get_all(name)
                .iter()
                .map(|value| value.to_str().expect("ascii").to_owned())
                .collect()
        };
        let route = request.url.path().to_owned();
        assert_eq!(all("cf-access-client-id"), ["id.access"], "{route}");
        assert_eq!(all("cf-access-client-secret"), ["s3cret"], "{route}");
        assert_eq!(all(auth.0), [auth.1], "{route}");
    }
}

#[tokio::test]
async fn chat_completions_answers_and_the_model_list_carry_the_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": "m" }] })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(empty_stream())
        .mount(&server)
        .await;
    let target = provider(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Preset::Custom,
    );
    let listed = gateway().models(&target).await.expect("listed");
    assert_eq!(listed.len(), 1);
    let stream = gateway()
        .stream(&model(target), request())
        .await
        .expect("sent");
    let _ = stream.collect::<Vec<_>>().await;
    assert_headers(&server, ("authorization", "Bearer sk-test"), 2).await;
}

#[tokio::test]
async fn responses_answers_carry_the_headers() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(empty_stream())
        .mount(&server)
        .await;
    let mut target = provider(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Preset::Custom,
    );
    target.api = Some(OpenAiApi::Responses);
    let stream = gateway()
        .stream(&model(target), request())
        .await
        .expect("sent");
    let _ = stream.collect::<Vec<_>>().await;
    assert_headers(&server, ("authorization", "Bearer sk-test"), 1).await;
}

#[tokio::test]
async fn anthropic_answers_and_the_model_list_carry_the_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [{ "id": "claude-1" }], "has_more": false })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(empty_stream())
        .mount(&server)
        .await;
    let target = provider(&server.uri(), ProviderKind::Anthropic, Preset::Custom);
    gateway().models(&target).await.expect("listed");
    let stream = gateway()
        .stream(&model(target), request())
        .await
        .expect("sent");
    let _ = stream.collect::<Vec<_>>().await;
    assert_headers(&server, ("x-api-key", "sk-test"), 2).await;
}

#[tokio::test]
async fn ollama_details_carry_the_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": "llama4" }] })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/show"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "capabilities": [] })))
        .mount(&server)
        .await;
    let target = provider(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Preset::Ollama,
    );
    gateway().models(&target).await.expect("listed");
    assert_headers(&server, ("authorization", "Bearer sk-test"), 2).await;
}

#[tokio::test]
async fn the_gemini_native_list_carries_the_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1beta/openai/models"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [{ "id": "models/gemini-4" }] })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "models": [] })))
        .mount(&server)
        .await;
    let target = provider(
        &format!("{}/v1beta/openai", server.uri()),
        ProviderKind::OpenAi,
        Preset::Gemini,
    );
    gateway().models(&target).await.expect("listed");
    let requests = server.received_requests().await.unwrap_or_default();
    assert_eq!(requests.len(), 2);
    for request in requests {
        assert_eq!(
            request
                .headers
                .get("cf-access-client-secret")
                .map(|value| value.to_str().unwrap()),
            Some("s3cret"),
            "{}",
            request.url.path()
        );
    }
}

#[tokio::test]
async fn custom_headers_never_replace_the_adapters_own() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    let mut target = provider(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Preset::Custom,
    );
    // Core refuses these names when they are saved; the adapter skips them anyway.
    target
        .headers
        .push(("Authorization".to_owned(), Secret::new("Bearer stolen")));
    target
        .headers
        .push(("Accept".to_owned(), Secret::new("text/html")));
    gateway().models(&target).await.expect("listed");
    assert_headers(&server, ("authorization", "Bearer sk-test"), 1).await;
    let requests = server.received_requests().await.unwrap_or_default();
    assert!(
        requests[0]
            .headers
            .get_all("accept")
            .iter()
            .all(|value| value != "text/html")
    );
}

/// The probe's answer when `/v1/responses` answers `status`.
async fn probe(status: u16) -> Option<bool> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "error": "x" })))
        .expect(1)
        .mount(&server)
        .await;
    let target = provider(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Preset::Custom,
    );
    let answer = gateway().has_responses(&target).await;
    let requests = server.received_requests().await.unwrap_or_default();
    assert_eq!(
        requests[0].body_json::<serde_json::Value>().expect("json"),
        json!({}),
        "an empty body costs no tokens"
    );
    assert_headers(&server, ("authorization", "Bearer sk-test"), 1).await;
    answer
}

#[tokio::test]
async fn the_probe_reads_the_status_of_an_empty_responses_request() {
    assert_eq!(probe(404).await, Some(false));
    assert_eq!(probe(405).await, Some(false));
    assert_eq!(probe(400).await, Some(true));
    assert_eq!(probe(422).await, Some(true));
    for status in [200, 401, 403, 500, 503] {
        assert_eq!(probe(status).await, None, "{status}");
    }
}

#[tokio::test]
async fn the_probe_cannot_tell_when_nothing_answers() {
    // A public connection may not reach the loopback mock: the outbound policy refuses it.
    let server = MockServer::start().await;
    let mut refused = provider(
        &format!("{}/v1", server.uri()),
        ProviderKind::OpenAi,
        Preset::Custom,
    );
    refused.network = NetworkScope::Public;
    assert_eq!(gateway().has_responses(&refused).await, None);
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );

    // Nothing listens on a port that was free a moment ago.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("a free port")
        .local_addr()
        .expect("an address")
        .port();
    let gone = provider(
        &format!("http://127.0.0.1:{port}/v1"),
        ProviderKind::OpenAi,
        Preset::Custom,
    );
    assert_eq!(gateway().has_responses(&gone).await, None);
}
