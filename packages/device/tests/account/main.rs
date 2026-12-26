//! The whole way of an encrypted account: two apps, and the real server between them.

mod documents;
mod lies;
mod preservation;
mod schedules;
mod server;
mod tools;

use std::time::Duration;

use axum::body::Bytes;
use axum::http::{Method, StatusCode};
use copilot_database::DbPool;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::server::{App, Server, read};
use crate::tools::Tools;

const PASSPHRASE: &str = "seven blue whales sing";
/// What a person sees of their data.
const LISTS: [&str; 7] = [
    "/api/personas",
    "/api/tool-servers",
    "/api/schedules",
    "/api/settings",
    "/api/memories",
    "/api/chats",
    "/api/plugins",
];

/// A provider with the model `mock-1`, which always says the same.
async fn provider() -> MockServer {
    let server = MockServer::start().await;
    let models = json!({ "object": "list", "data": [{ "id": "mock-1", "object": "model" }] });
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(models))
        .mount(&server)
        .await;
    let answer = [
        json!({ "choices": [{ "index": 0, "delta": { "content": "Mocked" }, "finish_reason": null }] }),
        json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] }),
    ];
    let answer: String = answer.map(|chunk| format!("data: {chunk}\n\n")).concat();
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(answer + "data: [DONE]\n\n"),
        )
        .mount(&server)
        .await;
    server
}

async fn everything(app: &App) -> Vec<Value> {
    let mut all = Vec::new();
    for list in LISTS {
        all.push(app.get(list).await);
    }
    all
}

/// Compares list by list, so that a failure names the one that differs.
#[track_caller]
fn assert_same(left: &[Value], right: &[Value], when: &str) {
    for ((list, left), right) in LISTS.iter().zip(left).zip(right) {
        assert_eq!(left, right, "{list} {when}");
    }
}

/// Asks `model` in a new chat and waits for the answer.
async fn chat(app: &App, model: &str, text: &str) -> String {
    let body = json!({ "modelId": model });
    let chat = app.done(Method::POST, "/api/chats", body).await;
    let id = chat["id"].as_str().expect("an id").to_owned();
    let body = Bytes::from(json!({ "text": text }).to_string());
    let uri = format!("/api/chats/{id}/messages");
    let answer = app.send(Method::POST, &uri, "application/json", body).await;
    assert!(answer.status().is_success(), "{:?}", read(answer).await);
    let events = String::from_utf8(read(answer).await.to_vec()).expect("text");
    assert!(events.contains("Mocked"), "{events}");
    id
}

