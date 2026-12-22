//! The one way from the page to everything else: an HTTP request as a command
//! (`apps/web/src/native-fetch.ts`). `copilot-device` answers it or sends it to the server.
//!
//! The command answers with the status and the headers. The body follows on a channel, so that a
//! chat streams. The page names the channel in a header, because a command takes either bytes or
//! arguments.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::body::{Body, Bytes};
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderName, Method, Response, Uri};
use copilot_device::Device;
use futures_util::StreamExt;
use serde::Serialize;
use tauri::async_runtime::{JoinHandle, channel, spawn};
use tauri::ipc::{Channel, InvokeResponseBody, JavaScriptChannelId, Request};
use tauri::{Runtime, State, Webview};

use crate::ipc::{bytes, header};

const METHOD: &str = "x-method";
const PATH: &str = "x-path";
const CHANNEL: &str = "x-channel";
/// What the page may say, and the name it uses for it: Tauri keeps `Content-Type` for itself.
const HEADERS: [(&str, HeaderName); 4] = [
    ("authorization", AUTHORIZATION),
    ("x-accept", ACCEPT),
    ("x-type", CONTENT_TYPE),
    ("x-request-id", HeaderName::from_static("x-request-id")),
];

/// The last message of a body: whether all of it came.
const END: &str = "true";
const BROKEN: &str = "false";

/// The start of an answer.
#[derive(Debug, Serialize)]
pub struct Head {
    status: u16,
    headers: Vec<(String, String)>,
}

/// The requests under way, by the id of their channel.
#[derive(Clone, Default)]
pub struct Requests(Arc<Mutex<HashMap<u32, JoinHandle<()>>>>);

impl Requests {
    fn all(&self) -> MutexGuard<'_, HashMap<u32, JoinHandle<()>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stop(&self, id: u32) {
        if let Some(request) = self.all().remove(&id) {
            request.abort();
        }
    }

    /// Ends what a page that is gone asked for.
    pub fn stop_all(&self) {
        for (_, request) in self.all().drain() {
            request.abort();
        }
    }
}

#[tauri::command]
pub async fn api<R: Runtime>(
    webview: Webview<R>,
    device: State<'_, Device>,
    requests: State<'_, Requests>,
    invocation: Request<'_>,
) -> Result<Head, String> {
    let request = read(&invocation)?;
    let id = header(&invocation, CHANNEL).ok_or("The channel is missing.")?;
    let body: Channel = id.parse::<JavaScriptChannelId>()?.channel_on(webview);
    let id = body.id();
    let (sender, mut head) = channel(1);
    {
        let (device, requests) = (device.inner().clone(), requests.inner().clone());
        // Held until the request is in the list, so that it cannot end before.
        let mut all = requests.all();
        let work = {
            let requests = requests.clone();
            async move {
                let response = device.handle(request).await;
                // Nobody waits when the page is gone, and then the body goes nowhere either.
                let _ = sender.send(read_head(&response)).await;
                send(response.into_body(), &body).await;
                requests.all().remove(&id);
            }
        };
        all.insert(id, spawn(work));
    }
    head.recv()
        .await
        .ok_or_else(|| "The request was cancelled.".to_owned())
}

#[tauri::command]
pub fn cancel(requests: State<'_, Requests>, id: u32) {
    requests.stop(id);
}

async fn send(body: Body, page: &Channel) {
    let mut body = body.into_data_stream();
    while let Some(piece) = body.next().await {
        let message = match piece {
            Ok(piece) => InvokeResponseBody::Raw(piece.into()),
            Err(error) => {
                tracing::warn!(error = %error, "native.api.body.failed");
                // The page is gone when this fails, as below.
                let _ = page.send(InvokeResponseBody::Json(BROKEN.to_owned()));
                return;
            }
        };
        if page.send(message).is_err() {
            return;
        }
    }
    let _ = page.send(InvokeResponseBody::Json(END.to_owned()));
}

fn read_head(response: &Response<Body>) -> Head {
    let headers = response.headers().iter();
    let headers = headers.filter_map(|(name, value)| {
        let value = value.to_str().ok()?;
        Some((name.as_str().to_owned(), value.to_owned()))
    });
    Head {
        status: response.status().as_u16(),
        headers: headers.collect(),
    }
}

fn read(invocation: &Request<'_>) -> Result<axum::http::Request<Bytes>, String> {
    let method: Method = header(invocation, METHOD)
        .and_then(|method| method.parse().ok())
        .ok_or("The method of the request is missing.")?;
    let path: Uri = header(invocation, PATH)
        .filter(|path| path.starts_with('/'))
        .and_then(|path| path.parse().ok())
        .ok_or("The path of the request is missing.")?;
    let mut request = axum::http::Request::builder().method(method).uri(path);
    for (name, real) in HEADERS {
        if let Some(value) = invocation.headers().get(name) {
            request = request.header(real, value);
        }
    }
    let body = Bytes::from(bytes(invocation)?.into_owned());
    request.body(body).map_err(|error| error.to_string())
}
