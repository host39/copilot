//! A closed database and its remembered session, without a reachable server.

use super::*;

use std::fs;

use copilot_core::SystemClock;
use copilot_core::testing::ScriptedReader;
use serde_json::json;
use tempfile::TempDir;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::MemoryStore;

const KEY: StoreKey = [7; 32];

async fn offline(created: bool) -> (TempDir, MockServer, Arc<Encryption>, Account) {
    let folder = tempfile::tempdir().unwrap();
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let remote = Arc::new(Remote::new("Copilot for Tests").unwrap());
    let client = Client::new(
        Arc::clone(&remote),
        server.uri().parse().unwrap(),
        HeaderValue::from_static("Bearer mine"),
    );
    let encryption = Encryption::new(
        remote,
        Arc::new(MemoryStore::default()),
        Arc::new(ScriptedReader::default()),
        folder.path().to_owned(),
        Arc::new(SystemClock),
    );
    let user = UserId::new(Uuid::now_v7());
    let account = Account {
        user,
        client,
        state: RwLock::new(State::Unknown),
    };
    if created {
        let store = Store::new(
            &encryption.database(user),
            &KEY,
            user,
            Arc::new(SystemClock),
        )
        .unwrap();
        store
            .set_note(PERSON, json!({"data":{"id":user.uuid()}}))
            .await
            .unwrap();
        drop(store);
    }
    JsonFile::new(folder.path().join("last.json"))
        .write(&user.uuid())
        .unwrap();
    let ring = Ring::new(Keys::generate(&mut OsRandom), &[]);
    encryption.remember(&account, &ring.current);
    let sealed = ring
        .seal_here(user.uuid(), &base64url::encode(&KEY))
        .unwrap();
    let memory = Memory {
        seen: 1,
        store: Some(sealed),
        ..Memory::default()
    };
    encryption.memory(user).write(&memory).unwrap();
    (folder, server, Arc::new(encryption), account)
}

#[tokio::test]
async fn only_the_current_session_may_update_its_own_offline_profile() {
    let (_folder, _server, device, account) = offline(true).await;
    let server = &account.client.server;
    let token = &account.client.token();
    let id = account.user.uuid();
    let profile = json!({"data":{"id":id, "name":"current"}});
    assert_eq!(
        device.person(server, token).await.unwrap()["data"]["id"],
        json!(id)
    );
    device
        .keep_person(server, token, profile.to_string().as_bytes())
        .await;
    let earlier = HeaderValue::from_static("Bearer earlier");
    let other = Url::parse("https://earlier.example/").unwrap();
    let late = json!({"data":{"id":id, "name":"earlier"}}).to_string();
    device.keep_person(server, &earlier, late.as_bytes()).await;
    device.keep_person(&other, token, late.as_bytes()).await;
    let another = json!({"data":{"id":Uuid::now_v7()}}).to_string();
    device.keep_person(server, token, another.as_bytes()).await;
    device.sign_out(Some((&other, token))).await;
    device.sign_out(Some((server, &earlier))).await;
    assert_eq!(device.person(server, token).await, Some(profile));
}

#[tokio::test]
async fn neither_a_different_vault_nor_a_wrong_database_key_replaces_local_work() {
    let (_folder, _server, device, account) = offline(true).await;
    let server = &account.client.server;
    let token = &account.client.token();
    let user = account.user;
    let database = device.database(user);
    let before = fs::read(&database).unwrap();
    let wal = &Store::files(&database)[1];
    let pending = fs::read(wal).ok();
    let mut memory = device.read_memory(user).unwrap();
    let ring = Ring::new(Keys::generate(&mut OsRandom), &[]);
    device.remember(&account, &ring.current);
    let wrong = ring
        .seal_here(user.uuid(), &base64url::encode(&[8; 32]))
        .unwrap();
    let failures = [
        ("different vault", memory.store.take()),
        ("wrong key", Some(wrong)),
        ("no envelope", None),
    ];
    for (failure, envelope) in failures {
        memory.store = envelope;
        device.memory(user).write(&memory).unwrap();
        let error = device.status(server, token).await.unwrap_err();
        assert!(
            error.has_code("DEVICE_STORE_UNAVAILABLE"),
            "{failure}: {error}"
        );
        device.sign_out(Some((server, token))).await;
        assert!(fs::read(&database).unwrap() == before, "{failure}");
        assert!(fs::read(wal).ok() == pending, "{failure}");
        assert_eq!(
            device.memory(user).read().unwrap().store.is_some(),
            memory.store.is_some()
        );
        assert!(device.remembered(user, server).is_some());
    }
    let store = Store::open(&database, &KEY, user, Arc::new(SystemClock)).unwrap();
    let profile = store.note(PERSON).await.unwrap().unwrap();
    assert_eq!(profile["data"]["id"], json!(user.uuid()));
}

#[tokio::test]
async fn first_open_resumes_with_the_prepared_key_on_either_side_of_creation() {
    for created in [false, true] {
        let (_folder, _server, device, account) = offline(created).await;
        let user = account.user;
        let path = device.database(user);
        let mut memory = device.memory(user).read().unwrap();
        if !created {
            // The same missing file after a completed initialization is ambiguous.
            assert!(device.read_memory(user).is_err());
        }
        memory.initializing = true;
        device.memory(user).write(&memory).unwrap();
        let (_, open) = device
            .opened(&account.client.server, &account.client.token())
            .await
            .unwrap();
        assert!(!device.read_memory(user).unwrap().initializing);
        Store::verify(&path, &KEY).unwrap();
        assert_eq!(
            open.sync.store.note(PERSON).await.unwrap().is_some(),
            created
        );
    }
}
