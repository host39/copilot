//! Two devices use the same thread without hearing of each other. Whatever they do, each message
//! stays until a note has what it said.

use std::collections::{BTreeMap, BTreeSet};

use copilot_core::{
    Folded, HistorySummaryRepository, Note, NoteQuery, NoteRepository, PastUsage,
    RetentionRepository,
};
use tokio::sync::Mutex;

use super::*;
use crate::store::tests::notes::{asked, folded, save, summary};
use crate::store::tests::sync::{Dice, Direct, Server, pair, sync};

type Shared = Arc<Mutex<Server>>;

async fn exchange(server: &Shared, stores: &[&Store]) {
    for store in stores {
        sync(store, &mut *server.lock().await).await;
    }
}

/// Two devices with the same thread, which has a message for each of the seconds 1 to 4.
async fn both() -> (
    [TempDir; 2],
    Store,
    Store,
    Shared,
    UserId,
    ChatId,
    Vec<MessageId>,
) {
    let (folders, first, second, server, owner) = pair();
    let server = Arc::new(Mutex::new(server));
    let (chat, said) = asked(&first, owner).await;
    for store in [&first, &second] {
        store.set_server(Arc::new(Direct(server.clone())));
    }
    exchange(&server, &[&first, &second]).await;
    (folders, first, second, server, owner, chat, said)
}

async fn say(store: &Store, owner: UserId, chat: ChatId, words: &str, second: i64) -> MessageId {
    let message = Message::user(owner, chat, text(words), at(second));
    store.append(owner, &message).await.unwrap();
    message.id()
}

async fn words(store: &Store, owner: UserId, chat: ChatId) -> Vec<String> {
    let history = store.history(owner, chat).await.unwrap();
    history.iter().map(Message::text_content).collect()
}

/// What the notes say, oldest first.
async fn notes(store: &Store, owner: UserId) -> Vec<String> {
    let all = NoteRepository::list(store, owner, &NoteQuery::default(), 1_000).await;
    let mut all: Vec<String> = all.unwrap().into_iter().map(|it| it.note.content).collect();
    all.reverse();
    all
}

async fn through(store: &Store, owner: UserId, chat: ChatId) -> Option<MessageId> {
    let summary = HistorySummaryRepository::get(store, owner, chat).await;
    summary.unwrap().map(|summary| summary.through)
}

async fn close(store: &Store, owner: UserId, chat: ChatId, second: i64) {
    let closed = ChatRepository::close(store, owner, chat, at(second)).await;
    assert!(closed.unwrap());
}

async fn open_threads(store: &Store, owner: UserId) -> Vec<Chat> {
    let query = ChatQuery {
        closed: Some(false),
        ..ChatQuery::default()
    };
    let page = ChatRepository::list(store, owner, query).await.unwrap();
    page.items.into_iter().map(|item| item.chat).collect()
}

#[tokio::test]
async fn turns_of_two_devices_stay_whole_and_in_order() {
    let (_folders, first, second, server, owner, chat, _) = both().await;
    let thread = ChatRepository::get(&first, owner, chat)
        .await
        .unwrap()
        .unwrap();
    for (store, name, second) in [(&first, "A", 10), (&second, "B", 12), (&first, "C", 14)] {
        say(store, owner, chat, name, second).await;
        let done = MessageStatus::Complete;
        for step in 1..=3 {
            // The answers are written while the other device asks.
            let answer = answer(&thread, done, text(&format!("{name}{step}")), second + step);
            store.append(owner, &answer).await.unwrap();
        }
    }
    exchange(&server, &[&first, &second, &first]).await;
    let turns = [
        "A", "A1", "A2", "A3", "B", "B1", "B2", "B3", "C", "C1", "C2", "C3",
    ];
    for store in [&first, &second] {
        assert_eq!(words(store, owner, chat).await[4..], turns);
    }
}

