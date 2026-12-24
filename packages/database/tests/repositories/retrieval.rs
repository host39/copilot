use bytes::Bytes;
use copilot_core::{
    Chat, ChatAccess, ChatAccessMode, ChatFilter, ChatFork, ChatId, ChatPassage, ChatRepository,
    ChatScope, FileOwner, FileRepository, Measured, MediaType, Message, MessageRepository, Part,
    Persona, PersonaId, PersonaRepository, Piece, Reader, RetrievalRepository, StoredFile, UserId,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, store, user};

/// A chat with one user message of `text`, sent `seconds` after the test's start.
async fn chat(store: &PgStore, owner: UserId, text: &str, seconds: i64) -> Chat {
    let chat = Chat::create(owner, PersonaId::first(owner), at(0));
    ChatRepository::insert(store, &chat).await.unwrap();
    let message = Message::user(
        owner,
        chat.id(),
        vec![Part::Text {
            text: text.to_owned(),
        }],
        at(seconds),
    );
    store.append(owner, &message).await.unwrap();
    chat
}

fn chats(passages: &[ChatPassage]) -> Vec<ChatId> {
    passages.iter().map(|passage| passage.chat_id).collect()
}

fn about(query: &str) -> ChatFilter {
    ChatFilter {
        query: Some(query.to_owned()),
        ..ChatFilter::default()
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn chats_are_searched_in_scope_and_never_across_users(pool: DbPool) {
    let store = store(pool).await;
    let search: &dyn RetrievalRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let reader = chat(&store, owner, "What about the trip to Lisbon?", 1).await;
    let trip = chat(&store, owner, "The trip to Lisbon starts on Friday.", 2).await;
    let food = chat(&store, owner, "Lisbon has good food.", 3).await;
    let foreign = chat(&store, other, "Our trip to Lisbon.", 4).await;

    let find = async |scope: ChatScope, filter: ChatFilter| {
        chats(
            &search
                .search_chats(owner, reader.id(), &scope, &filter, 9)
                .await
                .unwrap(),
        )
    };
    assert_eq!(
        find(ChatScope::Account, about("trip, lisbon & \"weather\"!")).await,
        [trip.id(), food.id()],
        "any word counts, best first"
    );
    assert_eq!(
        find(ChatScope::Account, ChatFilter::default()).await,
        [food.id(), trip.id()],
        "the latest without a question"
    );
    assert!(find(ChatScope::Account, about("?!")).await.is_empty());
    let picked = ChatScope::Chats(vec![food.id(), foreign.id()]);
    assert_eq!(find(picked, about("Lisbon")).await, [food.id()]);
    let filter = ChatFilter {
        chat: Some(trip.id()),
        ..ChatFilter::default()
    };
    assert_eq!(find(ChatScope::Account, filter).await, [trip.id()]);
    let filter = ChatFilter {
        after: Some(at(3)),
        before: Some(at(4)),
        ..ChatFilter::default()
    };
    assert_eq!(find(ChatScope::Account, filter).await, [food.id()]);
    let persona = Persona::create(owner, "Travel", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    assert!(
        find(ChatScope::Persona(persona.id()), about("Lisbon"))
            .await
            .is_empty()
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn access_is_saved_for_own_chats_and_copied_to_a_fork(pool: DbPool) {
    let store = store(pool).await;
    let search: &dyn RetrievalRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let reader = chat(&store, owner, "Hello", 1).await;
    let picked = chat(&store, owner, "Hello", 2).await;
    let foreign = chat(&store, other, "Hello", 3).await;
    let access = |chats: Vec<ChatId>| ChatAccess {
        mode: ChatAccessMode::Selected,
        chats,
    };

    assert_eq!(
        search
            .access(owner, Reader::Chat(reader.id()))
            .await
            .unwrap(),
        None
    );
    let chosen = access(vec![picked.id()]);
    assert!(
        search
            .set_access(owner, Reader::Chat(reader.id()), Some(&chosen))
            .await
            .unwrap()
    );
    let refused = access(vec![picked.id(), foreign.id()]);
    for (user, refused) in [(owner, &refused), (other, &access(Vec::new()))] {
        assert!(
            !search
                .set_access(user, Reader::Chat(reader.id()), Some(refused))
                .await
                .unwrap()
        );
    }
    assert_eq!(
        search
            .access(owner, Reader::Chat(reader.id()))
            .await
            .unwrap(),
        Some(chosen.clone()),
        "a refused choice changes nothing"
    );
    assert_eq!(
        search
            .access(other, Reader::Chat(reader.id()))
            .await
            .unwrap(),
        None
    );

    let fork = reader.forked(at(4));
    let copy = ChatFork {
        chat: fork.clone(),
        messages: Vec::new(),
        files: Vec::new(),
        context: None,
    };
    assert!(store.insert_fork(&copy, u64::MAX).await.unwrap());
    assert_eq!(
        search.access(owner, Reader::Chat(fork.id())).await.unwrap(),
        Some(chosen),
        "a fork reads no more than its chat"
    );

    assert!(
        search
            .set_access(owner, Reader::Chat(reader.id()), None)
            .await
            .unwrap()
    );
    assert_eq!(
        search
            .access(owner, Reader::Chat(reader.id()))
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn files_are_indexed_once_and_forgotten_with_the_file(pool: DbPool) {
    let store = store(pool).await;
    let search: &dyn RetrievalRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let chat = chat(&store, owner, "Hello", 1).await;
    let file = StoredFile::create(
        owner,
        FileOwner::Chat(chat.id()),
        "manual.md",
        Measured {
            media_type: MediaType::Markdown,
            size_bytes: 4,
            sha256: [7; 32],
            token_estimate: 3,
            page_count: None,
        },
        at(1),
    )
    .unwrap();
    let bytes = Bytes::from_static(b"text");
    assert!(
        FileRepository::create(&store, &file, bytes, u64::MAX)
            .await
            .unwrap()
    );
    let ids = [file.id()];

    assert!(search.unindexed(other, &ids).await.unwrap().is_empty());
    assert_eq!(search.unindexed(owner, &ids).await.unwrap(), ids);
    let pieces = [
        "Press the red button to start.",
        "The warranty lasts two years.",
    ]
    .map(|text| Piece {
        page: None,
        heading: None,
        text: text.to_owned(),
        scanned: false,
    });
    search.index(other, file.id(), &pieces).await.unwrap();
    assert_eq!(
        search.unindexed(owner, &ids).await.unwrap(),
        ids,
        "another user indexes nothing"
    );
    for _ in 0..2 {
        search.index(owner, file.id(), &pieces).await.unwrap();
    }
    assert!(search.unindexed(owner, &ids).await.unwrap().is_empty());

    let found = search
        .search_files(owner, &ids, "how long is the WARRANTY", 9)
        .await
        .unwrap();
    let best = &found[0].passage;
    assert_eq!(best.text, pieces[1].text, "best first");
    assert_eq!((best.part, best.name.as_str()), (2, "manual.md"));
    let red = search.search_files(owner, &ids, "the the the RED warranties", 9);
    let red = red.await.unwrap();
    assert_eq!(
        red[0].passage.part, 1,
        "a rare word counts more than a common one"
    );
    assert!(red[0].score > 2.0 * red[1].score && red[0].score < 1.0);
    assert_eq!(
        search
            .search_files(owner, &ids, "the", 1)
            .await
            .unwrap()
            .len(),
        1
    );
    for (user, files) in [(other, &ids[..]), (owner, &[])] {
        assert!(
            search
                .search_files(user, files, "warranty", 9)
                .await
                .unwrap()
                .is_empty()
        );
    }

    FileRepository::delete(&store, owner, file.id())
        .await
        .unwrap();
    assert!(
        search
            .search_files(owner, &ids, "warranty", 9)
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_personas_access_is_kept_apart_from_its_chats(pool: DbPool) {
    let store = store(pool).await;
    let search: &dyn RetrievalRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let picked = chat(&store, owner, "Hello", 1).await;
    let foreign = chat(&store, other, "Hello", 2).await;
    let persona = Persona::create(owner, "Coordinator", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let reader = Reader::Persona(persona.id());
    let access = |chats: Vec<ChatId>| ChatAccess {
        mode: ChatAccessMode::Selected,
        chats,
    };
    let chosen = access(vec![picked.id()]);
    let set = async |user, access: Option<ChatAccess>| {
        search
            .set_access(user, reader, access.as_ref())
            .await
            .unwrap()
    };

    assert!(set(owner, Some(chosen.clone())).await);
    assert!(!set(owner, Some(access(vec![foreign.id()]))).await);
    assert!(!set(other, Some(access(Vec::new()))).await);
    let saved = search.access(owner, reader).await.unwrap();
    assert_eq!(saved, Some(chosen));
    assert_eq!(search.access(other, reader).await.unwrap(), None);

    ChatRepository::delete(&store, owner, picked.id())
        .await
        .unwrap();
    let left = search.access(owner, reader).await.unwrap();
    assert_eq!(left, Some(access(Vec::new())), "a deleted chat goes");
    assert!(set(owner, None).await);
    assert_eq!(search.access(owner, reader).await.unwrap(), None);
}
