//! The extra mounts: a server without the Responses API (`/chat-only`), a gateway behind
//! Cloudflare Access (`/access`), and how `POST /v1/responses` answers the empty body Copilot
//! probes with.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use mockllm::{ACCESS_ID, ACCESS_SECRET};
use serde_json::json;

use crate::common::{KEY, send};

fn post(uri: &str) -> axum::http::request::Builder {
    Request::post(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"))
}

fn json_body(value: &serde_json::Value) -> Body {
    Body::from(value.to_string())
}

#[tokio::test]
async fn an_empty_responses_body_is_validated_like_openai() {
    let body = json!({});
    let answer = send(post("/v1/responses").body(json_body(&body)).unwrap()).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.body);
    assert_eq!(answer.json()["error"]["code"], "missing_required_parameter");
}

#[tokio::test]
async fn chat_only_has_no_responses_api() {
    let body = json!({});
    let probe = send(
        post("/chat-only/v1/responses")
            .body(json_body(&body))
            .unwrap(),
    )
    .await;
    assert_eq!(probe.status, StatusCode::NOT_FOUND);

    let list = send(
        Request::get("/chat-only/v1/models")
            .header("authorization", format!("Bearer {KEY}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert_eq!(list.json()["data"].as_array().map(Vec::len), Some(3));

    let chat = json!({
        "model": "fake-chat",
        "messages": [{ "role": "user", "content": "hello" }],
    });
    let answer = send(
        post("/chat-only/v1/chat/completions")
            .body(json_body(&chat))
            .unwrap(),
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
}

#[tokio::test]
async fn access_needs_both_service_token_headers() {
    let list = |id: Option<&str>, secret: Option<&str>| {
        let mut request =
            Request::get("/access/v1/models").header("authorization", format!("Bearer {KEY}"));
        if let Some(id) = id {
            request = request.header("CF-Access-Client-Id", id);
        }
        if let Some(secret) = secret {
            request = request.header("CF-Access-Client-Secret", secret);
        }
        request.body(Body::empty()).unwrap()
    };
    assert_eq!(send(list(None, None)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        send(list(Some(ACCESS_ID), None)).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(list(Some(ACCESS_ID), Some("wrong"))).await.status,
        StatusCode::FORBIDDEN
    );
    let answer = send(list(Some(ACCESS_ID), Some(ACCESS_SECRET))).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);

    let body = json!({});
    let probe = send(
        post("/access/v1/responses")
            .header("CF-Access-Client-Id", ACCESS_ID)
            .header("CF-Access-Client-Secret", ACCESS_SECRET)
            .body(json_body(&body))
            .unwrap(),
    )
    .await;
    assert_eq!(
        probe.status,
        StatusCode::BAD_REQUEST,
        "the Responses API is there"
    );
}
