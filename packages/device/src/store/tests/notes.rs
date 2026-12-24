//! Notes: stored with a summary, hidden until the next one once deleted, and gone with an edit.

use copilot_core::{
    Folded, HistorySummary, HistorySummaryRepository, Note, NoteId, NoteQuery, NoteRepository,
    NoteSearch, RetentionRepository,
};

use super::*;

/// `summary` as a compaction saves it, with a note for each time it read and its words.
pub(super) fn folded(summary: &HistorySummary, notes: &[(i64, &str)]) -> Folded {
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

/// A chat with a message for each of the seconds 1 to 4.
pub(super) async fn asked(store: &Store, owner: UserId) -> (ChatId, Vec<MessageId>) {
    let chat = chat(store, owner).await;
    let mut said = Vec::new();
    for second in 1..=4 {
        let message = Message::user(owner, chat.id(), text("Hi"), at(second));
        store.append(owner, &message).await.unwrap();
        said.push(message.id());
    }
    (chat.id(), said)
}

pub(super) fn summary(
    owner: UserId,
    chat: ChatId,
    through: MessageId,
    second: i64,
) -> HistorySummary {
    HistorySummary {
        chat_id: chat,
        user_id: owner,
        through,
        text: "They said hi.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 900,
        input_tokens: None,
        output_tokens: None,
        duration_ms: 1_500,
        created_at: at(second),
    }
}

pub(super) async fn save(store: &Store, folded: &Folded) {
    let saved = HistorySummaryRepository::save(store, folded).await;
    assert!(saved.unwrap());
}

/// What the notes of `user` say, newest first.
async fn contents(store: &Store, user: UserId, query: &NoteQuery) -> Vec<String> {
    let notes = NoteRepository::list(store, user, query, 10).await.unwrap();
    notes.into_iter().map(|entry| entry.note.content).collect()
}

#[tokio::test]
async fn the_next_summary_takes_the_changes_of_the_user() {
    let (_folder, store, owner) = store();
    let (chat, said) = asked(&store, owner).await;
    let all = NoteQuery::default();
    let first = folded(
        &summary(owner, chat, said[1], 10),
        &[(1, "Blue house"), (2, "Red car")],
    );
    save(&store, &first).await;
    assert_eq!(
        contents(&store, owner, &all).await,
        ["Red car", "Blue house"]
    );
    let words = NoteQuery {
        text: Some("HOUSE".to_owned()),
        ..NoteQuery::default()
    };
    assert_eq!(contents(&store, owner, &words).await, ["Blue house"]);
    let later = NoteQuery {
        before: Some(first.notes[1].id),
        chat: Some(chat),
        ..NoteQuery::default()
    };
    assert_eq!(contents(&store, owner, &later).await, ["Blue house"]);

    let (house, car) = (&first.notes[0], &first.notes[1]);
    let house = house.clone().corrected("Green house", at(11)).unwrap();
    assert!(NoteRepository::update(&store, &house).await.unwrap());
    assert!(NoteRepository::delete(&store, owner, car.id).await.unwrap());
    assert!(!NoteRepository::delete(&store, owner, car.id).await.unwrap());
    assert_eq!(contents(&store, owner, &all).await, ["Green house"]);
    let changes = store.changes(owner, chat).await.unwrap();
    assert_eq!(changes.corrected, ["Green house"]);
    assert_eq!(changes.deleted, [(car.id, "Red car".to_owned())]);

    let mut second = folded(&summary(owner, chat, said[2], 12), &[(3, "Dog")]);
    second.forgotten = vec![car.id];
    second.since = None;
    save(&store, &second).await;
    assert_eq!(contents(&store, owner, &all).await, ["Dog", "Green house"]);
    let changes = store.changes(owner, chat).await.unwrap();
    assert_eq!(changes, copilot_core::NoteChanges::default());

    // Without its summary the chat is folded again: only the user's words stay.
    let deleted = HistorySummaryRepository::delete(&store, owner, chat).await;
    assert!(deleted.unwrap());
    let again = folded(&summary(owner, chat, said[2], 13), &[(1, "All of it")]);
    save(&store, &again).await;
    let left = ["All of it", "Green house"];
    assert_eq!(contents(&store, owner, &all).await, left);
}

#[tokio::test]
async fn an_edit_takes_the_notes_on_what_it_deletes() {
    let (_folder, store, owner) = store();
    let (chat, said) = asked(&store, owner).await;
    let notes = [(1, "One"), (2, "Two"), (3, "Three")];
    let written = folded(&summary(owner, chat, said[2], 10), &notes);
    save(&store, &written).await;
    let all = NoteQuery::default();
    store.delete_after(owner, chat, said[2], &[]).await.unwrap();
    assert_eq!(contents(&store, owner, &all).await.len(), 3, "not covered");
    store.delete_after(owner, chat, said[1], &[]).await.unwrap();
    assert_eq!(contents(&store, owner, &all).await, ["Two", "One"]);
    let text = "Again".to_owned();
    let message = Message::user(owner, chat, vec![Part::Text { text }], at(20));
    store
        .replace_tail(owner, chat, said[1], &message, &[])
        .await
        .unwrap();
    assert_eq!(contents(&store, owner, &all).await, ["One"]);
}

#[tokio::test]
async fn a_search_finds_notes_by_word_and_time_in_its_scope() {
    let (_folder, store, owner) = store();
    let (reader, said) = asked(&store, owner).await;
    let (trip, trip_said) = asked(&store, owner).await;
    let own = folded(
        &summary(owner, reader, said[0], 10),
        &[(1, "The hotel pool")],
    );
    save(&store, &own).await;
    let notes = [(1, "The hotel is Lisboa, a hotel"), (3, "Flights")];
    let other = folded(&summary(owner, trip, trip_said[2], 10), &notes);
    save(&store, &other).await;
    assert!(store.has_notes(owner, trip).await.unwrap());

    let search = async |scope: Option<ChatScope>, filter: ChatFilter| {
        let search = NoteSearch {
            reader,
            scope: scope.as_ref(),
            filter: &filter,
        };
        let found = store.search_notes(owner, &search, 10);
        let found = found.await.unwrap().into_iter();
        found.map(|it| it.note.content).collect::<Vec<_>>()
    };
    let hotel = ChatFilter {
        query: Some("which hotel".to_owned()),
        ..ChatFilter::default()
    };
    let both = ["The hotel is Lisboa, a hotel", "The hotel pool"];
    assert_eq!(search(Some(ChatScope::Account), hotel.clone()).await, both);
    let picked = Some(ChatScope::Chats(vec![trip]));
    assert_eq!(search(picked, hotel.clone()).await, both);
    assert_eq!(search(None, hotel).await, both[1..]);
    let late = ChatFilter {
        after: Some(at(3)),
        ..ChatFilter::default()
    };
    assert_eq!(search(Some(ChatScope::Account), late).await, ["Flights"]);
}

#[tokio::test]
async fn chats_with_old_questions_no_summary_covers_are_named() {
    let (_folder, store, owner) = store();
    let (chat, said) = asked(&store, owner).await;
    let uncovered = |second| store.uncovered(owner, at(second), 10);
    assert!(uncovered(1).await.unwrap().is_empty());
    assert_eq!(uncovered(2).await.unwrap(), [chat]);
    let written = folded(&summary(owner, chat, said[1], 10), &[]);
    save(&store, &written).await;
    assert!(uncovered(3).await.unwrap().is_empty());
    assert_eq!(uncovered(4).await.unwrap(), [chat]);
    let written = folded(&summary(owner, chat, said[2], 10), &[]);
    save(&store, &written).await;
    assert!(uncovered(9).await.unwrap().is_empty(), "the last one stays");
}