async fn upload(app: &App, uri: &str, name: &str, content: &[u8]) -> String {
    let mut body = format!(
        "--edge\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(content);
    body.extend_from_slice(b"\r\n--edge--\r\n");
    let kind = "multipart/form-data; boundary=edge";
    let answer = app.send(Method::POST, uri, kind, body.into()).await;
    let answer: Value = serde_json::from_slice(&read(answer).await).expect("JSON");
    answer["data"]["id"].as_str().expect("a file").to_owned()
}

/// Gives the account one of everything that can be made without a provider.
async fn fill(app: &App) -> (String, String) {
    let persona = json!({ "name": "Secret plans", "instructions": "Whisper." });
    let persona = app.done(Method::POST, "/api/personas", persona).await;
    let files = format!("/api/personas/{}/files", persona["id"].as_str().unwrap());
    let file = upload(app, &files, "plan.txt", b"the plan").await;
    let server = json!({
        "name": "Tracker", "url": "https://tracker.example/mcp",
        "authMode": "headers", "headers": { "X-Key": "tracker-token" },
    });
    app.done(Method::POST, "/api/tool-servers", server).await;
    let memory = json!({ "content": "Likes tea" });
    app.done(Method::POST, "/api/memories", memory).await;
    (files, file)
}

async fn new_key(app: &App, export_key: Option<String>) -> (String, Value) {
    let made = app
        .done(Method::POST, "/app/encryption/recovery-key", Value::Null)
        .await;
    let recovery_key = made["recoveryKey"].as_str().expect("a key").to_owned();
    let mut body = json!({ "recoveryKey": recovery_key, "passphrase": PASSPHRASE });
    if let Some(key) = export_key {
        body["exportKey"] = key.into();
    }
    (recovery_key, body)
}

async fn plaintext(pool: &DbPool) -> i64 {
    let sql = "SELECT (SELECT count(*) FROM personas) + (SELECT count(*) FROM file_contents) \
         + (SELECT count(*) FROM tool_servers) + (SELECT count(*) FROM chats) \
         + (SELECT count(*) FROM messages)";
    let count = sqlx::query_scalar(sql).fetch_one(pool).await;
    count.expect("a count")
}

async fn content(app: &App, file: &str) -> Bytes {
    let uri = format!("/api/files/{file}/content");
    read(app.send(Method::GET, &uri, "", Bytes::new()).await).await
}

async fn unlock(app: &App, kind: &str, secret: &str) {
    let body = json!({ "kind": kind, "secret": secret });
    app.done(Method::POST, "/app/encryption/unlock", body).await;
    app.wait("on").await;
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn password_proofs_preserve_session(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let mut app = App::new(&server).await.register().await;
    // Only the fresh session returned by RSAuth is used for logout.
    let prove = async |app: &mut App| {
        let original = app.token.clone();
        let key = app.sign_in().await;
        app.done(Method::POST, "/api/auth/logout", Value::Null)
            .await;
        app.token = original;
        key
    };
    let key = prove(&mut app).await;
    let (_, body) = new_key(&app, Some(key)).await;
    app.done(Method::POST, "/app/encryption", body).await;
    app.wait("on").await;

    // More unlocks than the default lockout threshold of five.
    for _ in 0..6 {
        let key = prove(&mut app).await;
        assert_eq!(app.state().await, "on", "the app session stayed open");
        unlock(&app, "password", &key).await;
    }
    let sessions = app.get("/api/auth/sessions").await;
    assert_eq!(sessions["total"], 1);
    assert_eq!(sessions["items"][0]["current"], true);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn an_account_is_encrypted_used_on_two_devices_and_opened_again(pool: DbPool) {
    let provider = provider().await;
    let server = Server::start(pool, Some(&provider.uri())).await;
    let mut laptop = App::new(&server).await.register().await;
    assert_eq!(laptop.state().await, "off");
    let (files, file) = fill(&laptop).await;
    let models = laptop.get("/api/models").await;
    let model = models["items"][0]["id"].as_str().expect("a model");
    let old_chat = chat(&laptop, model, "Before").await;
    let before = everything(&laptop).await;

    let export_key = laptop.sign_in().await;
    let (recovery_key, body) = new_key(&laptop, Some(export_key)).await;
    laptop.done(Method::POST, "/app/encryption", body).await;
    laptop.wait("on").await;
    assert_same(&everything(&laptop).await, &before, "after turning on");
    assert_eq!(plaintext(&server.pool).await, 0);
    assert_eq!(&content(&laptop, &file).await[..], b"the plan");
    let me = laptop.get("/api/auth/me").await;
    assert_eq!(me["username"], "alice");

    // The account brings its own AI.
    let models = laptop.get("/api/models").await;
    assert_eq!(models["items"], json!([]), "none of the operator's");
    let connection = json!({
        "name": "Mine", "preset": "custom", "baseUrl": format!("{}/v1", provider.uri()),
        "apiKey": "sk-mine", "headers": { "X-Team": "core" },
    });
    laptop
        .done(Method::POST, "/app/connections", connection)
        .await;
    let connections = laptop.get("/app/connections").await;
    let connection = &connections["items"][0];
    assert_eq!(connection["provider"]["hasApiKey"], true, "{connections}");
    assert_eq!(connection["provider"]["headerNames"], json!(["X-Team"]));
    let models = laptop.get("/api/models").await;
    let model = models["items"][0]["id"].as_str().expect("a model");
    let own_model = model;
    let new_chat = chat(&laptop, own_model, "After").await;
    laptop.wait("on").await;

    // Another device has nothing until it is unlocked.
    let mut phone = App::new(&server).await;
    let export_key = phone.sign_in().await;
    assert_eq!(phone.state().await, "locked");
    let (status, body) = phone.ask(Method::GET, "/api/personas", Value::Null).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "ENCRYPTION_REQUIRED");
    let wrong = json!({ "kind": "passphrase", "secret": "seven blue whales" });
    let (status, _) = phone
        .ask(Method::POST, "/app/encryption/unlock", wrong)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    unlock(&phone, "password", &export_key).await;
    assert_same(
        &everything(&phone).await,
        &everything(&laptop).await,
        "on the phone",
    );
    assert_eq!(&content(&phone, &file).await[..], b"the plan");
    for chat in [&old_chat, &new_chat] {
        let uri = format!("/api/chats/{chat}/messages");
        let messages = phone.get(&uri).await;
        assert_eq!(messages, laptop.get(&uri).await);
        assert!(messages.to_string().contains("Mocked"));
    }
    // The connection and its key came along, and its model has the same id.
    chat(&phone, own_model, "From the phone").await;
    let notes = upload(&phone, &files, "notes.txt", &[b'a'; 200_000]).await;
    phone.wait("on").await;

    // A new key: the other device is locked out until it is unlocked again.
    let (new_recovery_key, body) = new_key(&phone, None).await;
    phone.done(Method::PUT, "/app/encryption/key", body).await;
    phone.wait("on").await;
    laptop = laptop.restart();
    assert_eq!(laptop.state().await, "locked");
    let old = json!({ "kind": "recovery_key", "secret": recovery_key });
    let (status, _) = laptop
        .ask(Method::POST, "/app/encryption/unlock", old)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    unlock(&laptop, "recovery_key", &new_recovery_key).await;
    assert_eq!(content(&laptop, &notes).await.len(), 200_000);
    assert_eq!(&content(&laptop, &file).await[..], b"the plan");
    assert_same(
        &everything(&laptop).await,
        &everything(&phone).await,
        "after a new key",
    );

    let mut sealed = everything(&laptop).await;
    laptop
        .done(Method::DELETE, "/app/encryption", Value::Null)
        .await;
    laptop.wait("off").await;
    // The account's own connections end with encryption, and with them the models of its chats.
    for list in &mut sealed {
        for item in list
            .get_mut("items")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if item["modelId"] == *own_model {
                item["modelId"] = Value::Null;
            }
        }
    }
    assert_same(&everything(&laptop).await, &sealed, "after turning off");
    assert_eq!(&content(&laptop, &file).await[..], b"the plan");
    assert_eq!(content(&laptop, &notes).await.len(), 200_000);
    assert!(plaintext(&server.pool).await > 0);
    // The phone holds a key and wants the person's word.
    phone = phone.restart();
    assert_eq!(phone.state().await, "unproven");
    phone
        .done(Method::POST, "/app/encryption/believe-off", Value::Null)
        .await;
    assert_eq!(phone.state().await, "off");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_tool_server_is_signed_in_to_on_one_device_and_used_on_two(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let tools = Tools::start().await;
    let mut laptop = App::new(&server).await.register().await;
    let export_key = laptop.sign_in().await;
    let (_, body) = new_key(&laptop, Some(export_key)).await;
    laptop.done(Method::POST, "/app/encryption", body).await;
    laptop.wait("on").await;

    let body = json!({
        "name": "Tickets", "url": format!("{}/mcp", tools.address), "authMode": "oauth",
    });
    let created = laptop.done(Method::POST, "/api/tool-servers", body).await;
    let uri = format!("/api/tool-servers/{}", created["id"].as_str().unwrap());
    let start = format!("{uri}/oauth/start");
    let started = laptop.done(Method::POST, &start, json!({})).await;
    let back = tools.agree(started["authorizationUrl"].as_str().unwrap());
    let visit = async |url: url::Url| reqwest::get(url).await.expect("a page").text().await;
    let mut forged = back.clone();
    forged.set_query(Some("state=other&code=the-code"));
    assert!(visit(forged).await.unwrap().contains("Sign-In Expired"));
    let page = visit(back.clone()).await.unwrap();
    assert!(page.contains("Signed In"), "{page}");
    let stored = laptop.get(&uri).await;
    assert_eq!(stored["oauth"]["state"], "signed_in", "{stored}");
    assert_eq!(stored["oauth"]["redirectUri"], Value::Null);
    let test = format!("{uri}/test");
    let tested = laptop.done(Method::POST, &test, Value::Null).await;
    assert_eq!(tested["server"]["tools"][0]["name"], "search", "{tested}");
    laptop.wait("on").await;
    assert_eq!(plaintext(&server.pool).await, 0);

    let mut phone = App::new(&server).await;
    let export_key = phone.sign_in().await;
    unlock(&phone, "password", &export_key).await;
    tools.revoke();
    laptop.done(Method::POST, &test, Value::Null).await;
    laptop.wait("on").await;
    // The phone still has the old token, whose refresh token was used.
    phone.done(Method::POST, &test, Value::Null).await;
    assert_eq!(tools.refreshes(), 1);
    tools.revoke();
    phone.done(Method::POST, &test, Value::Null).await;
    phone.wait("on").await;
    laptop.done(Method::POST, &test, Value::Null).await;
    assert_eq!(tools.refreshes(), 2);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn who_shares_a_tool_server_is_told_and_keeps_everything(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let app = App::new(&server).await.register().await;
    fill(&app).await;
    let before = everything(&app).await;
    let id = before[1]["items"][0]["id"].as_str().expect("a server");
    let access = format!("/api/tool-servers/{id}/access");
    let mut body = json!({ "audience": "everyone", "credentials": "shared", "userIds": [] });
    app.done(Method::PUT, &access, body.clone()).await;
    let (_, key) = new_key(&app, None).await;
    let refused = app.ask(Method::POST, "/app/encryption", key).await;
    assert_eq!(refused.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.1["code"], "SHARES_TOOL_SERVERS");
    assert_eq!(app.state().await, "off");
    body["audience"] = Value::Null;
    app.done(Method::PUT, &access, body).await;
    assert_same(&everything(&app).await, &before, "after the refusal");
    let (_, key) = new_key(&app, None).await;
    app.done(Method::POST, "/app/encryption", key).await;
    app.wait("on").await;
}

/// Waits until encryption is off. When it ended before the app started, the person says so.
async fn wait_off(app: &App) {
    for _ in 0..400 {
        let state = app.state().await;
        if state == "off" {
            break;
        }
        if state == "unproven" {
            let path = "/app/encryption/believe-off";
            app.ask(Method::POST, path, Value::Null).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    app.wait("off").await;
}

/// Whatever request or answer gets lost, encryption is turned on and off completely.
#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_lost_request_does_no_harm(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let mut app = App::new(&server).await.register().await;
    let (_, file) = fill(&app).await;
    let before = everything(&app).await;
    for is_answer in [false, true] {
        for number in 1.. {
            server.lose(number, is_answer);
            loop {
                let (recovery_key, _) = new_key(&app, None).await;
                let body = json!({ "recoveryKey": recovery_key });
                app.ask(Method::POST, "/app/encryption", body).await;
                if app.state().await != "off" {
                    break;
                }
            }
            app = app.restart();
            app.wait("on").await;
            let on = server.count();
            let when = format!("on, {number}");
            assert_same(&everything(&app).await, &before, &when);
            assert_eq!(plaintext(&server.pool).await, 0, "on, {number}");

            server.lose(number, is_answer);
            loop {
                let path = "/app/encryption";
                let (status, _) = app.ask(Method::DELETE, path, Value::Null).await;
                if status.is_success() {
                    break;
                }
            }
            app = app.restart();
            wait_off(&app).await;
            let when = format!("off, {number}");
            assert_same(&everything(&app).await, &before, &when);
            assert_eq!(&content(&app, &file).await[..], b"the plan");
            if number > on.max(server.count()) {
                break;
            }
        }
    }
}
