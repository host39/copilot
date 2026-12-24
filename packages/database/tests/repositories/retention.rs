use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use copilot_core::{
    Actor, Chat, ChatId, ChatParts, ChatQuery, ChatRepository, Clock, HistorySummary,
    HistorySummaryRepository, Message, MessageId, MessageRepository, MessageStatus, NoteQuery,
    NoteRepository, Part, PastUsage, PersonaId, PersonaRepository, Removed, Retention,
    RetentionRepository, RetentionRules, RetentionService, Role, SystemClock, UserId,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, file_in, folded, store, updated_at, user};

fn service(store: &PgStore) -> RetentionService {
    let store = Arc::new(store.clone());
    RetentionService::new(store.clone(), store, Arc::new(SystemClock))
}

/// Always the same time.
struct Stopped(DateTime<Utc>);

impl Clock for Stopped {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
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
    let retention = Retention::usual(owner, at(0)).with_rules(rules, at(0));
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

fn summary(owner: UserId, chat: ChatId, through: MessageId, second: i64) -> HistorySummary {
    HistorySummary {
        chat_id: chat,
        user_id: owner,
        through,
        text: "They said hello.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 4,
        input_tokens: None,
        output_tokens: None,
        duration_ms: 1,
        created_at: at(second),
    }
}

async fn fold(store: &PgStore, summary: &HistorySummary, notes: &[(i64, &str)]) {
    let written = folded(summary, notes);
    assert!(store.save(&written).await.unwrap());
}

/// Whether the row of the chat is there, also for one that has ended.
async fn is_kept(store: &PgStore, chat: ChatId) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT FROM chats WHERE id = $1)")
        .bind(chat.uuid())
        .fetch_one(store.pool())
        .await
        .unwrap()
}

/// The files of the assistant, and whether each is in its prompt.
async fn own_files(store: &PgStore, persona: PersonaId) -> Vec<(uuid::Uuid, bool)> {
    let sql = "SELECT id, included FROM files WHERE persona_id = $1 ORDER BY id";
    let files = sqlx::query_as(sql).bind(persona.uuid());
    files.fetch_all(store.pool()).await.unwrap()
}

