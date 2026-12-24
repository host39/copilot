use bytes::Bytes;
use copilot_core::{
    Chat, ChatFork, ChatRepository, Document, DocumentPage, DocumentRepository, FileCopy, FileId,
    FileOwner, FileRepository, Measured, MediaType, PersonaId, Piece, ReadFailure, ReadFrom,
    Reading, RetrievalRepository, ScanRepository, SettingsRepository, StoredFile, Switches, UserId,
    UserSettings,
};
use copilot_database::{DbPool, PgStore};

use crate::{at, store, user};

async fn turn(store: &PgStore, user: UserId, documents: bool) {
    let switches = Switches {
        documents,
        ..Switches::default()
    };
    let settings = UserSettings::empty(user, at(0)).with_switches(switches, at(0));
    SettingsRepository::save(store, &settings).await.unwrap();
}

async fn chat(store: &PgStore, user: UserId) -> Chat {
    let chat = Chat::create(user, PersonaId::first(user), at(0));
    ChatRepository::insert(store, &chat).await.unwrap();
    chat
}

/// A PDF in `chat` whose bytes hash to `sha`, uploaded `seconds` after the test's start.
async fn pdf(store: &PgStore, chat: &Chat, sha: u8, seconds: i64) -> StoredFile {
    upload(store, chat, MediaType::Pdf, sha, seconds).await
}

async fn upload(
    store: &PgStore,
    chat: &Chat,
    media_type: MediaType,
    sha: u8,
    seconds: i64,
) -> StoredFile {
    let measured = Measured {
        media_type,
        size_bytes: 4,
        sha256: [sha; 32],
        token_estimate: 3_000,
        page_count: Some(1),
    };
    let owner = FileOwner::Chat(chat.id());
    let file =
        StoredFile::create(chat.user_id(), owner, "manual.pdf", measured, at(seconds)).unwrap();
    let bytes = Bytes::from_static(b"%PDF");
    assert!(store.create(&file, bytes, 1_000).await.unwrap());
    file
}

fn manual() -> Document {
    Document::new(
        MediaType::Pdf,
        &[
            "Contents".to_owned(),
            String::new(),
            "The valve closes at 80 degrees.".to_owned(),
        ],
    )
}

async fn reading(store: &PgStore, file: &StoredFile) -> Option<Reading> {
    let stored = FileRepository::get(store, file.user_id(), file.id()).await;
    stored.unwrap().unwrap().reading()
}

