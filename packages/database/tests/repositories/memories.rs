use copilot_core::testing::FakeCipher;
use copilot_core::{
    Chat, ChatFork, ChatId, ChatRepository, Memory, MemoryId, MemoryQuery, MemoryRepository,
    Persona, PersonaId, PersonaRepository, SealContext, SecretCipher, UserId,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, store, user};

async fn chat(store: &PgStore, owner: UserId) -> Chat {
    let chat = Chat::create(owner, PersonaId::first(owner), at(0));
    ChatRepository::insert(store, &chat).await.unwrap();
    chat
}

fn ids(memories: &[Memory]) -> Vec<MemoryId> {
    memories.iter().map(Memory::id).collect()
}

/// The memories of `chat` that are on there.
async fn on(memories: &dyn MemoryRepository, owner: UserId, chat: ChatId) -> Vec<MemoryId> {
    memories
        .of_chat(owner, chat, PersonaId::first(owner))
        .await
        .unwrap()
        .into_iter()
        .filter(|entry| entry.enabled)
        .map(|entry| entry.memory.id())
        .collect()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn memories_round_trip_and_filter_for_their_owner_only(pool: DbPool) {
    let store = store(pool).await;
    let memories: &dyn MemoryRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let persona = Persona::create(owner, "Meals", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let chat = chat(&store, owner).await;

    let own = Memory::written(owner, None, "Vegetarian.", at(1)).unwrap();
    let meals = Memory::written(
        owner,
        Some(persona.id()),
        "Cooks 50% less salt. Café ΣΣ İ",
        at(2),
    )
    .unwrap();
    let waiting = Memory::proposed(owner, None, chat.id(), "Runs on Sunday.", at(3)).unwrap();
    for memory in [&own, &meals, &waiting] {
        assert!(memories.insert(memory, 9).await.unwrap());
        assert_eq!(
            memories.get(owner, memory.id()).await.unwrap().as_ref(),
            Some(memory)
        );
        assert_eq!(memories.get(other, memory.id()).await.unwrap(), None);
        assert!(!memories.delete(other, memory.id()).await.unwrap());
    }
    let stored: Vec<u8> = sqlx::query_scalar("SELECT content FROM memories WHERE id = $1")
        .bind(meals.id().uuid())
        .fetch_one(store.pool())
        .await
        .unwrap();
    // FakeCipher records the binding alongside the fixture bytes. The real server
    // cipher is exercised by the route tests.
    let binding = SealContext {
        user_id: owner,
        table: "memories",
        column: "content",
        row_id: meals.id().uuid(),
    };
    let cipher = FakeCipher::new();
    assert_eq!(
        cipher.open(&stored, &binding).unwrap().expose(),
        meals.content().as_bytes()
    );
    assert!(
        cipher
            .open(
                &stored,
                &SealContext {
                    user_id: other,
                    ..binding
                }
            )
            .is_err()
    );

    let all = MemoryQuery::default();
    assert_eq!(
        ids(&memories.list(owner, &all).await.unwrap()),
        [waiting.id(), meals.id(), own.id()],
        "newest first"
    );
    assert!(memories.list(other, &all).await.unwrap().is_empty());
    for (query, expected) in [
        (
            MemoryQuery {
                persona: Some(None),
                ..MemoryQuery::default()
            },
            vec![waiting.id(), own.id()],
        ),
        (
            MemoryQuery {
                persona: Some(Some(persona.id())),
                ..MemoryQuery::default()
            },
            vec![meals.id()],
        ),
        (
            MemoryQuery {
                accepted: Some(false),
                ..MemoryQuery::default()
            },
            vec![waiting.id()],
        ),
        (
            MemoryQuery {
                text: Some("50% LESS".to_owned()),
                ..MemoryQuery::default()
            },
            vec![meals.id()],
        ),
        (
            MemoryQuery {
                text: Some("CAFÉ σσ I".to_owned()),
                ..MemoryQuery::default()
            },
            vec![meals.id()],
        ),
    ] {
        assert_eq!(ids(&memories.list(owner, &query).await.unwrap()), expected);
    }

    let applied = memories
        .of_chat(owner, chat.id(), persona.id())
        .await
        .unwrap();
    assert_eq!(
        applied
            .iter()
            .map(|entry| entry.memory.id())
            .collect::<Vec<_>>(),
        [own.id(), meals.id()],
        "accepted ones of the user and the persona, oldest first"
    );
    assert_eq!(on(memories, owner, chat.id()).await, [own.id()]);

    let off = own.with_enabled(false, at(4));
    assert!(memories.update(&off, 9).await.unwrap());
    assert!(on(memories, owner, chat.id()).await.is_empty());
    assert!(memories.delete(owner, off.id()).await.unwrap());
    assert!(!memories.delete(owner, off.id()).await.unwrap());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_full_level_takes_no_more_even_at_once(pool: DbPool) {
    let store = store(pool).await;
    let memories: &dyn MemoryRepository = &store;
    let owner = user(&store).await;
    let chat = chat(&store, owner).await;
    let written = ["One.", "Two.", "Three.", "Four."]
        .map(|content| Memory::written(owner, None, content, at(1)).unwrap());
    let (a, b, c, d) = tokio::join!(
        memories.insert(&written[0], 2),
        memories.insert(&written[1], 2),
        memories.insert(&written[2], 2),
        memories.insert(&written[3], 2),
    );
    let added = [a, b, c, d].map(Result::unwrap);
    assert_eq!(added.iter().filter(|added| **added).count(), 2);

    let proposal = Memory::proposed(owner, None, chat.id(), "Five.", at(2)).unwrap();
    assert!(
        memories.insert(&proposal, 2).await.unwrap(),
        "proposals count apart"
    );
    let accepted = proposal.accept(at(3));
    assert!(!memories.update(&accepted, 2).await.unwrap());
    let kept = memories.get(owner, accepted.id()).await.unwrap().unwrap();
    assert!(!kept.accepted(), "nothing was written");
    let changed = memories
        .list(owner, &MemoryQuery::default())
        .await
        .unwrap()
        .remove(1)
        .with_content("Changed.", at(4))
        .unwrap();
    assert!(
        memories.update(&changed, 2).await.unwrap(),
        "a full level still takes changes"
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_memory_turned_off_in_a_chat_stays_off_in_its_fork(pool: DbPool) {
    let store = store(pool).await;
    let memories: &dyn MemoryRepository = &store;
    let owner = user(&store).await;
    let first = chat(&store, owner).await;
    let second = chat(&store, owner).await;
    let memory = Memory::written(owner, None, "Vegetarian.", at(1)).unwrap();
    assert!(memories.insert(&memory, 9).await.unwrap());

    for _ in 0..2 {
        memories
            .set_for_chat(owner, first.id(), memory.id(), false)
            .await
            .unwrap();
    }
    assert!(on(memories, owner, first.id()).await.is_empty());
    assert_eq!(on(memories, owner, second.id()).await, [memory.id()]);

    let fork = first.forked(at(2));
    let copy = ChatFork {
        chat: fork.clone(),
        messages: Vec::new(),
        files: Vec::new(),
        context: None,
    };
    assert!(store.insert_fork(&copy, u64::MAX).await.unwrap());
    assert!(on(memories, owner, fork.id()).await.is_empty());

    memories
        .set_for_chat(owner, first.id(), memory.id(), true)
        .await
        .unwrap();
    assert_eq!(on(memories, owner, first.id()).await, [memory.id()]);
}
