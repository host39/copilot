use bytes::Bytes;
use copilot_core::{
    Chat, ChatFilter, ChatRepository, ChatScope, Connections, Document, DocumentPage,
    DocumentRepository, EmbeddingModel, EmbeddingWork, FileId, FileOwner, FileRepository,
    HistorySummary, HistorySummaryRepository, Measured, MediaType, Message, MessageRepository,
    ModelTag, NetworkScope, NewEmbedding, NewProvider, NoteEntry, NoteQuery, NoteRepository,
    NoteSearch, Part, Persona, PersonaId, PersonaRepository, Piece, Preset, Provider, ReadFailure,
    RetrievalRepository, ScanRepository, SettingsRepository, StoredFile, Switches, UserId,
    UserSettings, VectorRepository,
};
use copilot_database::operations::migrate;
use copilot_database::{DbPool, PgStore};

use crate::{at, folded, store, user};

fn model(id: &str) -> ModelTag {
    let local = NewProvider::new("local", Preset::Ollama);
    let local = Provider::define(local, NetworkScope::Private).unwrap();
    let connections = Connections::new(vec![local], None).unwrap();
    let input = NewEmbedding {
        model: format!("local/{id}"),
        dimensions: Some(3),
        query_prefix: String::new(),
        document_prefix: String::new(),
        price: 0.0,
    };
    EmbeddingModel::define(input, &connections).unwrap().tag()
}

async fn vector_store(pool: DbPool) -> PgStore {
    let store = store(pool).await;
    assert!(
        migrate::vectors(store.pool()).await.unwrap(),
        "the test server has pgvector"
    );
    store
}

async fn turn(store: &PgStore, user: UserId, documents: bool) {
    let switches = Switches {
        documents,
        ..Switches::default()
    };
    let settings = UserSettings::empty(user, at(0)).with_switches(switches, at(0));
    SettingsRepository::save(store, &settings).await.unwrap();
}

async fn upload(
    store: &PgStore,
    user: UserId,
    media_type: MediaType,
    sha: u8,
    owner: Option<FileOwner>,
) -> StoredFile {
    let owner = match owner {
        Some(owner) => owner,
        None => {
            let chat = Chat::create(user, PersonaId::first(user), at(0));
            ChatRepository::insert(store, &chat).await.unwrap();
            FileOwner::Chat(chat.id())
        }
    };
    let measured = Measured {
        media_type,
        size_bytes: 4,
        sha256: [sha; 32],
        token_estimate: 1_000,
        page_count: None,
    };
    let file = StoredFile::create(user, owner, "manual", measured, at(sha.into())).unwrap();
    let bytes = Bytes::from_static(b"text");
    assert!(store.create(&file, bytes, 1_000).await.unwrap());
    file
}

async fn index(store: &PgStore, file: &StoredFile, texts: &[&str]) {
    let pieces: Vec<Piece> = texts
        .iter()
        .map(|text| Piece {
            page: None,
            heading: None,
            text: (*text).to_owned(),
            scanned: false,
        })
        .collect();
    let (user, id) = (file.user_id(), file.id());
    RetrievalRepository::index(store, user, id, &pieces)
        .await
        .unwrap();
}

