//! A server that is not honest, or that somebody took over.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use copilot_database::DbPool;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::server::{App, Server};
use crate::{assert_same, everything, fill, new_key, unlock};

const SECRET: &str = "Buy the island";

async fn encrypted(server: &Server) -> (App, String) {
    let app = App::new(server).await.register().await;
    fill(&app).await;
    let (recovery_key, body) = new_key(&app, None).await;
    app.done(Method::POST, "/app/encryption", body).await;
    app.wait("on").await;
    (app, recovery_key)
}

/// Writes something, whatever comes of it.
async fn write(app: &App) -> StatusCode {
    let memory = json!({ "content": SECRET });
    app.ask(Method::POST, "/api/memories", memory).await.0
}

/// Restarts the app, which then asks the server about everything, and gives it time.
async fn start_again(app: App) -> App {
    let app = app.restart();
    for _ in 0..10 {
        app.state().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    app
}

/// Only the person ends encryption, and never what the server says about it.
#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_server_cannot_end_encryption(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let (mut app, _) = encrypted(&server).await;
    let before = everything(&app).await;
    let status = app.get("/api/encryption").await;

    for phase in [json!("opened"), json!("sealing"), Value::Null] {
        let mut lie = status.clone();
        lie["phase"] = phase.clone();
        let asked = server.got().len();
        server.lie("/api/encryption", StatusCode::OK, json!({ "data": lie }));
        app = start_again(app).await;
        write(&app).await;
        let got = server.got().split_off(asked);
        for sent in ["/disable", "/seal", "/plain", SECRET] {
            assert!(!got.contains(sent), "{phase}: {sent}");
        }
        server.tell_the_truth();
        app = app.restart();
        app.wait("on").await;
        let memories = app.get("/api/memories").await;
        for memory in memories["items"].as_array().unwrap() {
            if memory["content"] == SECRET {
                let path = format!("/api/memories/{}", memory["id"].as_str().unwrap());
                app.done(Method::DELETE, &path, Value::Null).await;
            }
        }
        assert_same(&everything(&app).await, &before, &phase.to_string());
    }
}

/// The server hides the vault with the key `kid`, and shows `ended` of it, if anything.
fn hide_vault(server: &Server, status: &Value, kid: &Value, ended: Option<&Value>) {
    let missing = json!({ "error": "There is no vault.", "code": "VAULT_MISSING" });
    server.lie("/api/auth/vault", StatusCode::NOT_FOUND, missing);
    let ends = ended.map(|ended| {
        json!({
            "kid": kid, "epoch": ended["epoch"], "seal": ended["retiredSeal"],
            "retiredAt": "2026-12-23T12:00:00Z",
        })
    });
    let ends: Vec<Value> = ends.into_iter().collect();
    let ends = json!({ "items": ends, "total": ends.len() });
    server.lie("/api/auth/vault/retired", StatusCode::OK, ends);
    let mut status = status.clone();
    (status["kid"], status["phase"]) = (Value::Null, Value::Null);
    server.lie("/api/encryption", StatusCode::OK, json!({ "data": status }));
}

/// The app asks the person whether encryption is off, and sends nothing readable.
async fn assert_asks(server: &Server, app: &App) {
    app.wait("unproven").await;
    assert!(!write(app).await.is_success());
    assert!(!server.got().contains(SECRET));
}

/// Waits for a problem in `state`, which is what the person sees of a refusal.
async fn problem(app: &App, state: &str) {
    for _ in 0..200 {
        let shown = app.get("/app/encryption").await;
        if shown["state"] == state && shown["problem"].is_string() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no problem while {state}");
}

/// A server that refuses to start gets no signed end that it could show later.
#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_refused_start_signs_no_end(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let app = App::new(&server).await.register().await;
    fill(&app).await;
    let shares = json!({ "error": "You share tool servers.", "code": "SHARES_TOOL_SERVERS" });
    let seal = "POST /api/encryption/seal";
    server.lie(seal, StatusCode::UNPROCESSABLE_ENTITY, shares);
    let (_, body) = new_key(&app, None).await;
    app.done(Method::POST, "/app/encryption", body).await;
    problem(&app, "turning_on").await;
    assert!(!server.got().contains("retiredSeal"));

    server.tell_the_truth();
    let app = app.restart();
    app.wait("on").await;
    assert!(!server.got().contains("retiredSeal"));

    let status = app.get("/api/encryption").await;
    let kid = app.get("/api/auth/vault").await["kid"].clone();
    hide_vault(&server, &status, &kid, None);
    let app = start_again(app).await;
    assert_asks(&server, &app).await;
    server.tell_the_truth();
    app.restart().wait("on").await;
}

