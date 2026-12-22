//! Embeddings against a wiremock service, through the hardened outbound clients.
#![cfg(feature = "rag")]

use std::time::Duration;

use copilot_core::{
    BaseUrl, DomainError, DomainResult, EmbeddingGateway, EmbeddingTarget, NetworkScope, OpenAiApi,
    Preset, ProviderId, ProviderKind, ProviderTarget, Secret,
};
use copilot_providers::Gateway;
use copilot_security::{Purpose, clients};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn target(server: &MockServer) -> EmbeddingTarget {
    EmbeddingTarget {
        provider: ProviderTarget {
            provider_id: ProviderId::of_key("test"),
            kind: ProviderKind::OpenAi,
            preset: Preset::Custom,
            api: Some(OpenAiApi::ChatCompletions),
            base_url: BaseUrl::parse(&server.uri(), NetworkScope::Private).expect("loopback"),
            api_key: Some(Secret::new("sk-test")),
            headers: vec![("X-Team".to_owned(), Secret::new("core"))],
            network: NetworkScope::Private,
        },
        model: "gemma".to_owned(),
        dimensions: Some(2),
    }
}

async fn embed(server: &MockServer, texts: usize) -> DomainResult<Vec<Vec<f32>>> {
    let gateway = Gateway::new(clients(Purpose::Providers).expect("clients build"));
    let texts: Vec<String> = (0..texts).map(|text| format!("private {text}")).collect();
    gateway.embed(&target(server), &texts, None).await
}

/// What a server that always answers `response` leads to for two texts.
async fn error(response: ResponseTemplate) -> (DomainError, usize) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(response)
        .mount(&server)
        .await;
    let error = embed(&server, 2).await.expect_err("an error");
    let sent = server.received_requests().await.unwrap_or_default();
    assert!(!error.to_string().contains("private"), "{error}");
    (error, sent.len())
}

fn data(items: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "data": items }))
}

#[tokio::test]
async fn sends_batches_and_puts_the_vectors_in_order() {
    let server = MockServer::start().await;
    let asked = json!({"model": "gemma", "dimensions": 2, "encoding_format": "float"});
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .and(header("authorization", "Bearer sk-test"))
        .and(header("x-team", "core"))
        .and(body_partial_json(asked))
        .respond_with(|request: &Request| {
            let body: Value = request.body_json().expect("JSON");
            let texts = body["input"].as_array().expect("texts");
            let vector = |(index, text): (usize, &Value)| {
                let number = text.as_str().expect("text").trim_start_matches("private ");
                let number: f64 = number.parse().expect("a number");
                json!({"object": "embedding", "index": index, "embedding": [1.0, number]})
            };
            let items: Vec<Value> = texts.iter().enumerate().map(vector).rev().collect();
            data(items.into())
        })
        .expect(3)
        .mount(&server)
        .await;
    let vectors = embed(&server, 70).await.expect("vectors");
    let numbers: Vec<f32> = vectors.iter().map(|vector| vector[1]).collect();
    let expected: Vec<f32> = (0_u8..70).map(f32::from).collect();
    assert_eq!(numbers, expected);
}

#[tokio::test]
async fn refuses_an_answer_that_is_not_one_usable_vector_for_each_text() {
    let item = |index: usize, vector: Value| json!({"index": index, "embedding": vector});
    let good = || item(0, json!([0.1, 0.2]));
    for items in [
        json!([good()]),
        json!([good(), good()]),
        json!([
            good(),
            item(1, json!([0.1, 0.2])),
            item(2, json!([0.1, 0.2]))
        ]),
        json!([good(), item(1, json!([0.0, 0.0]))]),
        json!([good(), item(1, json!([1e99, 0.0]))]),
        json!([good(), item(1, json!([70_000.0, 0.0]))]),
        json!([good(), item(1, json!("AACAPw=="))]),
    ] {
        let (error, _) = error(data(items)).await;
        assert_eq!(error.code(), "PROVIDER_BAD_RESPONSE");
    }
    let long = json!([
        item(0, json!([0.1, 0.2, 0.3])),
        item(1, json!([0.1, 0.2, 0.3]))
    ]);
    let (error, _) = error(data(long)).await;
    let message = error.to_string();
    assert!(
        message.contains("gives 3 numbers for a text, not 2"),
        "{message}"
    );
}

#[tokio::test]
async fn failures_say_what_is_wrong() {
    for (status, code, message) in [
        (400, "PROVIDER_HTTP", "Check dimensions"),
        (401, "PROVIDER_AUTH", "rejected its API key"),
        (404, "PROVIDER_HTTP", "does not have the embedding model"),
        (500, "PROVIDER_HTTP", "HTTP 500"),
    ] {
        let (error, sent) = error(ResponseTemplate::new(status)).await;
        assert_eq!((error.code(), sent), (code, 1));
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[tokio::test]
async fn waits_out_a_short_rate_limit_only() {
    let limited = |seconds: &str| ResponseTemplate::new(429).insert_header("retry-after", seconds);
    let (refused, sent) = error(limited("0")).await;
    assert_eq!((refused.code(), sent), ("PROVIDER_RATE_LIMITED", 3));
    let (refused, sent) = error(limited("60")).await;
    assert_eq!((refused.code(), sent), ("PROVIDER_RATE_LIMITED", 1));

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(limited("0"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(data(json!([{"index": 0, "embedding": [0.1, 0.2]}])))
        .mount(&server)
        .await;
    assert_eq!(embed(&server, 1).await.expect("vectors"), [[0.1, 0.2]]);
}

#[tokio::test]
async fn a_service_that_goes_away_is_an_error() {
    let server = MockServer::start().await;
    let mut away = target(&server);
    drop(server);
    away.provider.base_url =
        BaseUrl::parse("http://127.0.0.1:9", NetworkScope::Private).expect("loopback");
    let gateway = Gateway::new(clients(Purpose::Providers).expect("clients build"));
    let texts = ["private".to_owned()];
    let asked = gateway.embed(&away, &texts, None);
    let error = tokio::time::timeout(Duration::from_secs(20), asked)
        .await
        .expect("answers")
        .expect_err("nobody listens");
    assert_eq!(error.code(), "PROVIDER_UNREACHABLE");
}

#[tokio::test]
async fn a_search_does_not_wait_for_a_slow_service() {
    let server = MockServer::start().await;
    let late = data(json!([])).set_delay(Duration::from_secs(5));
    Mock::given(method("POST"))
        .respond_with(late)
        .mount(&server)
        .await;
    let gateway = Gateway::new(clients(Purpose::Providers).expect("clients build"));
    let texts = ["private".to_owned()];
    let within = Some(Duration::from_millis(50));
    let error = gateway.embed(&target(&server), &texts, within).await;
    assert_eq!(error.expect_err("too late").code(), "PROVIDER_TIMEOUT");
}
