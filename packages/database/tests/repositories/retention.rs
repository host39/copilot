use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use copilot_core::{
    Chat, ChatId, ChatParts, ChatRepository, HistorySummary, HistorySummaryRepository, Message,
    MessageRepository, Part, PersonaId, Removed, Retention, RetentionRepository, RetentionRules,
    RetentionService, SettingsRepository, SystemClock, UserId, UserSettings,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, file_in, folded, store, updated_at, user};

fn service(store: &PgStore) -> RetentionService {
    let store = Arc::new(store.clone());
    RetentionService::new(store.clone(), store.clone(), store, Arc::new(SystemClock))
}

/// Applies what is due at `now`; how much went.
async fn run(store: &PgStore, now: DateTime<Utc>) -> Vec<Removed> {
    let failed = Mutex::new(Vec::new());
    let cleaned = service(store)
        .run_due(now, |_, error| failed.lock().unwrap().push(error))
        .await
        .unwrap();
    assert!(failed.lock().unwrap().is_empty(), "{failed:?}");
    cleaned.into_iter().map(|run| run.removed).collect()
}

async fn set(store: &PgStore, owner: UserId, rules: RetentionRules) {
    let retention = Retention::off(owner, at(0)).with_rules(rules, at(0));
    store.save_rules(&retention).await.unwrap();
}

async fn chat(store: &PgStore, owner: UserId, change: impl FnOnce(&mut ChatParts)) -> ChatId {
    let mut parts = Chat::create(owner, PersonaId::first(owner), at(0)).to_parts();
    change(&mut parts);
    let chat = Chat::restore(parts);
    ChatRepository::insert(store, &chat).await.unwrap();
    chat.id()
}

async fn ask(store: &PgStore, owner: UserId, chat: ChatId, parts: Vec<Part>, at: i64) -> Message {
    let message = Message::user(owner, chat, parts, crate::at(at));
    store.append(owner, &message).await.unwrap();
    message
}

fn text(text: &str) -> Part {
    let text = text.to_owned();
    Part::Text { text }
}

async fn is_there(store: &PgStore, owner: UserId, chat: ChatId) -> bool {
    let chat = ChatRepository::get(store, owner, chat).await.unwrap();
    chat.is_some()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn unused_chats_go_after_the_notice_and_only_of_who_asked(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let unused = chat(&store, owner, |_| {}).await;
    let file = file_in(&store, owner, None, Some(unused)).await;
    let task = chat(&store, owner, |chat| chat.caller_chat_id = Some(unused)).await;
    let pinned = chat(&store, owner, |chat| chat.pinned = true).await;
    let read = chat(&store, owner, |_| {}).await;
    let month = 30 * 86_400;
    ChatRepository::mark_read(&store, owner, read, at(month))
        .await
        .unwrap();
    let foreign = chat(&store, other, |_| {}).await;
    let rules = RetentionRules {
        chat_days: Some(30),
        ..RetentionRules::default()
    };
    set(&store, owner, rules).await;
    let stored = RetentionRepository::get(&store, owner).await.unwrap();
    let stored = stored.expect("rules");
    assert_eq!((stored.rules, stored.ran_at), (rules, None));

    assert!(run(&store, at(6 * 86_400)).await.is_empty(), "the notice");
    let now = at(month + 60);
    let gone = Removed {
        chats: 2,
        messages: 0,
    };
    assert_eq!(run(&store, now).await, [gone]);
    for (chat, stays) in [(unused, false), (task, false), (pinned, true), (read, true)] {
        assert_eq!(is_there(&store, owner, chat).await, stays);
    }
    assert!(is_there(&store, other, foreign).await);
    let files: i64 = sqlx::query_scalar("SELECT count(*) FROM file_contents WHERE file_id = $1")
        .bind(file)
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(files, 0);
    let stored = RetentionRepository::get(&store, owner).await.unwrap();
    let stored = stored.expect("rules");
    assert_eq!((stored.ran_at, stored.removed), (Some(now), gone));
    assert!(run(&store, now + Duration::hours(23)).await.is_empty());
    assert_eq!(run(&store, now + Duration::hours(24)).await.len(), 1);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_chat_that_is_used_meanwhile_stays(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let first = chat(&store, owner, |_| {}).await;
    let second = chat(&store, owner, |_| {}).await;
    let seen = store.chats(owner).await.unwrap();
    assert_eq!(seen.len(), 2);
    ask(&store, owner, second, vec![text("Still here")], 5).await;
    assert!(!store.remove_chats(owner, &seen).await.unwrap());
    assert!(is_there(&store, owner, first).await, "all or none");
    let seen = store.chats(owner).await.unwrap();
    assert!(seen.iter().any(|chat| chat.bytes > 0));
    assert!(store.remove_chats(owner, &seen).await.unwrap());
    assert!(store.chats(owner).await.unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn summarized_messages_go_with_their_files_and_the_last_covered_question_stays(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let chat = chat(&store, owner, |_| {}).await;
    let only_old = file_in(&store, owner, None, Some(chat)).await;
    let named_twice = file_in(&store, owner, None, Some(chat)).await;
    let part = |id| Part::File {
        file_id: copilot_core::FileId::new(id),
        name: "notes.txt".to_owned(),
        media_type: "text/plain".to_owned(),
    };
    ask(
        &store,
        owner,
        chat,
        vec![part(only_old), part(named_twice)],
        1,
    )
    .await;
    ask(&store, owner, chat, vec![text("Two")], 2).await;
    let third = ask(&store, owner, chat, vec![part(named_twice)], 3).await;
    let fourth = ask(&store, owner, chat, vec![text("Four")], 4).await;
    let summary = HistorySummary {
        chat_id: chat,
        user_id: owner,
        through: third.id(),
        text: "They sent notes.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 900,
        input_tokens: None,
        output_tokens: None,
        duration_ms: 1_500,
        created_at: at(3),
    };
    assert!(
        HistorySummaryRepository::save(&store, &folded(&summary, &[]))
            .await
            .unwrap()
    );
    let used = updated_at(&store, owner, chat).await;
    let rules = RetentionRules {
        message_days: Some(30),
        ..RetentionRules::default()
    };
    set(&store, owner, rules).await;

    let off = UserSettings::empty(owner, at(0));
    let switches = copilot_core::Switches {
        summarize_chats: false,
        ..off.switches()
    };
    let off = off.with_switches(switches, at(0));
    SettingsRepository::save(&store, &off).await.unwrap();
    let day = 86_400;
    let nothing = Removed::default();
    assert_eq!(run(&store, at(31 * day)).await, [nothing], "no summaries");

    let on = UserSettings::empty(owner, at(0));
    SettingsRepository::save(&store, &on).await.unwrap();
    let gone = Removed {
        chats: 0,
        messages: 2,
    };
    assert_eq!(run(&store, at(32 * day)).await, [gone]);
    let left = store.history(owner, chat).await.unwrap();
    let left: Vec<_> = left.iter().map(Message::id).collect();
    assert_eq!(left, [third.id(), fourth.id()]);
    let read = HistorySummaryRepository::get(&store, owner, chat).await;
    assert_eq!(read.unwrap(), Some(summary));
    assert_eq!(updated_at(&store, owner, chat).await, used);
    let files: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT id FROM files WHERE chat_id = $1")
        .bind(chat.uuid())
        .fetch_all(store.pool())
        .await
        .unwrap();
    assert_eq!(files, [named_twice]);
    assert_eq!(
        run(&store, at(33 * day)).await,
        [nothing],
        "nothing is left"
    );
}
