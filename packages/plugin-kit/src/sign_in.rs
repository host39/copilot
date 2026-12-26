//! A private settings action. No argument, reply or error goes through MCP.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Waker};

use serde_json::json;

use crate::host::request;

type Action = Pin<Box<dyn Future<Output = ()>>>;

thread_local! {
    static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
}

pub fn start(action: impl Future<Output = ()> + 'static) {
    ACTION.set(Some(Box::pin(async move {
        action.await;
        let _ = request(json!({"type":"signInEnd"})).await;
    })));
    advance();
}

pub(crate) fn advance() {
    if let Some(mut action) = ACTION.take()
        && action
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    {
        ACTION.set(Some(action));
    }
}

/// Show the public verification page and user code once. Never pass the device code or a token.
/// Returns false if the host refuses the destination or the user has already canceled.
pub async fn show_code(uri: &str, user_code: &str, expires_in: u32) -> bool {
    request(json!({"type":"showCode","uri":uri,"code":user_code,"seconds":expires_in}))
        .await
        .is_ok_and(|value| value == true)
}

/// Monotonic milliseconds since this private settings action started, while still active.
/// Record a reading before the initial request and subtract it before converting to seconds.
/// Stop if the host returns no reading.
pub async fn elapsed_ms() -> Option<u64> {
    request(json!({"type":"elapsedMs"})).await.ok()?.as_u64()
}

/// Pause between polls. On false, cancel the outstanding authorization at the server.
pub async fn wait(seconds: u32) -> bool {
    request(json!({"type":"wait","seconds":seconds}))
        .await
        .is_ok_and(|value| value == true)
}

/// Save the verified session once. Read the previous secret before starting the flow.
/// On false, revoke the new session without changing the existing one.
pub async fn commit_secret(key: &str, value: &str) -> bool {
    request(json!({"type":"commitSecret","key":key,"value":value}))
        .await
        .is_ok_and(|value| value == true)
}
