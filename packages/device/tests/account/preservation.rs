//! A replacement installation at the saved address, even one that reuses a user's UUID.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use chrono::DateTime;
use copilot_core::{SettingsRepository, SystemClock, UserId, UserSettings};
use copilot_database::DbPool;
use copilot_device::store::Store;
use copilot_device::{MemoryStore, SecretStore};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::new_key;
use crate::server::{App, Server};

#[derive(Default)]
struct Keyring {
    values: MemoryStore,
    touched: Mutex<Vec<String>>,
}

impl SecretStore for Keyring {
    fn read(&self, name: &str) -> Option<String> {
        self.touched.lock().unwrap().push(name.to_owned());
        self.values.read(name)
    }

    fn write(&self, name: &str, value: &str) -> bool {
        self.touched.lock().unwrap().push(name.to_owned());
        self.values.write(name, value)
    }

    fn delete(&self, name: &str) {
        self.touched.lock().unwrap().push(name.to_owned());
        self.values.delete(name);
    }
}

fn snapshot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(folder)
        .unwrap()
        .map(|file| {
            let path = file.unwrap().path();
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_new_installation_at_the_same_url_leaves_the_previous_generation_alone(pool: DbPool) {
    let server = Server::start(pool, None).await;
    let mut app = App::new(&server).await.register().await;
    let id = app.get("/api/auth/me").await["id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let user = UserId::new(id);
    let root = app.folder.path().join("app");
    let old = root.join("accounts");
    fs::create_dir(&old).unwrap();
    let keyring = Arc::new(Keyring::default());
    app.secrets = keyring.clone();
    let previous = Uuid::now_v7();
    for legacy in [previous, id] {
        keyring.values.write(&legacy.to_string(), "earlier key");
        fs::write(old.join(format!("{legacy}.json")), b"earlier metadata").unwrap();
    }
    fs::write(old.join("last.json"), json!(previous).to_string()).unwrap();
    for file in Store::files(&old.join(format!("{previous}.db"))) {
        fs::write(file, b"earlier store").unwrap();
    }
    let path = old.join(format!("{id}.db"));
    let key = [7; 32];
    let store = Store::new(&path, &key, user, Arc::new(SystemClock)).unwrap();
    let then = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
    let pending = UserSettings::empty(user, then).with_instructions("Earlier work", then);
    SettingsRepository::save(&store, &pending).await.unwrap();
    drop(store);
    let before = snapshot(&old);
    // Drop the empty folder created by the test's registration step.
    fs::remove_dir(root.join("accounts-v2")).unwrap();

    app.token = "earlier-session".to_owned();
    let mut app = app.restart();
    assert_eq!(app.get("/app").await["server"], server.address);
    let (status, _) = app.ask(Method::GET, "/api/auth/me", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    app.token.clear();
    app.done(Method::PUT, "/app", json!({"server":server.address}))
        .await;
    app.sign_in().await;
    app.wait("off").await;
    assert!(
        !app.get("/api/settings")
            .await
            .to_string()
            .contains("Earlier work")
    );
    let (_, body) = new_key(&app, None).await;
    app.done(Method::POST, "/app/encryption", body).await;
    app.wait("on").await;
    let current = root.join("accounts-v2").join(format!("{id}.db"));

    // A hidden vault has no signed retirement, even if the device has the right key.
    let missing = json!({"code": "VAULT_MISSING", "error": "There is no vault."});
    server.lie("/api/auth/vault", StatusCode::NOT_FOUND, missing.clone());
    let mut app = app.restart();
    app.wait("unproven").await;
    let (_, refusal) = app
        .ask(Method::POST, "/app/encryption/believe-off", Value::Null)
        .await;
    assert_eq!(refusal["code"], "VAULT_REFUSED");
    assert!(current.is_file());

    // A missing keyring and a server without a vault cannot authorize deleting this store.
    server.tell_the_truth();
    app.secrets = Arc::new(MemoryStore::default());
    let app = app.restart();
    app.wait("locked").await;
    server.lie("/api/auth/vault", StatusCode::NOT_FOUND, missing);
    let mut app = app.restart();
    app.wait("unproven").await;
    let (_, refusal) = app
        .ask(Method::POST, "/app/encryption/believe-off", Value::Null)
        .await;
    assert_eq!(refusal["code"], "DEVICE_STORE_UNAVAILABLE");
    app.done(Method::POST, "/api/auth/logout", Value::Null)
        .await;
    assert!(current.is_file());

    server.tell_the_truth();
    app.secrets = keyring.clone();
    app.token.clear();
    let mut app = app.restart();
    app.sign_in().await;
    app.wait("on").await;
    assert!(
        !app.get("/api/settings")
            .await
            .to_string()
            .contains("Earlier work")
    );
    app.done(Method::POST, "/api/auth/logout", Value::Null)
        .await;
    assert!(!current.exists());
    assert!(!server.got().contains("Earlier work"));
    assert_eq!(snapshot(&old), before);
    let names = keyring.touched.lock().unwrap().clone();
    assert!(
        names
            .iter()
            .any(|name| name == &format!("accounts-v2-{id}"))
    );
    assert!(names.iter().all(|name| name.starts_with("accounts-v2-")));
    for legacy in [previous, id] {
        assert_eq!(
            keyring.values.read(&legacy.to_string()).as_deref(),
            Some("earlier key")
        );
    }
    let store = Store::open(&path, &key, user, Arc::new(SystemClock)).unwrap();
    assert_eq!(
        SettingsRepository::get(&store, user).await.unwrap(),
        Some(pending)
    );
    assert_eq!(store.standing("previous").await.unwrap().waiting, 1);
}
