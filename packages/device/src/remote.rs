//! The server the person connected to.

use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::header::{
    ACCEPT, AUTHORIZATION, CONNECTION, CONTENT_TYPE, HeaderName, TRANSFER_ENCODING,
};
use axum::http::{Request, Response};
use copilot_core::BoxError;
use copilot_middleware::REQUEST_ID_HEADER;
use futures_util::StreamExt;
use futures_util::stream::{Stream, unfold};
use reqwest::Client;
use url::Url;

use crate::error::{Answer, DeviceError};

/// Until an answer starts, and between two pieces of it. The server writes something to an open
/// stream more often than that.
const TIMEOUT: Duration = Duration::from_secs(150);
/// Encryption on or off, where the server moves everything the person has.
const LONG_TIMEOUT: Duration = Duration::from_secs(16 * 60);
/// What the window may tell the server.
const HEADERS: [HeaderName; 5] = [
    ACCEPT,
    AUTHORIZATION,
    CONTENT_TYPE,
    KEY_ID,
    REQUEST_ID_HEADER,
];
/// The key a file is sealed with.
pub const KEY_ID: HeaderName = HeaderName::from_static("x-key-id");

pub struct Remote(Client);

impl Remote {
    pub fn new(name: &'static str) -> Result<Self, BoxError> {
        Ok(Self(copilot_security::server_client(name)?))
    }

    /// Sends the request to the same path under `server`.
    pub async fn send(&self, server: &Url, request: Request<Bytes>) -> Answer<Response<Body>> {
        let (parts, body) = request.into_parts();
        let path = parts.uri.path_and_query().map_or("/", |path| path.as_str());
        let is_long = ["/api/encryption/seal", "/api/encryption/open"]
            .iter()
            .any(|start| path.starts_with(start));
        let limit = if is_long { LONG_TIMEOUT } else { TIMEOUT };
        let url = format!("{}{path}", server.as_str().trim_end_matches('/'));
        let mut remote = self.0.request(parts.method, url).body(body);
        for name in HEADERS {
            if let Some(value) = parts.headers.get(&name) {
                remote = remote.header(name, value);
            }
        }
        let answer = tokio::time::timeout(limit, remote.send()).await;
        let answer = answer
            .map_err(|_| DeviceError::Unreachable("no answer in time".to_owned()))?
            .map_err(|error| DeviceError::Unreachable(cause(&error)))?;
        if matches!(answer.status().as_u16(), 502..=504)
            && !is_json(answer.headers().get(CONTENT_TYPE))
        {
            // The proxy in front of the server. Copilot's own answers of this kind are JSON.
            return Err(DeviceError::Unreachable(answer.status().to_string()));
        }
        let (status, mut headers) = (answer.status(), answer.headers().clone());
        headers.remove(CONNECTION);
        headers.remove(TRANSFER_ENCODING);
        let mut response = Response::new(Body::from_stream(in_time(answer.bytes_stream())));
        *response.status_mut() = status;
        *response.headers_mut() = headers;
        Ok(response)
    }
}

fn is_json(kind: Option<&axum::http::HeaderValue>) -> bool {
    kind.and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.starts_with("application/json"))
}

/// The most telling error below a `reqwest` one, which itself repeats the address.
fn cause(error: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

/// Ends the body with an error when the server stops in the middle of it.
fn in_time(
    body: impl Stream<Item = reqwest::Result<Bytes>> + Send + 'static,
) -> impl Stream<Item = Result<Bytes, BoxError>> + Send {
    unfold(Some(Box::pin(body)), async |body| {
        let mut body = body?;
        match tokio::time::timeout(TIMEOUT, body.next()).await {
            Ok(Some(Ok(piece))) => Some((Ok(piece), Some(body))),
            Ok(Some(Err(error))) => Some((Err(error.into()), None)),
            Ok(None) => None,
            Err(late) => Some((Err(late.into()), None)),
        }
    })
}
