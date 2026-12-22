//! Request id: reuse the caller's `X-Request-Id` or generate one, expose it through [`current`]
//! to logs, error bodies, and handlers for the rest of the request, and echo it on the response.
//!
//! A generated id is also written into the request's `X-Request-Id` header, because
//! rsauth's router and guard read the id from there for their error bodies and logs. Run
//! this layer outside them.

use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use uuid::Uuid;

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Longest caller-supplied id we accept; longer values are replaced with a fresh one.
const MAX_LENGTH: usize = 128;

/// A caller-supplied id lands in logs and error bodies, so only letters, digits, `.`, `_`, and `-`
/// pass; anything else is replaced with a fresh id.
fn acceptable(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_LENGTH
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

tokio::task_local! {
    static CURRENT: String;
}

pub async fn request_id(mut request: Request, next: Next) -> Response {
    let supplied = request
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| acceptable(value))
        .map(str::to_owned);
    let id = match supplied {
        Some(id) => id,
        None => {
            let id = Uuid::new_v4().to_string();
            let value = HeaderValue::from_str(&id).expect("a UUID is a valid header value");
            request.headers_mut().insert(REQUEST_ID_HEADER, value);
            id
        }
    };

    let header = HeaderValue::from_str(&id).ok();
    let mut response = CURRENT.scope(id, next.run(request)).await;
    if let Some(value) = header {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    response
}

/// The current request id, when called inside a request handled by [`request_id`].
pub fn current() -> Option<String> {
    CURRENT.try_with(Clone::clone).ok()
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    use super::*;

    fn app() -> Router {
        Router::new()
            .route("/", get(|| async { current().unwrap_or_default() }))
            .route(
                "/header",
                get(|headers: axum::http::HeaderMap| async move {
                    headers[&REQUEST_ID_HEADER]
                        .to_str()
                        .expect("ascii")
                        .to_owned()
                }),
            )
            .layer(axum::middleware::from_fn(request_id))
    }

    #[tokio::test]
    async fn writes_a_generated_id_into_the_request_header() {
        let request = Request::builder()
            .uri("/header")
            .header(REQUEST_ID_HEADER, "x".repeat(MAX_LENGTH + 1))
            .body(Body::empty())
            .expect("request");
        let response = app().oneshot(request).await.expect("response");
        let echoed = response.headers()[REQUEST_ID_HEADER]
            .to_str()
            .expect("ascii")
            .to_owned();
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .expect("body");
        assert_eq!(body, echoed.as_bytes(), "handlers behind see the same id");
        assert!(
            Uuid::parse_str(&echoed).is_ok(),
            "an overlong id is replaced"
        );
    }

    #[tokio::test]
    async fn echoes_the_incoming_header() {
        let request = Request::builder()
            .uri("/")
            .header(REQUEST_ID_HEADER, "ray-1")
            .body(Body::empty())
            .expect("request");
        let response = app().oneshot(request).await.expect("response");
        assert_eq!(response.headers()[REQUEST_ID_HEADER], "ray-1");
    }

    #[test]
    fn refuses_ids_that_could_forge_a_log_line() {
        assert!(acceptable("ray-1_a.B"));
        for id in ["", "a b", "a\"b", "a=b", "<b>"] {
            assert!(!acceptable(id), "{id}");
        }
    }

    #[tokio::test]
    async fn generates_an_id_when_missing() {
        let request = Request::builder()
            .uri("/")
            .body(Body::empty())
            .expect("request");
        let response = app().oneshot(request).await.expect("response");
        let header = response.headers()[REQUEST_ID_HEADER]
            .to_str()
            .expect("ascii");
        assert!(Uuid::parse_str(header).is_ok());
    }
}