#[tokio::test]
async fn what_the_summary_of_another_device_did_not_read_is_read_later() {
    for arrives_first in [false, true] {
        let (_folders, first, second, server, owner, chat, said) = both().await;
        let begun = folded(&summary(owner, chat, said[0], 5), &[(1, "Hi")]);
        save(&first, &begun).await;
        exchange(&server, &[&first, &second]).await;
        say(&second, owner, chat, "Early", 10).await;
        let last = say(&first, owner, chat, "Late", 20).await;
        if arrives_first {
            // The summary is written on the one device, but not sent, when the message comes.
            exchange(&server, &[&second]).await;
        }
        let mut written = folded(&summary(owner, chat, last, 30), &[(2, "Late")]);
        written.since = None;
        save(&first, &written).await;
        exchange(&server, &[&first, &second, &first]).await;
        for store in [&first, &second] {
            assert_eq!(words(store, owner, chat).await[4..], ["Late", "Early"]);
            assert_eq!(through(store, owner, chat).await, Some(last));
            assert_eq!(notes(store, owner).await, ["Hi", "Late"]);
        }
    }
}

#[tokio::test]
async fn of_two_summaries_one_stays_with_its_notes() {
    let (_folders, first, second, server, owner, chat, said) = both().await;
    let one = folded(&summary(owner, chat, said[1], 10), &[(1, "By one")]);
    let other = folded(&summary(owner, chat, said[2], 11), &[(1, "By the other")]);
    save(&first, &one).await;
    save(&second, &other).await;
    exchange(&server, &[&first, &second, &first]).await;
    for store in [&first, &second] {
        assert_eq!(through(store, owner, chat).await, Some(said[1]));
        assert_eq!(notes(store, owner).await, ["By one"]);
        // The server gets only what counts when encryption is turned off.
        let sent = store.export(RecordKind::Note, None).await.unwrap();
        assert_eq!(sent.len(), 1);
    }
}

#[tokio::test]
async fn a_thread_that_another_device_closed_goes_on_when_it_was_used() {
    let (_folders, first, second, server, owner, chat, said) = both().await;
    close(&first, owner, chat, 10).await;
    let written = folded(&summary(owner, chat, said[3], 11), &[(1, "All of it")]);
    save(&first, &written).await;
    say(&second, owner, chat, "One more thing", 9).await;
    exchange(&server, &[&first, &second, &first]).await;
    for store in [&first, &second] {
        assert_eq!(open_threads(store, owner).await[0].id(), chat);
        assert!(notes(store, owner).await.is_empty(), "written again later");
        assert_eq!(through(store, owner, chat).await, None);
        assert_eq!(words(store, owner, chat).await.len(), 5);
    }

    // A change that is not a use does not open it.
    close(&first, owner, chat, 20).await;
    let stored = ChatRepository::get(&second, owner, chat).await.unwrap();
    let renamed = stored.unwrap().titled_by("Later");
    ChatRepository::update(&second, &renamed).await.unwrap();
    exchange(&server, &[&first, &second, &first]).await;
    for store in [&first, &second] {
        assert!(open_threads(store, owner).await.is_empty());
    }
}

#[tokio::test]
async fn an_ended_thread_goes_on_as_another_one_where_it_was_used() {
    for writes in [true, false] {
        let (_folders, first, second, server, owner, chat, said) = both().await;
        let kept = file(&first, owner, FileOwner::Chat(chat), b"kept").await;
        close(&first, owner, chat, 10).await;
        let written = folded(&summary(owner, chat, said[3], 11), &[(1, "All of it")]);
        save(&first, &written).await;
        exchange(&server, &[&first, &second]).await;

        assert!(second.reopen(owner, chat, at(12)).await.unwrap());
        if writes {
            say(&second, owner, chat, "One more thing", 13).await;
        }
        let usage = PastUsage::of(&[]);
        assert!(first.end(owner, chat, at(11), &usage).await.unwrap());
        exchange(&server, &[&first, &second, &first, &second]).await;
        for store in [&first, &second] {
            let threads = open_threads(store, owner).await;
            assert_eq!(threads.len(), 1);
            assert_ne!(threads[0].id(), chat);
            let said = words(store, owner, threads[0].id()).await;
            assert_eq!(said.len(), 4 + usize::from(writes));
            assert!(words(store, owner, chat).await.is_empty());
            let read = FileRepository::get(store, owner, kept.id()).await.unwrap();
            assert_eq!(read.unwrap().owner(), FileOwner::Chat(threads[0].id()));
        }
    }
}

