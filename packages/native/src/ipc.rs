//! What a command reads of a request that carries bytes.

use std::borrow::Cow;

use tauri::ipc::{InvokeBody, Request};

/// The bytes of the request. Android's web view cannot hand over bytes, so there they come as a
/// JSON list of numbers.
pub fn bytes<'a>(request: &'a Request<'_>) -> Result<Cow<'a, [u8]>, String> {
    let list = match request.body() {
        InvokeBody::Raw(bytes) => return Ok(Cow::Borrowed(bytes)),
        InvokeBody::Json(value) => value.as_array(),
    };
    let numbers = list.into_iter().flatten();
    let bytes: Option<Vec<u8>> = numbers
        .map(|number| u8::try_from(number.as_u64()?).ok())
        .collect();
    bytes
        .filter(|_| list.is_some())
        .map(Cow::Owned)
        .ok_or_else(|| "The bytes of the request are missing.".to_owned())
}

pub fn header<'a>(request: &'a Request<'_>, name: &str) -> Option<&'a str> {
    request.headers().get(name)?.to_str().ok()
}