const DAY: i64 = 86_400;

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn everybody_with_a_thread_has_rules_from_the_first_run_on(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    chat(&store, owner, |_| {}).await;
    let keeps = user(&store).await;
    chat(&store, keeps, |_| {}).await;
    set(&store, keeps, RetentionRules::default()).await;
    let idle = user(&store).await;

    assert_eq!(run(&store, at(5)).await, [Removed::default()]);
    let stored = RetentionRepository::get(&store, owner).await.unwrap();
    let stored = stored.expect("rules");
    assert_eq!(stored.rules, RetentionRules::usual());
    assert_eq!(
        (stored.starts_at, stored.ran_at),
        (Some(at(5)), Some(at(5)))
    );
    let stored = RetentionRepository::get(&store, keeps).await.unwrap();
    assert_eq!(stored.expect("rules").rules, RetentionRules::default());
    let stored = RetentionRepository::get(&store, idle).await.unwrap();
    assert_eq!(stored, None);
    assert!(
        run(&store, at(5 + 23 * 3_600)).await.is_empty(),
        "once a day"
    );
    assert_eq!(run(&store, at(5 + DAY)).await.len(), 1);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_closed_thread_ends_after_a_week_and_leaves_its_notes_and_files(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let home = PersonaId::first(owner);
    let noted = chat(&store, owner, |chat| {
        chat.title = "Lisbon".to_owned();
        chat.instructions = "Be brief.".to_owned();
    })
    .await;
    let file = file_in(&store, owner, None, Some(noted)).await;
    let said = ask(&store, owner, noted, vec![text("Flights")], 1).await;
    let late = chat(&store, owner, |_| {}).await;
    ask(&store, owner, late, vec![text("No notes yet")], 1).await;
    let empty = chat(&store, owner, |chat| chat.title = "Small Talk".to_owned()).await;
    for chat in [noted, late, empty] {
        let closed = ChatRepository::close(&store, owner, chat, at(2)).await;
        assert!(closed.unwrap());
    }
    let notes = [(1, "Flies on May 3"), (1, "Window seat")];
    fold(&store, &summary(owner, noted, said.id(), 3), &notes).await;

    let failed = |_, error| panic!("{error}");
    let end = async |now| service(&store).end_closed(now, failed).await.unwrap();
    assert!(end(at(2 + 7 * DAY)).await.is_empty(), "can be restored");
    let ended = end(at(3 + 7 * DAY)).await;
    assert_eq!(ended.len(), 2, "one still needs its notes");
    assert!(ended.contains(&(owner, noted)) && ended.contains(&(owner, empty)));
    assert!(end(at(3 + 7 * DAY)).await.is_empty());

    assert!(is_there(&store, owner, late).await);
    for gone in [noted, empty] {
        assert!(!is_there(&store, owner, gone).await);
        assert!(!store.reopen(owner, gone, at(4)).await.unwrap());
        assert!(store.history(owner, gone).await.unwrap().is_empty());
    }
    let listed = ChatRepository::list(&store, owner, ChatQuery::default()).await;
    let listed: Vec<_> = listed
        .unwrap()
        .items
        .iter()
        .map(|it| it.chat.id())
        .collect();
    assert_eq!(listed, [late]);
    let stored = store.chats(owner).await.unwrap();
    assert_eq!(stored.len(), 1);
    let found = MessageRepository::search(&store, owner, "lisbon", 10).await;
    assert!(found.unwrap().is_empty());
    let hidden = HistorySummaryRepository::get(&store, owner, noted).await;
    assert_eq!(hidden.unwrap(), None);
    assert_eq!(own_files(&store, home).await, [(file, false)]);

    let all = NoteQuery::default();
    let notes = NoteRepository::list(&store, owner, &all, 10).await.unwrap();
    assert_eq!(notes.len(), 2);
    for entry in &notes {
        assert_eq!(
            (entry.chat_title.as_str(), entry.chat_ended),
            ("Lisbon", true)
        );
    }
    for (entry, stays) in notes.iter().zip([true, false]) {
        assert!(
            NoteRepository::delete(&store, owner, entry.note.id)
                .await
                .unwrap()
        );
        assert_eq!(
            is_kept(&store, noted).await,
            stays,
            "goes with its last note"
        );
    }

    let year = at(365 * DAY);
    store.forget(at(2)).await.unwrap();
    assert!(is_kept(&store, empty).await, "its numbers can be asked for");
    store.forget(year).await.unwrap();
    assert!(!is_kept(&store, empty).await);
    assert!(is_there(&store, owner, late).await);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_thread_that_is_used_meanwhile_does_not_end(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let id = chat(&store, owner, |_| {}).await;
    let usage = PastUsage::default();
    let end = async |now| store.end(owner, id, at(now), &usage).await.unwrap();
    assert!(!end(9).await, "it is open");
    let seen = store.chats(owner).await.unwrap().remove(0);
    ask(&store, owner, id, vec![text("Still here")], 5).await;
    store.close_seen(owner, &seen, at(6)).await.unwrap();
    let is_closed = async || {
        let chat = ChatRepository::get(&store, owner, id).await.unwrap();
        chat.unwrap().closed_at().is_some()
    };
    assert!(!is_closed().await, "used since");
    let seen = store.chats(owner).await.unwrap().remove(0);
    assert!(seen.bytes > 0);
    store.close_seen(owner, &seen, at(6)).await.unwrap();
    assert!(is_closed().await);
    assert!(!end(9).await, "a message has no notes");
    assert!(is_there(&store, owner, id).await);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn the_limit_closes_and_ends_threads_and_then_shortens_the_main_one(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let home = PersonaRepository::get(&store, owner, PersonaId::first(owner)).await;
    let main = Chat::main(&home.unwrap().unwrap(), at(0));
    store.insert_main(&main).await.unwrap();
    // Text that the database cannot compress much.
    let long = || {
        let ids = (0..180_000).map(|_| uuid::Uuid::new_v4().simple().to_string());
        vec![text(&ids.collect::<String>())]
    };
    let old = chat(&store, owner, |_| {}).await;
    let said = ask(&store, owner, old, long(), 1).await;
    ask(&store, owner, main.id(), long(), 1).await;
    let covered = ask(&store, owner, main.id(), vec![text("Two")], 2).await;
    let recent = ask(&store, owner, main.id(), long(), 20 * DAY).await;
    fold(&store, &summary(owner, main.id(), covered.id(), 3), &[]).await;
    let rules = RetentionRules {
        message_days: None,
        limit_mb: Some(10),
    };
    set(&store, owner, rules).await;

    let actor = Actor::new(owner, false);
    let shared = Arc::new(store.clone());
    let clock = Arc::new(Stopped(at(21 * DAY)));
    let asked = RetentionService::new(shared.clone(), shared, clock);
    let preview = asked.preview(&actor, rules).await.unwrap();
    assert!(preview.used_bytes > 10 * 1024 * 1024, "{preview:?}");
    let gone = |chats, messages| Removed { chats, messages };
    assert_eq!(preview.removed, gone(1, 1));
    assert_eq!(run(&store, at(21 * DAY)).await, [gone(0, 1)]);
    let left = store.history(owner, main.id()).await.unwrap();
    let left: Vec<_> = left.iter().map(Message::id).collect();
    assert_eq!(left, [covered.id(), recent.id()]);
    let closed = ChatRepository::get(&store, owner, old).await.unwrap();
    assert_eq!(closed.unwrap().closed_at(), Some(at(21 * DAY)));

    fold(
        &store,
        &summary(owner, old, said.id(), 22 * DAY),
        &[(1, "Long")],
    )
    .await;
    assert_eq!(run(&store, at(22 * DAY)).await, [gone(1, 0)]);
    assert!(!is_there(&store, owner, old).await);
    assert!(is_kept(&store, old).await);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn covered_messages_go_and_their_files_become_the_assistants(pool: DbPool) {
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
    for (closed_at, days, removed) in [(Some(at(5)), 31, Removed::default()), (None, 32, gone)] {
        sqlx::query("UPDATE chats SET closed_at = $2 WHERE id = $1")
            .bind(chat.uuid())
            .bind(closed_at)
            .execute(store.pool())
            .await
            .unwrap();
        assert_eq!(run(&store, at(days * day)).await, [removed]);
    }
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
    let own = own_files(&store, PersonaId::first(owner)).await;
    assert_eq!(own, [(only_old, false)], "it stays with the assistant");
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
