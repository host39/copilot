use bytes::Bytes;
use copilot_core::{
    Chat, ChatRepository, FileId, FileOwner, FileRepository, Measured, MediaType, Message,
    MessageRepository, Part, Persona, PersonaId, PersonaRepository, StoredFile, UserId,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, lock_waiters, store, user};

async fn persona(store: &PgStore, owner: UserId, name: &str) -> Persona {
    let persona = Persona::create(owner, name, at(0)).unwrap();
    PersonaRepository::insert(store, &persona).await.unwrap();
    persona
}

/// A text file of `owner` with `bytes`, created `seconds` after the test's start.
fn text_file(owner: UserId, to: FileOwner, name: &str, bytes: &[u8], seconds: i64) -> StoredFile {
    StoredFile::create(
        owner,
        to,
        name,
        Measured {
            media_type: MediaType::Markdown,
            size_bytes: bytes.len() as u64,
            sha256: [7; 32],
            token_estimate: 3,
            page_count: None,
        },
        at(seconds),
    )
    .unwrap()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn files_round_trip_with_their_bytes_for_their_owner_only(pool: DbPool) {
    let store = store(pool).await;
    let files: &dyn FileRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let research = persona(&store, owner, "Research").await;
    let to = FileOwner::Persona(research.id());
    let second = text_file(owner, to, "b.md", b"second", 2);
    let first = text_file(owner, to, "a.md", b"# first", 1);
    assert!(
        files
            .create(&second, Bytes::from_static(b"second"), u64::MAX)
            .await
            .unwrap()
    );
    assert!(
        files
            .create(&first, Bytes::from_static(b"# first"), u64::MAX)
            .await
            .unwrap()
    );

    assert_eq!(
        files.list(owner, to).await.unwrap(),
        vec![first.clone(), second.clone()],
        "oldest first"
    );
    assert_eq!(
        files.get(owner, first.id()).await.unwrap(),
        Some(first.clone())
    );
    assert_eq!(
        files.content(owner, first.id()).await.unwrap(),
        Some(Bytes::from_static(b"# first"))
    );
    assert_eq!(files.usage(owner).await.unwrap(), 13);
    assert_eq!(files.usage(other).await.unwrap(), 0);
    assert_eq!(files.get(other, first.id()).await.unwrap(), None);
    assert_eq!(files.content(other, first.id()).await.unwrap(), None);
    assert!(files.list(other, to).await.unwrap().is_empty());
    assert_eq!(files.get(owner, FileId::generate()).await.unwrap(), None);

    let renamed = first
        .clone()
        .with_name("renamed.md")
        .unwrap()
        .with_included(false)
        .unwrap();
    files.update(&renamed).await.unwrap();
    assert_eq!(files.get(owner, first.id()).await.unwrap(), Some(renamed));

    assert!(!files.delete(other, first.id()).await.unwrap());
    assert!(files.delete(owner, first.id()).await.unwrap());
    assert_eq!(files.get(owner, first.id()).await.unwrap(), None);
    assert_eq!(files.content(owner, first.id()).await.unwrap(), None);
    assert_eq!(files.usage(owner).await.unwrap(), 6);
    let contents: i64 = sqlx::query_scalar("SELECT count(*) FROM file_contents WHERE file_id = $1")
        .bind(first.id().uuid())
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(contents, 0, "the bytes went with the row");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn files_move_between_owners_of_one_user(pool: DbPool) {
    let store = store(pool).await;
    let files: &dyn FileRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let chat = Chat::create(owner, PersonaId::first(owner), at(0));
    ChatRepository::insert(&store, &chat).await.unwrap();
    let research = persona(&store, owner, "Research").await;
    let theirs = persona(&store, other, "Theirs").await;
    let attachment = text_file(owner, FileOwner::Chat(chat.id()), "a.md", b"hi", 1);
    assert!(
        files
            .create(&attachment, Bytes::from_static(b"hi"), u64::MAX)
            .await
            .unwrap()
    );
    assert_eq!(
        files.list(owner, FileOwner::Chat(chat.id())).await.unwrap(),
        vec![attachment.clone()]
    );

    files
        .move_to(owner, &[attachment.id()], research.id())
        .await
        .unwrap();
    let moved = files.get(owner, attachment.id()).await.unwrap().unwrap();
    assert_eq!(moved.owner(), FileOwner::Persona(research.id()));
    assert!(moved.included());
    assert!(
        files
            .list(owner, FileOwner::Chat(chat.id()))
            .await
            .unwrap()
            .is_empty()
    );

    assert!(
        files
            .move_to(owner, &[attachment.id()], theirs.id())
            .await
            .is_err(),
        "the composite key refuses another user's persona"
    );
    files
        .move_to(other, &[attachment.id()], theirs.id())
        .await
        .unwrap();
    assert_eq!(
        files
            .get(owner, attachment.id())
            .await
            .unwrap()
            .unwrap()
            .owner(),
        FileOwner::Persona(research.id()),
        "another user's move changes nothing"
    );

    let foreign = text_file(owner, FileOwner::Persona(theirs.id()), "x.md", b"x", 2);
    assert!(
        files
            .create(&foreign, Bytes::from_static(b"x"), u64::MAX)
            .await
            .is_err(),
        "a file never lands in another user's persona"
    );
    assert_eq!(files.get(owner, foreign.id()).await.unwrap(), None);
    let contents: i64 = sqlx::query_scalar("SELECT count(*) FROM file_contents WHERE file_id = $1")
        .bind(foreign.id().uuid())
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(contents, 0, "row and bytes are one transaction");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn uploads_at_once_never_pass_the_quota_together(pool: DbPool) {
    let store = store(pool).await;
    let files: &dyn FileRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let to = FileOwner::Persona(persona(&store, owner, "Research").await.id());
    let quota = 10;
    assert!(
        files
            .create(
                &text_file(owner, to, "a.md", b"1234", 1),
                Bytes::from_static(b"1234"),
                quota
            )
            .await
            .unwrap()
    );

    // Both uploads read 4 of 10 bytes used before either is stored; only one of them fits.
    let first = text_file(owner, to, "b.md", b"12345", 2);
    let second = text_file(owner, to, "c.md", b"12345", 3);
    let mut holder = store.pool().begin().await.unwrap();
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtext('copilot.files.quota'), hashtext($1::text))",
    )
    .bind(owner.uuid())
    .execute(&mut *holder)
    .await
    .unwrap();
    let (stored_first, stored_second, ()) = tokio::join!(
        files.create(&first, Bytes::from_static(b"12345"), quota),
        files.create(&second, Bytes::from_static(b"12345"), quota),
        async {
            lock_waiters(&store, 2).await;
            holder.commit().await.unwrap();
        },
    );
    let stored = [stored_first.unwrap(), stored_second.unwrap()];
    assert_eq!(
        stored.iter().filter(|stored| **stored).count(),
        1,
        "{stored:?}"
    );
    assert_eq!(files.usage(owner).await.unwrap(), 9);
    let refused = if stored[0] { &second } else { &first };
    assert_eq!(files.get(owner, refused.id()).await.unwrap(), None);
    let contents: i64 = sqlx::query_scalar("SELECT count(*) FROM file_contents WHERE file_id = $1")
        .bind(refused.id().uuid())
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(contents, 0, "nothing of the refused upload is stored");

    // The quota counts the user's own files only.
    let theirs = FileOwner::Persona(persona(&store, other, "Theirs").await.id());
    assert!(
        files
            .create(
                &text_file(other, theirs, "d.md", b"12345", 4),
                Bytes::from_static(b"12345"),
                quota
            )
            .await
            .unwrap()
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn tail_changes_delete_the_orphans_the_chat_still_owns(pool: DbPool) {
    let store = store(pool).await;
    let files: &dyn FileRepository = &store;
    let owner = user(&store).await;
    let chat = Chat::create(owner, PersonaId::first(owner), at(0));
    ChatRepository::insert(&store, &chat).await.unwrap();
    let other_chat = Chat::create(owner, PersonaId::first(owner), at(0));
    ChatRepository::insert(&store, &other_chat).await.unwrap();
    let research = persona(&store, owner, "Research").await;
    let to = FileOwner::Chat(chat.id());
    let spoken = text_file(owner, to, "spoken.md", b"one", 1);
    let draft = text_file(owner, to, "draft.md", b"two", 2);
    let moved = text_file(
        owner,
        FileOwner::Persona(research.id()),
        "moved.md",
        b"three",
        3,
    );
    let elsewhere = text_file(
        owner,
        FileOwner::Chat(other_chat.id()),
        "else.md",
        b"four",
        4,
    );
    for (file, content) in [
        (&spoken, "one"),
        (&draft, "two"),
        (&moved, "three"),
        (&elsewhere, "four"),
    ] {
        assert!(
            files
                .create(file, Bytes::from_static(content.as_bytes()), u64::MAX)
                .await
                .unwrap()
        );
    }
    let say = |text: &str, seconds| {
        Message::user(
            owner,
            chat.id(),
            vec![Part::Text {
                text: text.to_owned(),
            }],
            at(seconds),
        )
    };
    let first = say("one", 5);
    store.append(owner, &first).await.unwrap();
    store.append(owner, &say("two", 6)).await.unwrap();

    let orphans = [spoken.id(), moved.id(), elsewhere.id()];
    assert_eq!(
        store
            .delete_after(owner, chat.id(), first.id(), &orphans)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        files.get(owner, spoken.id()).await.unwrap(),
        None,
        "deleted"
    );
    assert_eq!(
        files.content(owner, spoken.id()).await.unwrap(),
        None,
        "with its bytes"
    );
    for kept in [&draft, &moved, &elsewhere] {
        assert!(
            files.get(owner, kept.id()).await.unwrap().is_some(),
            "{} stays: unnamed, moved, or another chat's",
            kept.name()
        );
    }

    let edited = say("one, edited", 7);
    store
        .replace_tail(owner, chat.id(), first.id(), &edited, &[draft.id()])
        .await
        .unwrap();
    assert_eq!(files.get(owner, draft.id()).await.unwrap(), None);
    assert_eq!(store.history(owner, chat.id()).await.unwrap(), vec![edited]);
    assert_eq!(files.usage(owner).await.unwrap(), 9, "moved and elsewhere");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn reads_only_the_requested_chunks_and_checks_their_placement(pool: DbPool) {
    const CHUNK: usize = 512 * 1024;
    let store = store(pool).await;
    let files: &dyn FileRepository = &store;
    let owner = user(&store).await;
    let other = user(&store).await;
    let to = FileOwner::Persona(PersonaId::first(owner));
    let bytes = Bytes::from(
        (0..CHUNK * 3 + 17)
            .map(|i| (i % 251) as u8)
            .collect::<Vec<_>>(),
    );
    let file = text_file(owner, to, "pages.md", &bytes, 1);
    let id = file.id();
    let size = bytes.len() as u64;
    assert!(files.create(&file, bytes.clone(), size).await.unwrap());
    assert_eq!(files.usage(owner).await.unwrap(), size);
    assert_eq!(files.content(owner, id).await.unwrap(), Some(bytes.clone()));
    assert_eq!(files.piece(other, id, 0, 7).await.unwrap(), None);
    let read = async |offset: usize, len: u64| {
        files
            .piece(owner, id, offset as u64, len)
            .await
            .unwrap()
            .unwrap()
    };
    assert_eq!(read(CHUNK - 2, 7).await, bytes.slice(CHUNK - 2..CHUNK + 5));
    assert_eq!(read(CHUNK * 3, 100).await, bytes.slice(CHUNK * 3..));
    assert!(read(bytes.len() + 1, 10).await.is_empty());
    assert!(read(CHUNK, 0).await.is_empty());

    // Move two whole rows including the seal and its authenticated UUID. The
    // encrypted chunk positions still distinguish them. Part zero stays readable.
    for (old, new) in [(1, 4), (2, 1), (4, 2)] {
        sqlx::query("UPDATE file_contents SET part = $3 WHERE file_id = $1 AND part = $2")
            .bind(id.uuid())
            .bind(old)
            .bind(new)
            .execute(store.pool())
            .await
            .unwrap();
    }
    assert_eq!(read(0, 8).await, bytes.slice(..8));
    assert!(files.piece(owner, id, CHUNK as u64, 1).await.is_err());
    assert!(files.content(owner, id).await.is_err());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_stored_empty_file_and_a_missing_file_are_distinct(pool: DbPool) {
    let store = store(pool).await;
    let files: &dyn FileRepository = &store;
    let owner = user(&store).await;
    let file = text_file(
        owner,
        FileOwner::Persona(PersonaId::first(owner)),
        "empty.md",
        b"",
        1,
    );
    assert!(files.create(&file, Bytes::new(), 0).await.unwrap());
    assert_eq!(
        files.content(owner, file.id()).await.unwrap(),
        Some(Bytes::new())
    );
    assert!(files.delete(owner, file.id()).await.unwrap());
    assert_eq!(files.piece(owner, file.id(), 0, 1).await.unwrap(), None);
}
