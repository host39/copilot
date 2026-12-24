//! One of two devices removes what the person no longer wants, and the other follows.

use chrono::Duration;
use copilot_core::{
    HistorySummary, HistorySummaryRepository, NoteQuery, NoteRepository, Removed, Retention,
    RetentionRepository, RetentionRules, RetentionService,
};

use super::*;
use crate::store::tests::notes::folded;
use crate::store::tests::sync::{Direct, pair, sync};

async fn run(store: &Store, now: DateTime<Utc>) -> Vec<Removed> {
    let shared = Arc::new(store.clone());
    let clock = Arc::new(FixedClock::new(now));
    let service = RetentionService::new(shared.clone(), shared.clone(), shared, clock);
    let failed = |_, error| panic!("{error}");
    let cleaned = service.run_due(now, failed).await.unwrap();
    cleaned.into_iter().map(|run| run.removed).collect()
}

#[tokio::test]
async fn one_device_removes_what_is_old_and_the_other_follows() {
    let (_folders, first, second, server, user) = pair();
    let server = Arc::new(tokio::sync::Mutex::new(server));
    let unused = chat(&first, user).await;
    let old = file(&first, user, FileOwner::Chat(unused.id()), b"old").await;
    let kept = chat(&first, user).await;
    let day = 86_400;
    let mut said = Vec::new();
    for (words, seconds) in [("One", 1), ("Two", 2), ("Three", 40 * day)] {
        let message = Message::user(user, kept.id(), text(words), at(seconds));
        first.append(user, &message).await.unwrap();
        said.push(message.id());
    }
    let summary = HistorySummary {
        chat_id: kept.id(),
        user_id: user,
        through: said[1],
        text: "They counted.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 900,
        input_tokens: None,
        output_tokens: None,
        duration_ms: 1_500,
        created_at: at(3),
    };
    assert!(
        HistorySummaryRepository::save(&first, &folded(&summary, &[(1, "One and two")]))
            .await
            .unwrap()
    );
    let rules = RetentionRules {
        chat_days: Some(30),
        message_days: Some(30),
        limit_mb: Some(10),
    };
    let retention = Retention::off(user, at(0)).with_rules(rules, at(0));
    first.save_rules(&retention).await.unwrap();
    let now = at(41 * day);
    assert!(run(&first, now).await.is_empty(), "without a server");

    for store in [&first, &second] {
        store.set_server(Arc::new(Direct(server.clone())));
        sync(store, &mut *server.lock().await).await;
    }
    let (one, other) = (run(&first, now).await, run(&second, now).await);
    let gone = Removed {
        chats: 1,
        messages: 1,
    };
    assert_eq!([one, other].concat(), [gone], "only one of them");

    for store in [&first, &second, &first] {
        sync(store, &mut *server.lock().await).await;
    }
    for store in [&first, &second] {
        let chats = store.chats(user).await.unwrap();
        let chats: Vec<ChatId> = chats.iter().map(|chat| chat.id).collect();
        assert_eq!(chats, [kept.id()]);
        let left = store.history(user, kept.id()).await.unwrap();
        let left: Vec<MessageId> = left.iter().map(Message::id).collect();
        assert_eq!(left, said[1..]);
        let notes = NoteRepository::list(store, user, &NoteQuery::default(), 10).await;
        let notes: Vec<String> = notes
            .unwrap()
            .into_iter()
            .map(|it| it.note.content)
            .collect();
        assert_eq!(notes, ["One and two"], "stays without its messages");
        let read = FileRepository::get(store, user, old.id()).await.unwrap();
        assert_eq!(read, None);
        let stored = RetentionRepository::get(store, user).await.unwrap();
        let stored = stored.expect("rules");
        assert_eq!((stored.ran_at, stored.removed), (Some(now), gone));
        let later = now + Duration::hours(23);
        assert!(run(store, later).await.is_empty(), "once a day");
    }
}
