use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use copilot_core::{
    Chat, ChatId, ChatParts, ChatQuery, ChatRepository, HistorySummary, HistorySummaryRepository,
    Message, MessageRepository, MessageStatus, Part, PersonaId, PersonaRepository, Removed,
    Retention, RetentionRepository, RetentionRules, RetentionService, Role, SystemClock, UserId,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, file_in, folded, store, updated_at, user};

fn service(store: &PgStore) -> RetentionService {
    let store = Arc::new(store.clone());
    RetentionService::new(store.clone(), store, Arc::new(SystemClock))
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

    let day = 86_400;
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
        [Removed::default()],
        "nothing is left"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn threads_nobody_uses_close_until_they_are_opened_again(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let unused = chat(&store, owner, |_| {}).await;
    let task = chat(&store, owner, |chat| chat.caller_chat_id = Some(unused)).await;
    chat(&store, owner, |chat| chat.pinned = true).await;
    let home = PersonaRepository::get(&store, owner, PersonaId::first(owner)).await;
    let main = Chat::main(&home.unwrap().unwrap(), at(0));
    store.insert_main(&main).await.unwrap();
    let waits = chat(&store, owner, |_| {}).await;
    let mut parts = Message::user(owner, waits, vec![text("Hi")], at(1)).to_parts();
    parts.role = Role::Assistant;
    parts.status = MessageStatus::AwaitingApproval;
    store.append(owner, &Message::restore(parts)).await.unwrap();
    let said = ask(&store, owner, unused, vec![text("Hello")], 5).await;

    let close = async |unused, answered, now| {
        let closed = store.close_unused(at(unused), at(answered), at(now), 10);
        closed.await.unwrap()
    };
    assert_eq!(
        close(5, 1, 8).await,
        [(owner, task)],
        "a task closes sooner"
    );
    assert_eq!(close(6, 6, 9).await, [(owner, unused)]);
    assert!(close(9, 9, 9).await.is_empty());
    let unfolded = async || store.unfolded(10).await.unwrap();
    assert_eq!(
        unfolded().await,
        [(owner, unused)],
        "the task has no message"
    );

    let summary = HistorySummary {
        chat_id: unused,
        user_id: owner,
        through: said.id(),
        text: "They said hello.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 4,
        input_tokens: None,
        output_tokens: None,
        duration_ms: 1,
        created_at: at(10),
    };
    let written = folded(&summary, &[(5, "Hello")]);
    assert!(store.save(&written).await.unwrap());
    assert!(unfolded().await.is_empty());
    let closed = ChatQuery {
        closed: Some(true),
        ..ChatQuery::default()
    };
    let listed = ChatRepository::list(&store, owner, closed).await.unwrap();
    let notes = listed.items.iter().map(|item| (item.chat.id(), item.notes));
    assert_eq!(notes.collect::<Vec<_>>(), [(unused, 1), (task, 0)]);

    assert!(store.reopen(owner, unused, at(11)).await.unwrap());
    assert!(!store.reopen(owner, unused, at(11)).await.unwrap());
    let summary = HistorySummaryRepository::get(&store, owner, unused).await;
    assert_eq!(summary.unwrap(), None);
    let listed = ChatRepository::list(&store, owner, closed).await.unwrap();
    assert_eq!(listed.items.len(), 1);
    assert!(close(11, 11, 12).await.is_empty(), "just opened");

    assert!(
        !ChatRepository::close(&store, owner, main.id(), at(12))
            .await
            .unwrap()
    );
    assert!(
        !ChatRepository::close(&store, owner, waits, at(12))
            .await
            .unwrap()
    );
    let other = user(&store).await;
    assert!(
        !ChatRepository::close(&store, other, unused, at(12))
            .await
            .unwrap()
    );
    assert!(
        ChatRepository::close(&store, owner, unused, at(12))
            .await
            .unwrap()
    );
}
