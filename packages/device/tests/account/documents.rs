//! The search in files and documents of an encrypted account, which only the person's own provider
//! gets to see.

use std::time::Duration;

use axum::body::Bytes;
use axum::http::{Method, StatusCode};
use copilot_database::DbPool;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::server::{App, Server, read};
use crate::{new_key, unlock, upload};

const NOTES: [(&str, &str); 3] = [
    (
        "boiler.txt",
        "The boiler shuts down when the water passes 80 degrees.",
    ),
    (
        "lease.txt",
        "The rent is due by the third working day. The boiler is new.",
    ),
    ("bread.txt", "Let the dough rest overnight and bake it."),
];
const QUESTIONS: [&str; 4] = [
    "When does the boiler shut down?",
    "What is due on a working day",
    "dough",
    "Nothing of the kind",
];

/// Searches the files for a text that starts with "Find", and reads pictures.
struct Answers;

impl Respond for Answers {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = request.body_json().expect("JSON");
        let last = body["messages"].as_array().and_then(|all| all.last());
        let last = last.expect("a message");
        let content = last["content"].to_string();
        let question = last["content"]
            .as_str()
            .and_then(|text| text.strip_prefix("Find: "));
        let (delta, reason) = if let Some(question) = question.filter(|_| last["role"] == "user") {
            let call = json!({ "name": "search_files", "arguments": json!({ "query": question }).to_string() });
            let call = json!({ "index": 0, "id": "call_1", "type": "function", "function": call });
            (json!({ "tool_calls": [call] }), "tool_calls")
        } else if content.contains("image_url") {
            (json!({ "content": "A stopcock on a photo." }), "stop")
        } else {
            (json!({ "content": "Mocked" }), "stop")
        };
        let chunks = [
            json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": null }] }),
            json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] }),
        ];
        let answer = chunks.map(|chunk| format!("data: {chunk}\n\n")).concat();
        ResponseTemplate::new(200)
            .insert_header("content-type", "text/event-stream")
            .set_body_string(answer + "data: [DONE]\n\n")
    }
}

/// Knows that a tap is a valve.
struct Vectors;

impl Respond for Vectors {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = request.body_json().expect("JSON");
        assert_eq!(body.get("dimensions"), None, "nobody knows them here");
        let texts = body["input"].as_array().expect("texts").iter();
        let data = texts.enumerate().map(|(index, text)| {
            let text = text.as_str().unwrap_or_default();
            let is_valve = ["tap", "valve"].iter().any(|word| text.contains(word));
            let vector = if is_valve { [1.0, 0.1] } else { [0.1, 1.0] };
            json!({ "index": index, "embedding": vector })
        });
        ResponseTemplate::new(200).set_body_json(json!({ "data": data.collect::<Vec<_>>() }))
    }
}

async fn provider() -> MockServer {
    let server = MockServer::start().await;
    let models = json!({ "object": "list", "data": [{ "id": "mock-1", "object": "model" }] });
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(models))
        .mount(&server)
        .await;
    for (uri, respond) in [
        (
            "/v1/chat/completions",
            Box::new(Answers) as Box<dyn Respond>,
        ),
        ("/v1/embeddings", Box::new(Vectors)),
    ] {
        let mock = Mock::given(method("POST")).and(path(uri));
        mock.respond_with(move |request: &Request| respond.respond(request))
            .mount(&server)
            .await;
    }
    server
}

/// What the model gets for `question` in `chat`.
async fn found(app: &App, provider: &MockServer, chat: &str, question: &str) -> Value {
    let body = Bytes::from(json!({ "text": format!("Find: {question}") }).to_string());
    let uri = format!("/api/chats/{chat}/messages");
    let answer = app.send(Method::POST, &uri, "application/json", body).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let events = String::from_utf8(read(answer).await.to_vec()).expect("text");
    assert!(events.contains("Mocked"), "{events}");
    let requests = provider.received_requests().await.expect("recorded");
    let last = requests.iter().rev();
    let last = last.filter_map(|request| request.body_json::<Value>().ok());
    let results = last.filter_map(|body| {
        let message = body["messages"].as_array()?.last()?.clone();
        (message["role"] == "tool").then(|| message["content"].clone())
    });
    let result = results.into_iter().next().expect("a result");
    serde_json::from_str(result.as_str().expect("text")).unwrap_or(result)
}

async fn new_chat(app: &App) -> String {
    let models = app.get("/api/models").await;
    let body = json!({ "modelId": models["items"][0]["id"] });
    let chat = app.done(Method::POST, "/api/chats", body).await;
    chat["id"].as_str().expect("an id").to_owned()
}

fn names(found: &Value) -> Vec<&str> {
    let passages = found["passages"].as_array().expect("passages").iter();
    passages
        .filter_map(|passage| passage["file"].as_str())
        .collect()
}

