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
    for path in ["rotate", "disable"] {
        let path = format!("/api/auth/vault/{path}");
        server.lie(&path, StatusCode::NO_CONTENT, Value::Null);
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
        if server.got().contains("/api/auth/vault/disable") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    app = start_again(app).await;
    assert_refused(&server, &app, &recovery_key).await;
}