#[tokio::test]
async fn a_thread_opened_again_on_another_device_does_not_end() {
    let (_folders, first, second, server, owner, chat, said) = both().await;
    close(&first, owner, chat, 10).await;
    let written = folded(&summary(owner, chat, said[3], 11), &[(1, "All of it")]);
    save(&first, &written).await;
    exchange(&server, &[&first, &second]).await;
    assert!(second.reopen(owner, chat, at(12)).await.unwrap());
    exchange(&server, &[&second]).await;
    let usage = PastUsage::of(&[]);
    assert!(!first.end(owner, chat, at(11), &usage).await.unwrap());
    exchange(&server, &[&first]).await;
    for store in [&first, &second] {
        assert_eq!(open_threads(store, owner).await[0].id(), chat);
        assert_eq!(words(store, owner, chat).await.len(), 4);
    }
}

#[tokio::test]
async fn a_cleared_main_thread_does_not_come_back() {
    let (_folders, first, second, server, owner) = pair();
    let server = Arc::new(Mutex::new(server));
    let persona = Persona::first(owner, at(0));
    home(&first, owner).await;
    let main = |second| Chat::main(&persona, at(second));
    first.insert_main(&main(1)).await.unwrap();
    let chat = main(1).id();
    let old = say(&first, owner, chat, "Old", 2).await;
    exchange(&server, &[&first, &second]).await;

    ChatRepository::delete(&first, owner, chat).await.unwrap();
    first.insert_main(&main(20)).await.unwrap();
    say(&first, owner, chat, "New", 21).await;
    let written = folded(&summary(owner, chat, old, 10), &[(2, "Old")]);
    save(&second, &written).await;
    say(&second, owner, chat, "Offline", 11).await;
    exchange(&server, &[&first, &second, &first]).await;
    for store in [&first, &second] {
        assert_eq!(words(store, owner, chat).await, ["Offline", "New"]);
        assert!(notes(store, owner).await.is_empty());
        assert_eq!(through(store, owner, chat).await, None);
    }
}

#[tokio::test]
async fn messages_of_another_device_wait_for_the_answer_that_is_written_here() {
    let (_folders, first, second, server, owner, chat, _) = both().await;
    let thread = ChatRepository::get(&first, owner, chat)
        .await
        .unwrap()
        .unwrap();
    say(&first, owner, chat, "A", 10).await;
    let half = answer(&thread, MessageStatus::Streaming, text("Half"), 11);
    first.append(owner, &half).await.unwrap();
    say(&second, owner, chat, "B", 12).await;
    exchange(&server, &[&second, &first]).await;
    assert_eq!(words(&first, owner, chat).await[4..], ["A", "Half"]);
    let whole = Message::restore(copilot_core::MessageParts {
        status: MessageStatus::Complete,
        ..half.to_parts()
    });
    MessageRepository::update(&first, owner, &whole)
        .await
        .unwrap();
    exchange(&server, &[&first, &second]).await;
    for store in [&first, &second] {
        assert_eq!(words(store, owner, chat).await[4..], ["A", "Half", "B"]);
    }
}