async fn vectors(store: &PgStore) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM vectors.chunks")
        .fetch_one(store.pool())
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn vectors_are_found_by_distance_and_only_by_their_owner(pool: DbPool) {
    let store = vector_store(pool).await;
    let (owner, other) = (user(&store).await, user(&store).await);
    let gemma = model("gemma");
    store.confirm(gemma).await.unwrap();
    let file = upload(&store, owner, MediaType::Text, 1, None).await;
    index(&store, &file, &["north", "east", "near north"]).await;
    let parts = |found: Vec<copilot_core::FilePassage>| {
        found.iter().map(|passage| passage.part).collect::<Vec<_>>()
    };
    assert_eq!(parts(store.missing(gemma, &file, 2).await.unwrap()), [1, 2]);
    let first = [
        (1, Some(vec![1.0, 0.0, 0.0])),
        (2, Some(vec![0.0, 1.0, 1e-7])),
    ];
    store.store_vectors(gemma, &file, &first).await.unwrap();
    assert_eq!(parts(store.missing(gemma, &file, 9).await.unwrap()), [3]);
    let rest = [
        (3, Some(vec![0.9, 0.1, 0.0])),
        (4, Some(vec![1.0, 0.0, 0.0])),
    ];
    store.store_vectors(gemma, &file, &rest).await.unwrap();
    assert_eq!(vectors(&store).await, 3, "no vector without its text");

    let refused = upload(&store, owner, MediaType::Text, 2, None).await;
    index(&store, &refused, &["refused"]).await;
    store
        .store_vectors(gemma, &refused, &[(1, None)])
        .await
        .unwrap();
    assert!(store.missing(gemma, &refused, 9).await.unwrap().is_empty());

    let files = [file.id(), refused.id()];
    let north = [1.0, 0.0, 0.0];
    let found = store
        .nearest(gemma, owner, &files, &north, 2)
        .await
        .unwrap();
    assert_eq!(found[1].passage.text, "near north");
    assert!((found[0].score - 1.0).abs() < 1e-3 && found[1].score < 0.999);
    let found = found.into_iter().map(|hit| hit.passage).collect();
    assert_eq!(parts(found), [1, 3]);
    assert!(store.any_vector(gemma, owner, &files).await.unwrap());
    for (user, model, files) in [
        (other, gemma, &files[..]),
        (owner, model("other"), &files[..]),
        (owner, gemma, &[]),
        (owner, gemma, &[refused.id()]),
        (owner, gemma, &[FileId::generate()]),
    ] {
        let found = store.nearest(model, user, files, &north, 9).await;
        assert!(found.unwrap().is_empty());
        assert!(!store.any_vector(model, user, files).await.unwrap());
    }

    for file in [&file, &refused] {
        FileRepository::delete(&store, owner, file.id())
            .await
            .unwrap();
    }
    assert_eq!(vectors(&store).await, 0);
    store.store_vectors(gemma, &file, &first).await.unwrap();
    store.finish_vectors(gemma, &file).await.unwrap();
    assert_eq!(vectors(&store).await, 0, "a deleted file is no error");
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn only_searched_files_of_users_who_want_it_are_work(pool: DbPool) {
    let store = vector_store(pool).await;
    let (first, second) = (user(&store).await, user(&store).await);
    let (first, second) = (first.min(second), first.max(second));
    let gemma = model("gemma");
    store.confirm(gemma).await.unwrap();
    let text = upload(&store, first, MediaType::Text, 1, None).await;
    let pdf = upload(&store, first, MediaType::Pdf, 2, None).await;
    let broken = upload(&store, first, MediaType::Pdf, 3, None).await;
    let broken_reading = Err(ReadFailure::Damaged);
    store.finish(&broken, &broken_reading).await.unwrap();
    upload(&store, first, MediaType::Png, 4, None).await;
    let persona = Persona::create(first, "Home", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let sent = FileOwner::Persona(persona.id());
    let sent = upload(&store, first, MediaType::Text, 5, Some(sent)).await;
    let theirs = upload(&store, second, MediaType::Text, 6, None).await;
    let files = async || store.work(gemma).await.unwrap().files;
    assert_eq!(files().await, 0, "off");
    let next = async |last| {
        store
            .unindexed_text(last)
            .await
            .unwrap()
            .map(|file| file.id())
    };
    assert_eq!(next(None).await, None);

    turn(&store, first, true).await;
    turn(&store, second, true).await;
    let work = store.work(gemma).await.unwrap();
    assert_eq!(work.files, 3);
    assert!((3_000..4_000).contains(&work.tokens), "{work:?}");
    assert_eq!(next(None).await, Some(text.id()));
    assert_eq!(next(Some(first)).await, Some(theirs.id()));
    assert_eq!(next(Some(second)).await, Some(text.id()));

    let unfinished = async |last| {
        let file = store.unfinished(gemma, last).await.unwrap();
        file.map(|file| file.id())
    };
    assert_eq!(unfinished(None).await, None, "nothing has its pieces");
    index(&store, &text, &["a"]).await;
    index(&store, &theirs, &["b"]).await;
    let read = Document::new(MediaType::Pdf, &["c".to_owned()]);
    store.finish(&pdf, &Ok(read)).await.unwrap();
    assert_eq!(next(None).await, None);
    assert_eq!(unfinished(None).await, Some(text.id()));
    store.finish_vectors(gemma, &text).await.unwrap();
    assert_eq!(unfinished(None).await, Some(pdf.id()));
    assert_eq!(unfinished(Some(first)).await, Some(theirs.id()));
    assert_eq!(files().await, 2);

    let out = sent.with_included(false).unwrap();
    FileRepository::update(&store, &out).await.unwrap();
    assert_eq!(files().await, 3, "out of the prompts, so searched");
    turn(&store, first, false).await;
    turn(&store, second, false).await;
    assert_eq!(store.work(gemma).await.unwrap(), EmbeddingWork::default());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn the_same_file_of_the_same_user_gives_its_vectors(pool: DbPool) {
    let store = vector_store(pool).await;
    let (owner, other) = (user(&store).await, user(&store).await);
    let gemma = model("gemma");
    store.confirm(gemma).await.unwrap();
    let mut files = Vec::new();
    for (user, sha) in [(owner, 1), (owner, 1), (owner, 2), (other, 1)] {
        let file = upload(&store, user, MediaType::Text, sha, None).await;
        index(&store, &file, &["a", "b"]).await;
        files.push(file);
    }
    let given = [
        (1, Some(vec![1.0, 0.0, 0.0])),
        (2, Some(vec![0.0, 1.0, 0.0])),
    ];
    store.store_vectors(gemma, &files[0], &given).await.unwrap();
    let reuse = async |file| store.reuse_vectors(gemma, file).await.unwrap();
    assert!(!reuse(&files[1]).await, "the first is not finished");
    store.finish_vectors(gemma, &files[0]).await.unwrap();
    assert!(reuse(&files[1]).await);
    assert!(!reuse(&files[2]).await, "other text");
    assert!(!reuse(&files[3]).await, "another user");
    assert_eq!(vectors(&store).await, 4);
    assert!(store.missing(gemma, &files[1], 9).await.unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_scanned_page_makes_a_finished_file_wait_for_its_vector(pool: DbPool) {
    let store = vector_store(pool).await;
    let owner = user(&store).await;
    turn(&store, owner, true).await;
    let gemma = model("gemma");
    store.confirm(gemma).await.unwrap();
    let mut files = Vec::new();
    for _ in 0..2 {
        let file = upload(&store, owner, MediaType::Pdf, 1, None).await;
        let pages = ["Typed".to_owned(), String::new()];
        let document = Document::new(MediaType::Pdf, &pages);
        store.finish(&file, &Ok(document)).await.unwrap();
        files.push(file);
    }
    let given = [(1, Some(vec![1.0, 0.0, 0.0]))];
    store.store_vectors(gemma, &files[0], &given).await.unwrap();
    store.finish_vectors(gemma, &files[0]).await.unwrap();
    let page = DocumentPage {
        page: 2,
        text: "Scanned".to_owned(),
        scanned: true,
    };
    let pieces = [Piece {
        page: Some(2),
        heading: None,
        text: page.text.clone(),
        scanned: true,
    }];
    for file in &files {
        store.finish_scan(file, &page, &pieces, 9).await.unwrap();
    }
    assert_eq!(store.work(gemma).await.unwrap().files, 2);
    let left = store.missing(gemma, &files[0], 9).await.unwrap();
    assert_eq!(left.iter().map(|piece| piece.part).collect::<Vec<_>>(), [2]);
    let given = [(2, Some(vec![0.0, 1.0, 0.0]))];
    store.store_vectors(gemma, &files[0], &given).await.unwrap();
    store.finish_vectors(gemma, &files[0]).await.unwrap();
    assert!(store.reuse_vectors(gemma, &files[1]).await.unwrap());

    // A model can read the same scan in another way.
    let other = upload(&store, owner, MediaType::Pdf, 1, None).await;
    index(&store, &other, &["Typed", "Scammed"]).await;
    assert!(!store.reuse_vectors(gemma, &other).await.unwrap());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn another_model_deletes_the_vectors_of_the_one_before(pool: DbPool) {
    let store = vector_store(pool).await;
    let owner = user(&store).await;
    turn(&store, owner, true).await;
    let (gemma, next) = (model("gemma"), model("next"));
    store.confirm(gemma).await.unwrap();
    store.confirm(gemma).await.unwrap();
    let file = upload(&store, owner, MediaType::Text, 1, None).await;
    index(&store, &file, &["a"]).await;
    let given = [(1, Some(vec![1.0, 0.0, 0.0]))];
    store.store_vectors(gemma, &file, &given).await.unwrap();
    store.finish_vectors(gemma, &file).await.unwrap();
    assert_eq!(store.work(next).await.unwrap().files, 1);
    assert!(!store.confirmed(next).await.unwrap());
    store.store_vectors(next, &file, &given).await.unwrap();
    assert_eq!(vectors(&store).await, 1, "not confirmed");

    store.confirm(next).await.unwrap();
    assert!(store.confirmed(next).await.unwrap());
    assert!(!store.confirmed(gemma).await.unwrap());
    assert_eq!(vectors(&store).await, 0);
    store.store_vectors(gemma, &file, &given).await.unwrap();
    assert_eq!(vectors(&store).await, 0, "a late answer of the old model");
}

/// A chat of `user` that was summarized into `notes`, given newest first.
async fn noted(store: &PgStore, user: UserId, notes: &[(i64, &str)]) -> Vec<NoteEntry> {
    let chat = Chat::create(user, PersonaId::first(user), at(0));
    ChatRepository::insert(store, &chat).await.unwrap();
    let text = "Hi".to_owned();
    let message = Message::user(user, chat.id(), vec![Part::Text { text }], at(1));
    store.append(user, &message).await.unwrap();
    let summary = HistorySummary {
        chat_id: chat.id(),
        user_id: user,
        through: message.id(),
        text: "They said hi.".to_owned(),
        model: "gpt-test".to_owned(),
        tokens: 4,
        source_tokens: 900,
        input_tokens: None,
        output_tokens: None,
        duration_ms: 1_500,
        created_at: at(10),
    };
    let saved = HistorySummaryRepository::save(store, &folded(&summary, notes)).await;
    assert!(saved.unwrap());
    let query = NoteQuery {
        chat: Some(chat.id()),
        ..NoteQuery::default()
    };
    NoteRepository::list(store, user, &query, 10).await.unwrap()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn notes_are_given_once_and_again_after_a_correction(pool: DbPool) {
    let store = vector_store(pool).await;
    let (first, second) = (user(&store).await, user(&store).await);
    let (first, second) = (first.min(second), first.max(second));
    let gemma = model("gemma");
    store.confirm(gemma).await.unwrap();
    let mut notes = noted(&store, first, &[(1, "north"), (3, "east")]).await;
    let theirs = noted(&store, second, &[(1, "theirs, north")]).await;
    let left = async |last| {
        let left = store.unembedded_notes(gemma, last, 9).await.unwrap();
        let left = left.into_iter().map(|entry| entry.note.content);
        left.collect::<Vec<_>>()
    };
    assert!(left(None).await.is_empty(), "off");
    turn(&store, first, true).await;
    turn(&store, second, true).await;
    let work = store.work(gemma).await.unwrap();
    assert_eq!((work.files, work.notes, work.tokens), (0, 3, 5));
    assert_eq!(left(None).await, ["north", "east"]);
    assert_eq!(left(Some(first)).await, ["theirs, north"]);
    let one = store.unembedded_notes(gemma, None, 1).await.unwrap();
    assert_eq!(one.len(), 1);

    let (north, east) = (vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0]);
    let given = [Some(east.clone()), Some(north.clone())];
    store
        .store_note_vectors(gemma, &notes, &given)
        .await
        .unwrap();
    store
        .store_note_vectors(gemma, &theirs, &[None])
        .await
        .unwrap();
    assert!(left(None).await.is_empty());
    assert!(store.any_note_vector(gemma, first).await.unwrap());
    assert!(!store.any_note_vector(gemma, second).await.unwrap());

    let reader = Chat::create(first, PersonaId::first(first), at(0));
    let nearest = async |scope: Option<ChatScope>, filter: ChatFilter| {
        let search = NoteSearch {
            reader: reader.id(),
            scope: scope.as_ref(),
            filter: &filter,
        };
        let found = store.nearest_notes(gemma, first, &search, &[0.9, 0.1, 0.0], 9);
        let found = found.await.unwrap().into_iter();
        found.map(|entry| entry.note.content).collect::<Vec<_>>()
    };
    let all = Some(ChatScope::Account);
    let any = ChatFilter::default;
    assert_eq!(nearest(all.clone(), any()).await, ["north", "east"]);
    assert!(nearest(None, any()).await.is_empty());
    let picked = Some(ChatScope::Chats(vec![notes[0].note.chat_id]));
    let late = ChatFilter {
        after: Some(at(3)),
        ..any()
    };
    assert_eq!(nearest(picked, late).await, ["east"]);

    let corrected = &mut notes[1].note;
    corrected.content = "west".to_owned();
    corrected.corrected_at = Some(at(20));
    assert!(NoteRepository::update(&store, corrected).await.unwrap());
    assert_eq!(
        nearest(all.clone(), any()).await,
        ["east"],
        "not the old one"
    );
    assert_eq!(left(None).await, ["west"]);
    store
        .store_note_vectors(gemma, &notes, &given)
        .await
        .unwrap();
    assert!(left(None).await.is_empty());
    assert_eq!(nearest(all.clone(), any()).await, ["west", "east"]);

    let (west, east) = (&notes[1].note, &notes[0].note);
    assert!(
        NoteRepository::delete(&store, first, west.id)
            .await
            .unwrap()
    );
    assert_eq!(nearest(all.clone(), any()).await, ["east"]);
    ChatRepository::delete(&store, first, east.chat_id)
        .await
        .unwrap();
    store
        .store_note_vectors(gemma, &notes, &given)
        .await
        .unwrap();
    assert!(!store.any_note_vector(gemma, first).await.unwrap());
}
