//! A host protocol fixture for tests/sign-in.test.mjs. No sign-in service or real tokens.

use copilot_plugin::serde_json::Value;
use copilot_plugin::{
    Plugin, commit_secret, elapsed_ms, plugin, read_secret, show_code, sign_in, wait,
};

struct Fixture;

impl Plugin for Fixture {
    const TOOLS: &'static str = "[]";

    async fn call(_: String, _: Value) -> Result<String, String> {
        Err("No tools.".into())
    }
}

plugin!(Fixture);
sign_in!(authorize);

async fn authorize() {
    if read_secret("session").await.is_ok()
        && elapsed_ms().await.is_some()
        && show_code("https://sample.example/device", "TEST-CODE", 300).await
        && wait(5).await
    {
        let _ = commit_secret("session", "fixture").await;
    }
}