/// Folds the thread up to one of its messages, as a compaction does.
async fn fold(store: &Store, owner: UserId, chat: ChatId, dice: &mut Dice, now: i64, all: bool) {
    let history = store.history(owner, chat).await.unwrap();
    let before = through(store, owner, chat).await;
    let start = before.map_or(0, |id| {
        history
            .iter()
            .position(|it| it.id() == id)
            .expect("is there")
            + 1
    });
    let left = &history[start..];
    if left.is_empty() {
        return;
    }
    let read = &left[..if all {
        left.len()
    } else {
        1 + dice.roll(left.len())
    }];
    let said: Vec<String> = read.iter().map(Message::text_content).collect();
    let summary = summary(owner, chat, read.last().unwrap().id(), now);
    let note = Note {
        id: copilot_core::NoteId::generate(),
        user_id: owner,
        chat_id: chat,
        starts_at: read[0].created_at(),
        ends_at: read.last().unwrap().created_at(),
        content: said.join(" "),
        created_at: at(now),
        corrected_at: None,
    };
    let folded = Folded {
        summary,
        notes: vec![note],
        since: before.is_none().then(|| read[0].created_at()),
        forgotten: Vec::new(),
    };
    save(store, &folded).await;
}

/// The words of every message that is stored, and whether a summary covers it.
async fn stored(store: &Store) -> BTreeMap<String, bool> {
    let sql = "SELECT m.text_content, EXISTS (SELECT 1 FROM chat_summaries s \
         JOIN messages through ON through.id = s.through_message_id WHERE s.chat_id = m.chat_id \
         AND (m.seq, m.id) <= (through.seq, through.id)) FROM messages m";
    let read = |db: &Db<'_>| db.map(sql, [], |row| Ok((row.get(0)?, row.get(1)?)));
    let all: Vec<(String, bool)> = store.read("test", read).await.unwrap();
    all.into_iter().collect()
}

#[tokio::test]
async fn no_message_goes_without_a_note() {
    for seed in 0..40 {
        let (_folders, first, second, server, owner) = pair();
        let server = Arc::new(Mutex::new(server));
        let chat = chat(&first, owner).await.id();
        for store in [&first, &second] {
            store.set_server(Arc::new(Direct(server.clone())));
        }
        exchange(&server, &[&first, &second]).await;
        let mut dice = Dice(seed);
        let mut said = BTreeSet::new();
        for step in 1..50 {
            let store = if dice.roll(2) == 0 { &first } else { &second };
            let open = open_threads(store, owner).await;
            let open = dice.pick(&open.iter().map(Chat::id).collect::<Vec<_>>());
            match (dice.roll(8), open) {
                (0..=2, Some(open)) => {
                    let word = format!("w{step}");
                    say(store, owner, open, &word, step).await;
                    said.insert(word);
                }
                (3, Some(open)) => fold(store, owner, open, &mut dice, step, false).await,
                (4, Some(open)) => {
                    close(store, owner, open, step).await;
                    fold(store, owner, open, &mut dice, step, true).await;
                }
                (5, _) => {
                    store.reopen(owner, chat, at(step)).await.unwrap();
                }
                (6, _) => {
                    // The daily work, which hears of the others first.
                    exchange(&server, &[store]).await;
                    for covered in store.covered(owner, at(step - 10)).await.unwrap() {
                        let left = copilot_core::Leftovers::default();
                        let gone = store.remove_covered(owner, &covered, &left).await;
                        gone.unwrap();
                    }
                    for (_, ending) in store.ending(at(step), 10).await.unwrap() {
                        let usage = PastUsage::of(&[]);
                        store.end(owner, ending, at(step), &usage).await.unwrap();
                    }
                }
                _ => exchange(&server, &[store]).await,
            }
        }
        exchange(&server, &[&first, &second, &first, &second, &first]).await;
        let mut seen = Vec::new();
        for store in [&first, &second] {
            let stored = stored(store).await;
            let noted = notes(store, owner).await.join(" ");
            let noted: BTreeSet<&str> = noted.split(' ').collect();
            for word in &said {
                let is_safe = noted.contains(word.as_str()) || stored.get(word) == Some(&false);
                assert!(is_safe, "seed {seed}: {word} in {stored:?} and {noted:?}");
            }
            seen.push(crate::store::tests::sync::everything(store).await);
        }
        assert_eq!(seen[0], seen[1], "seed {seed}");
    }
}
