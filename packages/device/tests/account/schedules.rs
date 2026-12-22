//! Agents and schedules run on the devices of the account, and the server learns neither who was
//! asked nor what was answered.

use std::time::{Duration, Instant};

use axum::http::Method;
use copilot_database::DbPool;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::server::{App, Server, read};
use crate::{new_key, unlock};

/// Longer than two rounds of the scheduler.
const PATIENCE: Duration = Duration::from_secs(70);

/// Who asks whom for what: what each is told, and what it does then.
const ASKS: [(&str, &str, &str); 2] = [
    ("Plan the trip", "Travel", "Find a train"),
    ("Find a train", "Timetables", "Look it up"),
];

/// A model that hands the work on until somebody knows the answer, and then passes it back.
fn answer(request: &Request) -> ResponseTemplate {
    let body: Value = serde_json::from_slice(&request.body).expect("JSON");
    let last = body["messages"].as_array().and_then(|all| all.last());
    let last = last.expect("a message").to_string();
    let ask = ASKS.iter().find(|(told, ..)| last.contains(told));
    let (delta, reason) = match ask {
        Some((_, who, task)) if !last.contains("17:04") => {
            let arguments = json!({ "specialist": who, "task": task }).to_string();
            let call = json!({
                "index": 0, "id": "call_1", "type": "function",
                "function": { "name": "ask_specialist", "arguments": arguments },
            });
            (json!({ "tool_calls": [call] }), "tool_calls")
        }
        _ => (json!({ "content": "It leaves at 17:04." }), "stop"),
    };
    let chunks = [
        json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": null }] }),
        json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] }),
    ];
    let chunks: String = chunks.map(|chunk| format!("data: {chunk}\n\n")).concat();
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/event-stream")
        .set_body_string(chunks + "data: [DONE]\n\n")
}

async fn provider() -> MockServer {
    let server = MockServer::start().await;
    let models = json!({ "object": "list", "data": [{ "id": "mock-1", "object": "model" }] });
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(models))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(answer)
        .mount(&server)
        .await;
    server
}

/// A project that others hand work to.
async fn specialist(
    app: &App,
    name: &str,
    model: &str,
    tier: &str,
    parent: Option<&str>,
) -> String {
    let body = json!({ "name": name, "defaultModelId": model });
    let project = app.done(Method::POST, "/api/projects", body).await;
    let id = project["id"].as_str().expect("an id").to_owned();
    let mut body = json!({ "tier": tier, "purpose": "Knows trains." });
    if let Some(parent) = parent {
        body["parentId"] = parent.into();
    }
    let uri = format!("/api/projects/{id}/specialist");
    app.done(Method::PUT, &uri, body).await;
    id
}

/// The runs of `schedule` that `app` knows.
async fn runs(app: &App, schedule: &str) -> Vec<Value> {
    let uri = format!("/api/chats?scheduleId={schedule}");
    let chats = app.get(&uri).await;
    chats["items"].as_array().cloned().unwrap_or_default()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn agents_work_on_the_device_and_one_device_runs_a_schedule(pool: DbPool) {
    let provider = provider().await;
    let server = Server::start(pool, Some(&provider.uri())).await;
    let mut laptop = App::new(&server).await.register().await;
    let export_key = laptop.sign_in().await;
    // Due an hour ago for the one, and long enough to be missed for the other.
    let models = laptop.get("/api/models").await;
    let mut schedules = Vec::new();
    for on_missed in ["run", "skip"] {
        let body = json!({
            "name": on_missed, "cron": "0 9 * * *", "timezone": "UTC", "onMissed": on_missed,
            "prompt": "Plan the trip", "modelId": models["items"][0]["id"],
        });
        let schedule = laptop.done(Method::POST, "/api/schedules", body).await;
        schedules.push(schedule["id"].as_str().expect("an id").to_owned());
    }
    sqlx::query("UPDATE schedules SET next_run_at = now() - interval '2 hours'")
        .execute(&server.pool)
        .await
        .expect("two are due");

    let (_, body) = new_key(&laptop, Some(export_key)).await;
    laptop.done(Method::POST, "/app/encryption", body).await;
    laptop.wait("on").await;
    let connection = json!({
        "name": "Mine", "preset": "custom", "baseUrl": format!("{}/v1", provider.uri()),
        "apiKey": "sk-mine",
    });
    laptop
        .done(Method::POST, "/app/connections", connection)
        .await;
    let models = laptop.get("/api/models").await;
    let model = models["items"][0]["id"].as_str().expect("a model");
    for schedule in &schedules {
        let uri = format!("/api/schedules/{schedule}");
        laptop
            .done(Method::PATCH, &uri, json!({ "modelId": model }))
            .await;
    }

    let on = json!({ "specialists": true });
    laptop.done(Method::PATCH, "/api/settings", on).await;
    let agent = specialist(&laptop, "Travel", model, "agent", None).await;
    let expert = specialist(&laptop, "Timetables", model, "expert", Some(&agent)).await;
    let chat = json!({ "modelId": model });
    let chat = laptop.done(Method::POST, "/api/chats", chat).await;
    let uri = format!("/api/chats/{}/messages", chat["id"].as_str().unwrap());
    let ask = json!({ "text": "Plan the trip" }).to_string();
    let answer = laptop.send(Method::POST, &uri, "application/json", ask.into());
    let events = String::from_utf8(read(answer.await).await.to_vec()).expect("text");
    assert!(events.contains("It leaves at 17:04."), "{events}");
    // Each of them worked in a chat of its own.
    for (project, task) in [(&agent, "Find a train"), (&expert, "Look it up")] {
        let chats = laptop.get(&format!("/api/chats?projectId={project}")).await;
        assert_eq!(chats["items"][0]["title"], task, "{chats}");
    }

    let mut phone = App::new(&server).await;
    let export_key = phone.sign_in().await;
    unlock(&phone, "password", &export_key).await;
    let [late, skipped] = &schedules[..] else {
        panic!("two schedules");
    };
    let since = Instant::now();
    let status = async |app: &App, id: &str| {
        let schedule = app.get(&format!("/api/schedules/{id}")).await;
        schedule["lastStatus"].as_str().unwrap_or("none").to_owned()
    };
    while status(&phone, late).await != "ok" || status(&laptop, late).await != "ok" {
        assert!(since.elapsed() < PATIENCE, "nobody ran it");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    // Both have looked for due schedules once more by then.
    tokio::time::sleep(Duration::from_secs(32).saturating_sub(since.elapsed())).await;
    laptop.wait("on").await;
    phone.wait("on").await;
    for app in [&laptop, &phone] {
        assert_eq!(runs(app, late).await.len(), 1);
        assert_eq!(runs(app, skipped).await.len(), 0);
        assert_eq!(status(app, skipped).await, "missed");
    }

    let got = server.got();
    for secret in ["17:04", "Travel", "Timetables", "Find a train", "missed"] {
        assert!(!got.contains(secret), "the server got {secret}");
    }
}
