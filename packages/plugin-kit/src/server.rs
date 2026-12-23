//! The MCP server around a [`Plugin`]: revision 2026-07-28, tools only.

use std::cell::RefCell;
use std::future::Future;
use std::mem;
use std::pin::Pin;
use std::task::{Context, Waker};

use serde_json::{Value, json};

use crate::host;

const REVISION: &str = "2026-07-28";
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

pub trait Plugin: 'static {
    /// The tools as JSON, the same list as `tools` in the plugin's manifest entry. When they
    /// differ, Copilot asks the user to review them again.
    const TOOLS: &'static str;

    /// Runs a tool. The text goes to the model, an error too.
    fn call(name: String, arguments: Value) -> impl Future<Output = Result<String, String>>;
}

struct Call {
    id: Value,
    future: Pin<Box<dyn Future<Output = Result<String, String>>>>,
}

thread_local! {
    static CALLS: RefCell<Vec<Call>> = RefCell::default();
}

pub fn receive<P: Plugin>(line: &[u8]) {
    let Ok(mut message) = serde_json::from_slice::<Value>(line) else {
        return;
    };
    let method = message["method"].as_str().unwrap_or_default().to_owned();
    let mut params = message["params"].take();
    let Some(id) = message.get("id").cloned() else {
        if method == "notifications/cancelled" {
            CALLS.with_borrow_mut(|calls| calls.retain(|call| call.id != params["requestId"]));
            // Another call may have waited for what this one held.
            advance();
        }
        return;
    };
    match method.as_str() {
        "server/discover" => reply(
            &id,
            json!({
                "resultType": "complete",
                "supportedVersions": [REVISION],
                "capabilities": {"tools": {}},
                "ttlMs": 0,
                "cacheScope": "private",
            }),
        ),
        "tools/list" => match serde_json::from_str::<Value>(P::TOOLS) {
            Ok(tools) => reply(
                &id,
                json!({
                    "resultType": "complete",
                    "tools": tools,
                    "ttlMs": 0,
                    "cacheScope": "private",
                }),
            ),
            Err(_) => refuse(&id, INVALID_PARAMS, "The plugin's tools are not JSON."),
        },
        "tools/call" => {
            let Some(name) = params["name"].as_str().map(str::to_owned) else {
                return refuse(&id, INVALID_PARAMS, "The call names no tool.");
            };
            let future = Box::pin(P::call(name, params["arguments"].take()));
            CALLS.with_borrow_mut(|calls| calls.push(Call { id, future }));
            advance();
        }
        _ => refuse(&id, METHOD_NOT_FOUND, "Method not found"),
    }
}

/// Lets every call go on as far as it can, and answers those that finished.
pub fn advance() {
    // An earlier call may have waited for what the finished one held.
    while finish() {}
}

/// Polls every call once; whether one finished.
fn finish() -> bool {
    let mut context = Context::from_waker(Waker::noop());
    let mut calls = CALLS.take();
    let before = calls.len();
    calls.retain_mut(|call| match call.future.as_mut().poll(&mut context) {
        std::task::Poll::Pending => true,
        std::task::Poll::Ready(result) => {
            let (text, failed) = match result {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            reply(
                &call.id,
                json!({
                    "resultType": "complete",
                    "content": [{"type": "text", "text": text}],
                    "isError": failed,
                }),
            );
            false
        }
    });
    let finished = calls.len() < before;
    CALLS.with_borrow_mut(|current| {
        calls.append(current);
        *current = mem::take(&mut calls);
    });
    finished
}

fn reply(id: &Value, result: Value) {
    host::send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn refuse(id: &Value, code: i32, message: &str) {
    host::send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
}
