//! Repository tests (needs Postgres): every row and stored JSON record round-trips, every read
//! and write is scoped to its owner, multi-row writes are one transaction, a refresh syncs
//! models, and message writes move the chat in the recent list.
//!
//! Every test gets a throwaway database (`#[sqlx::test(migrations = false)]`) and starts with
//! [`store`], which runs the same `migrate::run` as a real install. The store's clock stands still
//! at [`NOW`], so the timestamps a repository sets itself are known.

mod chats;
#[cfg(feature = "rag")]
mod documents;
mod files;
#[cfg(feature = "memory")]
mod memories;
mod notes;
mod personas;
#[cfg(feature = "plugins")]
mod plugins;
mod providers;
mod retention;
#[cfg(feature = "retrieval")]
mod retrieval;
mod schedules;
mod settings;
mod sharing;
mod statistics;
mod tools;
#[cfg(feature = "rag")]
mod vectors;

use std::sync::Arc;

use chrono::{DateTime, Utc};
use copilot_core::testing::FakeCipher;
use copilot_core::{
    Audience, BaseUrl, Capabilities, ChatRepository, Clock, Folded, HistorySummary, Model,
    ModelRepository, NetworkScope, NewProvider, Note, NoteId, OfferedModel, Persona,
    PersonaRepository, Preset, Provider, ProviderRepository, ReasoningLevel, Slug, ToolServer,
    ToolServerRepository, UserId,
};
use copilot_database::operations::migrate;
use copilot_database::{DbPool, PgStore};
use uuid::Uuid;

/// The store clock's time, in seconds after [`at`]'s instant.
pub const NOW: i64 = 86_400;

/// A clock that always reads `at(NOW)`.
struct Still;

impl Clock for Still {
    fn now(&self) -> DateTime<Utc> {
        at(NOW)
    }
}

/// A migrated store whose clock reads `at(NOW)`.
pub async fn store(pool: DbPool) -> PgStore {
    migrate::run(&pool).await.expect("migrations apply");
    PgStore::new(pool, Arc::new(Still), Arc::new(FakeCipher::new()))
}

/// A new account with its first assistant, in rsauth's `auth.users` (Copilot code never writes there; the tests need
/// accounts without rsauth's services).
pub async fn user(store: &PgStore) -> UserId {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO auth.users (created_at, updated_at, id, username, display_name, role) \
         VALUES (now(), now(), $1, $2, convert_to($2, 'UTF8'), 'user')",
    )
    .bind(id)
    .bind(id.to_string())
    .execute(store.pool())
    .await
    .expect("user inserted");
    let user = UserId::new(id);
    let first = Persona::first(user, at(0));
    PersonaRepository::insert_first(store, &first)
        .await
        .expect("the first assistant inserted");
    user
}

/// A time Postgres stores exactly (microseconds), `seconds` after a fixed instant.
pub fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000 + seconds, 123_456_000).expect("a valid instant")
}

/// `summary` as a compaction saves it, with a note for each time it read and its words.
pub fn folded(summary: &HistorySummary, notes: &[(i64, &str)]) -> Folded {
    let note = |(second, content): &(i64, &str)| Note {
        id: NoteId::generate(),
        user_id: summary.user_id,
        chat_id: summary.chat_id,
        starts_at: at(*second),
        ends_at: at(*second),
        content: (*content).to_owned(),
        created_at: summary.created_at,
        corrected_at: None,
    };
    Folded {
        summary: summary.clone(),
        notes: notes.iter().map(note).collect(),
        since: notes.first().map(|note| at(note.0)),
        forgotten: Vec::new(),
    }
}

/// The connection `key` of a providers file, for `audience`.
pub fn connection(key: &str, audience: Audience) -> Provider {
    let input = NewProvider {
        audience,
        ..NewProvider::new(key, Preset::OpenAi)
    };
    Provider::define(input, NetworkScope::Public).unwrap()
}

/// A saved tool server of `owner` with the slug `slug`.
pub async fn server(store: &PgStore, owner: UserId, slug: &str) -> ToolServer {
    let url = BaseUrl::parse("https://mcp.example.com", NetworkScope::Public).unwrap();
    let server = ToolServer::create(owner, "Docs", Slug::parse(slug).unwrap(), url, at(0)).unwrap();
    ToolServerRepository::insert(store, &server).await.unwrap();
    server
}

/// An offered model with reasoning levels.
pub fn offered(remote_id: &str, context_window: Option<u32>) -> OfferedModel {
    OfferedModel {
        remote_id: remote_id.to_owned(),
        display_name: remote_id.to_uppercase(),
        context_window,
        max_output_tokens: None,
        capabilities: Capabilities {
            tools: true,
            reasoning: true,
            reasoning_levels: vec![ReasoningLevel::Low, ReasoningLevel::High],
            ..Capabilities::default()
        },
    }
}

/// The model of a new connection that everyone may use.
pub async fn model(store: &PgStore) -> Model {
    let key = format!("gateway-{}", Uuid::now_v7().simple());
    let connection = connection(&key[..32], Audience::Everyone);
    ProviderRepository::register(store, std::slice::from_ref(&connection))
        .await
        .unwrap();
    let models = vec![offered("gpt", Some(128_000))];
    store.sync(connection.id(), models).await.unwrap();
    ModelRepository::all(store)
        .await
        .unwrap()
        .into_iter()
        .find(|model| model.provider_id() == connection.id())
        .expect("synced")
}

/// The id of a small text file of `owner` in a persona or a chat.
pub async fn file_in(
    store: &PgStore,
    owner: UserId,
    persona: Option<copilot_core::PersonaId>,
    chat: Option<copilot_core::ChatId>,
) -> Uuid {
    use copilot_core::{FileOwner, FileRepository, Measured, MediaType, StoredFile};
    use sha2::{Digest, Sha256};

    let to = match (persona, chat) {
        (Some(id), None) => FileOwner::Persona(id),
        (None, Some(id)) => FileOwner::Chat(id),
        _ => panic!("a file belongs to one persona or one chat"),
    };
    let bytes = bytes::Bytes::from_static(b"hello");
    let file = StoredFile::create(
        owner,
        to,
        "notes.txt",
        Measured {
            media_type: MediaType::Text,
            size_bytes: bytes.len() as u64,
            token_estimate: 2,
            page_count: None,
            sha256: Sha256::digest(&bytes).into(),
        },
        at(0),
    )
    .unwrap();
    assert!(store.create(&file, bytes, u64::MAX).await.unwrap());
    file.id().uuid()
}

/// The chat's `updated_at` as stored.
pub async fn updated_at(
    store: &PgStore,
    user: UserId,
    chat: copilot_core::ChatId,
) -> DateTime<Utc> {
    ChatRepository::get(store, user, chat)
        .await
        .unwrap()
        .expect("the chat exists")
        .updated_at()
}

/// Waits until `count` sessions of the test's database wait for a lock.
pub async fn lock_waiters(store: &PgStore, count: i64) {
    for _ in 0..250 {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity \
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(store.pool())
        .await
        .unwrap();
        if waiting >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{count} sessions never waited for the lock");
}
