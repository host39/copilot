//! The LiteLLM mount (`/litellm`): LiteLLM's routing headers, the upstream's model name, cached
//! tokens, and a cost on every answer format (on a stream only when the request asks for it with
//! `x-litellm-include-cost-in-streaming-usage: true`), and the request's tags echoed back.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use mockllm::litellm::{API_BASE, HEADER_COST, MODEL_ID, STREAM_COST, cost};
use serde_json::{Value, json};

use crate::common::{Answer, KEY, send};

async fn post(uri: &str, anthropic: bool, tags: Option<&str>, body: Value) -> Answer {
    send_with(uri, anthropic, tags, false, body).await
}

/// `post`, asking for the cost in a streamed answer's usage when `priced`.
async fn send_with(
    uri: &str,
    anthropic: bool,
    tags: Option<&str>,
    priced: bool,
    body: Value,
) -> Answer {
    let mut request = Request::post(uri).header("content-type", "application/json");
    if priced {
        request = request.header(STREAM_COST, "true");
    }
    request = if anthropic {
        request
            .header("x-api-key", KEY)
            .header("anthropic-version", "2026-10-21")
    } else {
        request.header("authorization", format!("Bearer {KEY}"))
    };
    if let Some(tags) = tags {
        request = request.header("x-litellm-tags", tags);
    }
    send(request.body(Body::from(body.to_string())).unwrap()).await
}

fn assert_headers(answer: &Answer, requested: &str) {
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert!(
        answer
            .header("x-litellm-call-id")
            .is_some_and(|id| id.starts_with("litellm-"))
    );
    assert_eq!(answer.header("x-litellm-model-id"), Some(MODEL_ID));
    assert_eq!(answer.header("x-litellm-model-api-base"), Some(API_BASE));
    assert_eq!(answer.header("x-litellm-model-group"), Some(requested));
    assert_eq!(answer.header("x-litellm-attempted-fallbacks"), Some("1"));
    assert_eq!(answer.header("x-litellm-attempted-retries"), Some("0"));
    assert_eq!(answer.header("x-litellm-response-cost"), Some(HEADER_COST));
    assert!(answer.header("x-litellm-overhead-duration-ms").is_some());
    assert!(answer.header("x-litellm-response-duration-ms").is_some());
}

#[tokio::test]
async fn chat_completions_streams_through_the_proxy_with_usage_and_cost() {
    let answer = send_with(
        "/litellm/v1/chat/completions",
        false,
        Some("restricted,team:a"),
        true,
        json!({
            "model": "fake-chat",
            "stream": true,
            "messages": [{ "role": "user", "content": "tags" }],
        }),
    )
    .await;
    assert_headers(&answer, "fake-chat");
    assert_eq!(answer.header("x-litellm-tags"), Some("restricted,team:a"));
    let chunks = answer.chunks();
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk["model"] == "upstream/fake-chat")
    );
    let text: String = chunks
        .iter()
        .filter_map(|chunk| chunk.pointer("/choices/0/delta/content")?.as_str())
        .collect();
    assert_eq!(text, "Tags: restricted,team:a");
    let usage = &chunks.last().expect("a usage chunk")["usage"];
    let prompt = usage["prompt_tokens"].as_u64().expect("prompt tokens");
    let output = usage["completion_tokens"].as_u64().expect("output tokens");
    assert_eq!(
        usage["prompt_tokens_details"]["cached_tokens"],
        prompt.div_ceil(2)
    );
    assert_eq!(usage["cost"], json!(cost(prompt, output)));
    assert!(answer.body.ends_with("data: [DONE]\n\n"), "{}", answer.body);
}

#[tokio::test]
async fn a_stream_reports_its_cost_only_when_asked() {
    let answer = post(
        "/litellm/v1/chat/completions",
        false,
        None,
        json!({
            "model": "fake-chat",
            "stream": true,
            "messages": [{ "role": "user", "content": "hello" }],
        }),
    )
    .await;
    assert_headers(&answer, "fake-chat");
    let chunks = answer.chunks();
    let usage = &chunks.last().expect("a usage chunk")["usage"];
    assert!(usage["prompt_tokens"].as_u64().is_some(), "{usage}");
    assert!(
        usage["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .is_some()
    );
    assert_eq!(
        usage.get("cost"),
        None,
        "no cost without the request header"
    );
}

#[tokio::test]
async fn responses_and_whole_answers_name_the_upstream_model() {
    let answer = send_with(
        "/litellm/v1/responses",
        false,
        None,
        true,
        json!({ "model": "fake-chat", "stream": true, "store": false, "input": "tags" }),
    )
    .await;
    assert_headers(&answer, "fake-chat");
    let completed = answer
        .chunks()
        .into_iter()
        .find(|event| event["type"] == "response.completed")
        .expect("completed");
    assert_eq!(completed["response"]["model"], "upstream/fake-chat");
    assert!(completed["response"]["usage"]["cost"].as_f64().is_some());
    let text = completed["response"]["output"][0]["content"][0]["text"].clone();
    assert_eq!(text, "Tags: none");

    let whole = post(
        "/litellm/v1/chat/completions",
        false,
        None,
        json!({ "model": "fake-chat", "messages": [{ "role": "user", "content": "hello" }] }),
    )
    .await;
    assert_headers(&whole, "fake-chat");
    let body = whole.json();
    assert_eq!(body["model"], "upstream/fake-chat");
    assert!(
        body["usage"]["cost"].as_f64().is_some(),
        "a whole answer carries its cost unasked"
    );

    let unasked = post(
        "/litellm/v1/responses",
        false,
        None,
        json!({ "model": "fake-chat", "stream": true, "store": false, "input": "hello" }),
    )
    .await;
    let completed = unasked
        .chunks()
        .into_iter()
        .find(|event| event["type"] == "response.completed")
        .expect("completed");
    assert_eq!(completed["response"]["usage"].get("cost"), None);
}

#[tokio::test]
async fn anthropic_answers_report_cached_tokens() {
    let answer = post(
        "/litellm/v1/messages",
        true,
        Some("restricted"),
        json!({
            "model": "fake-chat",
            "max_tokens": 64,
            "stream": true,
            "messages": [{ "role": "user", "content": "tags" }],
        }),
    )
    .await;
    assert_headers(&answer, "fake-chat");
    let start = answer
        .chunks()
        .into_iter()
        .find(|event| event["type"] == "message_start")
        .expect("message_start");
    assert_eq!(start["message"]["model"], "upstream/fake-chat");
    let usage = &start["message"]["usage"];
    assert_eq!(usage["cache_read_input_tokens"], usage["input_tokens"]);
    let text: String = answer
        .chunks()
        .iter()
        .filter_map(|event| event.pointer("/delta/text")?.as_str())
        .collect();
    assert_eq!(text, "Tags: restricted");
}

#[tokio::test]
async fn failures_pass_through_without_litellm_headers() {
    let answer = post(
        "/litellm/v1/chat/completions",
        false,
        None,
        json!({ "model": "fake-chat", "messages": [{ "role": "user", "content": "failed 429" }] }),
    )
    .await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer.header("x-litellm-call-id"), None);
    let tags = post(
        "/v1/chat/completions",
        false,
        Some("plain"),
        json!({ "model": "fake-chat", "messages": [{ "role": "user", "content": "tags" }] }),
    )
    .await;
    assert_eq!(
        tags.header("x-litellm-call-id"),
        None,
        "only the /litellm mount"
    );
    assert_eq!(
        tags.json()["choices"][0]["message"]["content"],
        "Tags: plain"
    );
}