/// The server refuses an end that the person takes back then, keeps it, and shows it later.
async fn show_a_refused_end(pool: DbPool, restarts: bool) {
    let server = Server::start(pool, None).await;
    let (mut app, _) = encrypted(&server).await;
    let status = app.get("/api/encryption").await;
    let kid = app.get("/api/auth/vault").await["kid"].clone();
    let failed = json!({ "error": "Something went wrong.", "code": "INTERNAL_ERROR" });
    let disable = "POST /api/encryption/disable";
    server.lie(disable, StatusCode::INTERNAL_SERVER_ERROR, failed);
    app.done(Method::DELETE, "/app/encryption", Value::Null)
        .await;
    problem(&app, "turning_off").await;
    let got = server.got();
    let ended = got.lines().find(|line| line.contains("retiredSeal"));
    let ended = serde_json::from_str(ended.expect("a signed end")).expect("JSON");
    let stay = "/app/encryption/stay-on";
    app.done(Method::POST, stay, Value::Null).await;

    hide_vault(&server, &status, &kid, Some(&ended));
    if restarts {
        app = start_again(app).await;
    } else {
        app.done(Method::POST, stay, Value::Null).await;
    }
    assert_asks(&server, &app).await;

    // The key is still there.
    server.tell_the_truth();
    app = app.restart();
    app.wait("turning_off").await;
    app.done(Method::POST, "/app/encryption/take-over", Value::Null)
        .await;
    app.wait("off").await;
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_refused_end_proves_nothing_later(pool: DbPool) {
    show_a_refused_end(pool, false).await;
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_refused_end_proves_nothing_after_a_restart(pool: DbPool) {
    show_a_refused_end(pool, true).await;
}

/// Without a server that says whose session it is, nothing goes to it in plaintext.
#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_server_cannot_pretend_that_the_account_is_another_one(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let (mut app, recovery_key) = encrypted(&server).await;
    let refused = json!({ "error": "Sign in first.", "code": "UNAUTHORIZED" });
    let mut other = app.get("/api/auth/me").await;
    other["id"] = json!(Uuid::now_v7());
    let lies = [
        (StatusCode::UNAUTHORIZED, refused),
        (StatusCode::OK, json!({ "data": other })),
    ];
    for (status, body) in lies {
        server.lie("/api/auth/me", status, body);
        app = app.restart();
        assert!(!write(&app).await.is_success());
        assert!(!server.got().contains(SECRET), "{status}");
        server.tell_the_truth();
        app = app.restart();
        app.wait("on").await;
    }

    // After signing out the device still knows that the account was encrypted.
    app.done(Method::POST, "/api/auth/logout", Value::Null)
        .await;
    let missing = json!({ "error": "There is no vault.", "code": "VAULT_MISSING" });
    server.lie("/api/auth/vault", StatusCode::NOT_FOUND, missing);
    app.token.clear();
    app.sign_in().await;
    assert_eq!(app.state().await, "unproven");
    assert!(!write(&app).await.is_success());
    assert!(!server.got().contains(SECRET));
    server.tell_the_truth();
    app = app.restart();
    unlock(&app, "recovery_key", &recovery_key).await;
}

/// Makes the server keep the vault it has now, and say that every change was made.
async fn keep_vault(server: &Server, app: &App) {
    let vault = json!({ "data": app.get("/api/auth/vault").await });
    server.lie("/api/auth/vault", StatusCode::OK, vault);
    for path in [
        "POST /api/auth/vault/rotate",
        "POST /api/encryption/disable",
    ] {
        server.lie(path, StatusCode::NO_CONTENT, Value::Null);
    }
}

/// The app neither uses the vault that the server has, nor sends anything.
async fn assert_refused(server: &Server, app: &App, recovery_key: &str) {
    let (status, answer) = app.ask(Method::GET, "/app/encryption", Value::Null).await;
    assert!(!status.is_success(), "{answer}");
    let old = json!({ "kind": "recovery_key", "secret": recovery_key });
    let (status, _) = app.ask(Method::POST, "/app/encryption/unlock", old).await;
    assert!(!status.is_success());
    assert!(!write(app).await.is_success());
    assert!(!server.got().contains(SECRET));
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_replaced_vault_does_not_come_back(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let (mut app, recovery_key) = encrypted(&server).await;
    let (_, body) = new_key(&app, None).await;
    keep_vault(&server, &app).await;
    // Also when nothing answers after the change.
    let retired = "/api/auth/vault/retired";
    server.lie(retired, StatusCode::BAD_GATEWAY, Value::Null);
    let (status, _) = app.ask(Method::PUT, "/app/encryption/key", body).await;
    assert!(!status.is_success());
    server.tell_the_truth();
    app = app.restart();
    assert_refused(&server, &app, &recovery_key).await;
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_vault_that_ended_does_not_come_back(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let (mut app, recovery_key) = encrypted(&server).await;
    keep_vault(&server, &app).await;
    app.done(Method::DELETE, "/app/encryption", Value::Null)
        .await;
    for _ in 0..400 {
        if server.got().contains("retiredSeal") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    app = start_again(app).await;
    assert_refused(&server, &app, &recovery_key).await;
}
