//! The functions Copilot gives a plugin, and nothing else: no page, no files, no other host.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::poll_fn;
use std::task::Poll;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::server;

mod imports {
    #[link(wasm_import_module = "copilot")]
    unsafe extern "C" {
        /// Sends one MCP message to the server.
        pub fn send(pointer: *const u8, length: usize);
        /// Starts a request of the host; its answer comes to `copilot_answer` with this number.
        pub fn request(pointer: *const u8, length: usize) -> u32;
        /// Milliseconds since 1970.
        pub safe fn now() -> f64;
        /// Fills the bytes with cryptographic randomness.
        pub fn random(pointer: *mut u8, length: usize);
    }
}

thread_local! {
    /// The requests in flight, each with its answer once that is there.
    static ANSWERS: RefCell<HashMap<u32, Option<Value>>> = RefCell::default();
}

/// Forgets its request when the call that waits for it is cancelled.
struct Pending(u32);

impl Drop for Pending {
    fn drop(&mut self) {
        ANSWERS.with_borrow_mut(|answers| answers.remove(&self.0));
    }
}

pub fn allocate(length: usize) -> *mut u8 {
    Box::into_raw(vec![0_u8; length].into_boxed_slice()).cast()
}

/// # Safety
///
/// `pointer` comes from [`allocate`] with the same `length` and is not used again.
pub unsafe fn take(pointer: *mut u8, length: usize) -> Vec<u8> {
    // SAFETY: the caller hands over the allocation that `allocate` leaked.
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pointer, length)) }.into_vec()
}

pub fn answer(request: u32, answer: &[u8]) {
    let answer = serde_json::from_slice(answer).unwrap_or(Value::Null);
    ANSWERS.with_borrow_mut(|answers| {
        if let Some(slot) = answers.get_mut(&request) {
            *slot = Some(answer);
        }
    });
    server::advance();
    crate::sign_in::advance();
}

pub fn send(message: &Value) {
    let line = message.to_string();
    // SAFETY: the host reads the bytes during the call.
    unsafe { imports::send(line.as_ptr(), line.len()) }
}

pub(crate) async fn request(request: Value) -> Result<Value, String> {
    let text = request.to_string();
    // SAFETY: the host reads the bytes during the call.
    let number = unsafe { imports::request(text.as_ptr(), text.len()) };
    ANSWERS.with_borrow_mut(|answers| answers.insert(number, None));
    let pending = Pending(number);
    let mut answer = poll_fn(|_| {
        ANSWERS.with_borrow_mut(|answers| {
            match answers.get_mut(&pending.0).and_then(Option::take) {
                Some(answer) => Poll::Ready(answer),
                None => Poll::Pending,
            }
        })
    })
    .await;
    match answer.get("error").and_then(Value::as_str) {
        Some(error) => Err(error.to_owned()),
        None => Ok(answer["value"].take()),
    }
}

async fn text(asked: Value) -> Result<Option<String>, String> {
    Ok(request(asked).await?.as_str().map(str::to_owned))
}

pub struct HttpRequest<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<&'a [u8]>,
}

pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Calls one of the plugin's `hosts`, or the address the user entered. Redirects are not followed.
pub async fn fetch(call: HttpRequest<'_>) -> Result<HttpResponse, String> {
    let headers: Vec<_> = call
        .headers
        .iter()
        .map(|(name, value)| json!([name, value]))
        .collect();
    let answer = request(json!({
        "type": "fetch",
        "method": call.method,
        "url": call.url,
        "headers": headers,
        "body": call.body.map(|body| STANDARD.encode(body)),
    }))
    .await?;
    let status = answer["status"]
        .as_u64()
        .and_then(|status| status.try_into().ok());
    let body = answer["body"]
        .as_str()
        .and_then(|body| STANDARD.decode(body).ok());
    match (status, body) {
        (Some(status), Some(body)) => Ok(HttpResponse { status, body }),
        _ => Err("The answer could not be read.".to_owned()),
    }
}

/// The address the user entered for the `address` of the plugin's manifest entry.
pub async fn address() -> Result<Option<String>, String> {
    text(json!({"type": "address"})).await
}

/// Reads the plugin's own storage on this device.
pub async fn read(key: &str) -> Result<Option<String>, String> {
    text(json!({"type": "read", "key": key})).await
}

/// Writes the plugin's own storage on this device; `None` deletes the entry.
pub async fn write(key: &str, value: Option<&str>) -> Result<(), String> {
    request(json!({"type": "write", "key": key, "value": value})).await?;
    Ok(())
}

/// Reads a secret from the system's secure storage. A browser keeps secrets until the page closes.
pub async fn read_secret(key: &str) -> Result<Option<String>, String> {
    text(json!({"type": "readSecret", "key": key})).await
}

/// Writes a secret to the system's secure storage; `None` deletes it.
pub async fn write_secret(key: &str, value: Option<&str>) -> Result<(), String> {
    request(json!({"type": "writeSecret", "key": key, "value": value})).await?;
    Ok(())
}

/// Milliseconds since 1970.
pub fn now() -> u64 {
    imports::now() as u64
}

pub fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    // SAFETY: the host writes the bytes during the call.
    unsafe { imports::random(bytes.as_mut_ptr(), LENGTH) }
    bytes
}