fn texts(found: &Value) -> Vec<(&Value, &Value)> {
    let passages = found["passages"].as_array().into_iter().flatten();
    passages
        .map(|passage| (&passage["file_id"], &passage["text"]))
        .collect()
}

/// Until this device has read the document `file` and given all files to the model for the
/// search.
async fn wait_until_read(app: &App, file: &str) {
    let mut state = Value::Null;
    for _ in 0..300 {
        let left = app.get("/app/background-models").await;
        let (status, file) = app
            .ask(
                Method::GET,
                &format!("/api/files/{file}/reading"),
                Value::Null,
            )
            .await;
        let document = &file["data"]["document"];
        let is_read = document["state"] == "ready" && document["scans"].is_null();
        if status == StatusCode::OK && is_read && left["files"] == 0 {
            return;
        }
        state = json!([left, file]);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("not read: {state}");
}

async fn scanned(provider: &MockServer) -> usize {
    let requests = provider.received_requests().await.expect("recorded");
    let pictures = requests
        .iter()
        .filter(|request| String::from_utf8_lossy(&request.body).contains("image_url"));
    pictures.count()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn documents_are_read_and_searched_on_each_device(pool: DbPool) {
    let provider = provider().await;
    let server = Server::start(pool, Some(&provider.uri())).await;
    let laptop = App::new(&server).await.register().await;
    let on = json!({ "documents": true, "search": true });
    laptop.done(Method::PATCH, "/api/settings", on).await;
    let chat = new_chat(&laptop).await;
    let files = format!("/api/chats/{chat}/files");
    for (name, text) in NOTES {
        upload(&laptop, &files, name, text.as_bytes()).await;
    }
    let mut before = Vec::new();
    for question in QUESTIONS {
        before.push(found(&laptop, &provider, &chat, question).await);
    }
    assert_eq!(names(&before[0])[0], "boiler.txt");

    let (recovery_key, body) = new_key(&laptop, None).await;
    laptop.done(Method::POST, "/app/encryption", body).await;
    laptop.wait("on").await;
    let connection = json!({
        "name": "Mine", "preset": "custom", "baseUrl": format!("{}/v1", provider.uri()),
        "headers": {},
    });
    let connections = "/app/connections";
    laptop.done(Method::POST, connections, connection).await;
    let connections = laptop.get(connections).await;
    let connection = connections["items"][0]["provider"]["key"].clone();
    let models = laptop.get("/api/models").await;
    let model = json!({ "modelId": models["items"][0]["id"] });
    let uri = format!("/api/chats/{chat}");
    laptop.done(Method::PATCH, &uri, model).await;
    for (question, before) in QUESTIONS.iter().zip(&before) {
        let after = found(&laptop, &provider, &chat, question).await;
        assert_eq!(texts(&after), texts(before), "{question}");
    }

    let sent = server.got().len();
    let file = b"%PDF-1.7\n\x0CTurn the valve to the left.\x0C\x0CA lid.";
    let file = upload(&laptop, &files, "manual.pdf", file).await;
    let missing = json!({
        "search": { "connectionId": uuid::Uuid::nil(), "model": "words" }, "scans": null,
    });
    let models = "/app/background-models";
    let (status, body) = laptop.ask(Method::PUT, models, missing).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let both = json!({
        "search": { "connectionId": connection, "model": "words" },
        "scans": { "connectionId": connection, "model": "mock-1" },
    });
    laptop.done(Method::PUT, models, both).await;
    wait_until_read(&laptop, &file).await;
    assert_eq!(scanned(&provider).await, 1);
    let by_meaning = found(&laptop, &provider, &chat, "Which tap?").await;
    assert_eq!(names(&by_meaning)[0], "manual.pdf", "{by_meaning}");
    let by_word = found(&laptop, &provider, &chat, "stopcock").await;
    assert_eq!(by_word["passages"][0]["page"], 2, "{by_word}");
    laptop.wait("on").await;

    // Another device makes the same of it, without asking for the scan again.
    let mut phone = App::new(&server).await;
    phone.sign_in().await;
    unlock(&phone, "recovery_key", &recovery_key).await;
    wait_until_read(&phone, &file).await;
    assert_eq!(scanned(&provider).await, 1);
    for (question, before) in [("Which tap?", by_meaning), ("stopcock", by_word)] {
        let there = found(&phone, &provider, &chat, question).await;
        assert_eq!(names(&there), names(&before), "{question}");
    }

    let got = server.got();
    for word in ["valve", "tap?", "stopcock", "0.1"] {
        assert!(!got[sent..].contains(word), "the server saw {word}");
    }
    let none = json!({ "search": null, "scans": null });
    phone.done(Method::PUT, models, none.clone()).await;
    assert_eq!(phone.get(models).await["models"], none);
}