/// The pages where `file` mentions the valve.
async fn valve(store: &PgStore, user: UserId, file: FileId) -> Vec<Option<u32>> {
    let found = store.search_files(user, &[file], "valve", 9).await.unwrap();
    found.iter().map(|hit| hit.passage.page).collect()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_document_is_stored_by_page_and_only_its_owner_finds_it(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let file = pdf(&store, &chat(&store, owner).await, 1, 0).await;
    assert_eq!(reading(&store, &file).await, None);

    let document = manual();
    store.finish(&file, &Ok(document.clone())).await.unwrap();
    assert_eq!(reading(&store, &file).await, Some(document.reading()));
    let Reading::Ready { text_bytes, .. } = document.reading() else {
        panic!("the manual is readable");
    };
    let used = store.usage(owner).await.unwrap();
    assert_eq!(used, 4 + text_bytes, "the text takes storage too");
    let stored = FileRepository::get(&store, owner, file.id()).await.unwrap();
    assert_eq!(stored.unwrap().page_count(), Some(3));
    assert_eq!(store.pages(owner, file.id()).await.unwrap(), document.pages);
    assert_eq!(valve(&store, owner, file.id()).await, [Some(3)]);
    let none: Vec<DocumentPage> = Vec::new();
    assert_eq!(store.pages(other, file.id()).await.unwrap(), none);
    assert!(valve(&store, other, file.id()).await.is_empty());

    let again = store.finish(&file, &Err(ReadFailure::Damaged)).await;
    assert!(again.is_ok(), "a second outcome changes nothing");
    assert_eq!(reading(&store, &file).await, Some(document.reading()));
    FileRepository::delete(&store, owner, file.id())
        .await
        .unwrap();
    store.finish(&file, &Ok(document)).await.unwrap();
    assert!(valve(&store, owner, file.id()).await.is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn unread_documents_come_user_by_user_while_they_want_it(pool: DbPool) {
    let store = store(pool).await;
    let (first, second) = (user(&store).await, user(&store).await);
    let (first, second) = (first.min(second), first.max(second));
    let mine = chat(&store, first).await;
    let newer = pdf(&store, &mine, 2, 20).await;
    let older = pdf(&store, &mine, 1, 10).await;
    let theirs = pdf(&store, &chat(&store, second).await, 3, 30).await;
    let next = async |last| {
        let file = store.unread(last).await.unwrap();
        file.map(|file| file.id())
    };
    assert_eq!(next(None).await, None, "off");
    turn(&store, first, true).await;
    turn(&store, second, true).await;
    assert_eq!(next(None).await, Some(older.id()));
    assert_eq!(next(Some(first)).await, Some(theirs.id()));
    assert_eq!(next(Some(second)).await, Some(older.id()));
    for file in [&older, &newer] {
        store
            .finish(file, &Err(ReadFailure::Encrypted))
            .await
            .unwrap();
    }
    assert_eq!(
        reading(&store, &older).await,
        Some(Reading::Failed(ReadFailure::Encrypted))
    );
    assert_eq!(next(Some(second)).await, Some(theirs.id()));
    turn(&store, second, false).await;
    assert_eq!(next(None).await, None);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_copy_gets_the_text_of_the_same_users_file(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let source = chat(&store, owner).await;
    let file = pdf(&store, &source, 1, 0).await;
    let twin = pdf(&store, &source, 1, 1).await;
    let different = pdf(&store, &source, 2, 2).await;
    let foreign = pdf(&store, &chat(&store, other).await, 1, 3).await;
    assert!(!store.reuse(&twin).await.unwrap(), "nothing was read yet");
    store.finish(&file, &Ok(manual())).await.unwrap();

    assert!(store.reuse(&twin).await.unwrap());
    assert_eq!(reading(&store, &twin).await, Some(manual().reading()));
    assert_eq!(valve(&store, owner, twin.id()).await, [Some(3)]);
    assert!(!store.reuse(&different).await.unwrap());
    assert!(!store.reuse(&foreign).await.unwrap());

    let copy = FileId::generate();
    let unread = FileId::generate();
    let fork = ChatFork {
        chat: Chat::create(owner, PersonaId::first(owner), at(5)),
        messages: Vec::new(),
        files: vec![
            FileCopy {
                from: file.id(),
                to: copy,
            },
            FileCopy {
                from: different.id(),
                to: unread,
            },
        ],
        context: None,
    };
    assert!(store.insert_fork(&fork, 1_000).await.unwrap());
    assert_eq!(store.pages(owner, copy).await.unwrap(), manual().pages);
    assert_eq!(valve(&store, owner, copy).await, [Some(3)]);
    let unread = FileRepository::get(&store, owner, unread).await.unwrap();
    assert_eq!(unread.unwrap().reading(), None);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_word_file_is_found_by_heading_and_so_is_its_copy(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let chat = chat(&store, owner).await;
    turn(&store, owner, true).await;
    let file = upload(&store, &chat, MediaType::Docx, 1, 0).await;
    let next = store.unread(None).await.unwrap().unwrap();
    assert_eq!(next.id(), file.id());

    let texts = ["Before".to_owned(), "# Care\nOil the hinge.".to_owned()];
    let document = Document::new(MediaType::Docx, &texts);
    store.finish(&file, &Ok(document.clone())).await.unwrap();
    let copy = upload(&store, &chat, MediaType::Docx, 1, 1).await;
    assert!(store.reuse(&copy).await.unwrap());
    for id in [file.id(), copy.id()] {
        let found = store.search_files(owner, &[id], "hinge", 9).await.unwrap();
        assert_eq!(found[0].passage.heading.as_deref(), Some("Care"));
        assert_eq!(found[0].passage.page, None);
        let stored = FileRepository::get(&store, owner, id).await.unwrap();
        let stored = stored.unwrap();
        assert_eq!(Some(stored.token_estimate()), document.token_estimate());
        assert_eq!(stored.page_count(), Some(1), "as uploaded");
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_file_is_read_on_from_a_piece_or_a_page_by_its_owner(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let other = user(&store).await;
    let file = pdf(&store, &chat(&store, owner).await, 1, 0).await;
    store.finish(&file, &Ok(manual())).await.unwrap();
    let read = async |user, start, limit| {
        let found = store.read_file(user, file.id(), start, limit).await;
        let found = found.unwrap();
        found.iter().map(|piece| piece.part).collect::<Vec<_>>()
    };
    assert_eq!(read(owner, ReadFrom::Part(1), 9).await, [1, 2]);
    assert_eq!(read(owner, ReadFrom::Part(1), 1).await, [1]);
    assert_eq!(read(owner, ReadFrom::Page(3), 9).await, [2]);
    for start in [ReadFrom::Part(3), ReadFrom::Page(2), ReadFrom::Page(4)] {
        assert!(read(owner, start, 9).await.is_empty(), "{start:?}");
    }
    assert!(read(other, ReadFrom::Part(1), 9).await.is_empty());
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn a_failure_is_forgotten_for_every_copy_of_the_same_user(pool: DbPool) {
    let store = store(pool).await;
    let (owner, other) = (user(&store).await, user(&store).await);
    let (mine, theirs) = (chat(&store, owner).await, chat(&store, other).await);
    let file = pdf(&store, &mine, 1, 0).await;
    let copy = pdf(&store, &mine, 1, 1).await;
    let different = pdf(&store, &mine, 2, 2).await;
    let foreign = pdf(&store, &theirs, 1, 3).await;
    let failure = ReadFailure::Damaged;
    for file in [&file, &copy, &different, &foreign] {
        store.finish(file, &Err(failure)).await.unwrap();
    }

    store.forget_failure(&file).await.unwrap();
    assert_eq!(reading(&store, &file).await, None);
    assert_eq!(reading(&store, &copy).await, None);
    let failed = Some(Reading::Failed(failure));
    assert_eq!(reading(&store, &different).await, failed);
    assert_eq!(reading(&store, &foreign).await, failed);

    store.finish(&file, &Ok(manual())).await.unwrap();
    store.forget_failure(&file).await.unwrap();
    assert_eq!(reading(&store, &file).await, Some(manual().reading()));
}

/// A document of three pages with text on the second only.
fn half_scanned() -> Document {
    let pages = ["", "The valve shuts.", ""].map(str::to_owned);
    Document::new(MediaType::Pdf, &pages)
}

fn piece(page: &DocumentPage) -> Piece {
    Piece {
        page: Some(page.page),
        heading: None,
        text: page.text.clone(),
        scanned: page.scanned,
    }
}

fn scanned(page: u32, text: &str) -> DocumentPage {
    DocumentPage {
        page,
        text: text.to_owned(),
        scanned: true,
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
async fn scanned_pages_are_read_one_by_one_and_go_after_the_others(pool: DbPool) {
    let store = store(pool).await;
    let owner = user(&store).await;
    let chats = chat(&store, owner).await;
    let file = pdf(&store, &chats, 1, 0).await;
    let next = async |most| {
        let next = store.unscanned(None, most).await.unwrap();
        next.map(|(file, page)| (file.id(), page))
    };
    assert_eq!(next(9).await, None, "not read yet");
    store.finish(&file, &Ok(half_scanned())).await.unwrap();
    assert_eq!(next(9).await, None, "off");
    turn(&store, owner, true).await;
    assert_eq!(next(2).await, Some((file.id(), 1)));

    assert_eq!(next(1).await, None, "too long to start by itself");
    store.request_scan(&file).await.unwrap();
    assert_eq!(next(1).await, Some((file.id(), 1)));

    let page = scanned(1, "A scanned valve.");
    let pieces = [piece(&page)];
    store.finish_scan(&file, &page, &pieces, 77).await.unwrap();
    assert_eq!(next(1).await, Some((file.id(), 3)));
    let known = async || {
        let known = store.known_scan(None).await.unwrap();
        known.map(|(file, page, text)| (file.id(), page, text))
    };
    let theirs = user(&store).await;
    turn(&store, theirs, true).await;
    let theirs = pdf(&store, &chat(&store, theirs).await, 1, 9).await;
    store.finish(&theirs, &Ok(half_scanned())).await.unwrap();
    assert_eq!(known().await, None, "another user");
    let copy = pdf(&store, &chats, 1, 9).await;
    store.finish(&copy, &Ok(half_scanned())).await.unwrap();
    let text = "A scanned valve.".to_owned();
    assert_eq!(known().await, Some((copy.id(), 1, text)));
    for file in [&theirs, &copy] {
        FileRepository::delete(&store, file.user_id(), file.id())
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO file_scans (file_id, page, content) VALUES ($1, 3, 'Brought back.')")
        .bind(file.id().uuid())
        .execute(store.pool())
        .await
        .unwrap();
    let text = "Brought back.".to_owned();
    assert_eq!(
        known().await,
        Some((file.id(), 3, text)),
        "from an account that was encrypted"
    );
    let copy = pdf(&store, &chats, 1, 9).await;
    assert!(store.reuse(&copy).await.unwrap());

    store
        .finish_scan(&file, &scanned(3, ""), &[], 77)
        .await
        .unwrap();
    assert_eq!(
        next(1).await,
        Some((copy.id(), 3)),
        "a copy goes on where the file was"
    );
    let ready = Reading::Ready {
        text_bytes: 77,
        blank_pages: 1,
        unscanned_pages: 0,
        scan_requested: true,
    };
    assert_eq!(reading(&store, &file).await, Some(ready));
    let pages = store.pages(owner, file.id()).await.unwrap();
    let pages: Vec<(u32, bool)> = pages.iter().map(|page| (page.page, page.scanned)).collect();
    assert_eq!(pages, [(1, true), (2, false)]);
    for start in [ReadFrom::Page(1), ReadFrom::Part(2)] {
        let found = store.read_file(owner, file.id(), start, 9).await.unwrap();
        let found: Vec<(u32, bool)> = found
            .iter()
            .map(|passage| (passage.part, passage.scanned))
            .collect();
        assert_eq!(found, [(2, true), (1, false)], "in the order of the pages");
    }

    FileRepository::delete(&store, owner, file.id())
        .await
        .unwrap();
    store.finish_scan(&file, &page, &pieces, 77).await.unwrap();
}
