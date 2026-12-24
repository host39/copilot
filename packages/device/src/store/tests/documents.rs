//! What is read from documents, and the search in it.

use copilot_core::testing::ScriptedReader;
use copilot_core::{
    Connections, Document, DocumentPage, DocumentReader, DocumentRepository, DocumentService,
    EmbeddingModel, ModelTag, NewEmbedding, NoteRepository, NoteSearch, ReadFailure, Reading,
    ScanRepository, Scans, SettingsService, SettingsUpdate, VectorRepository,
};

use super::*;
use crate::store::tests::notes::{asked, folded, save, summary};

async fn add(store: &Store, chat: ChatId, name: &str, media: MediaType, bytes: &str) -> StoredFile {
    let measured = Measured {
        media_type: media,
        size_bytes: bytes.len() as u64,
        sha256: std::array::from_fn(|index| bytes.as_bytes().get(index).copied().unwrap_or(0)),
        token_estimate: 1,
        page_count: None,
    };
    let owner = FileOwner::Chat(chat);
    let file = StoredFile::create(store.user, owner, name, measured, at(0)).unwrap();
    let bytes = Bytes::from(bytes.to_owned());
    assert!(store.create(&file, bytes, 100_000).await.unwrap());
    file
}

async fn turn_on(store: &Store) {
    let update = SettingsUpdate {
        documents: Some(true),
        ..SettingsUpdate::default()
    };
    let settings = SettingsService::new(Arc::new(store.clone()), Arc::clone(&store.clock));
    let actor = copilot_core::Actor::new(store.user, false);
    settings.update(&actor, update).await.unwrap();
}

async fn reading(store: &Store, file: &StoredFile) -> Option<Reading> {
    let file = FileRepository::get(store, store.user, file.id()).await;
    file.unwrap().unwrap().reading()
}

fn read(pages: &[&str]) -> Result<Document, ReadFailure> {
    let pages: Vec<String> = pages.iter().map(|page| (*page).to_owned()).collect();
    Ok(Document::new(MediaType::Pdf, &pages))
}

fn tag(model: &str) -> ModelTag {
    let local = NewProvider::new("local", Preset::Ollama);
    let local = Provider::define(local, NetworkScope::Private).unwrap();
    let input = NewEmbedding {
        model: format!("local/{model}"),
        ..NewEmbedding::default()
    };
    let connections = Connections::new(vec![local], None).unwrap();
    EmbeddingModel::define(input, &connections).unwrap().tag()
}

async fn next(store: &Store, most: u32) -> Option<(FileId, u32)> {
    let next = store.unscanned(None, most).await.unwrap();
    next.map(|(file, page)| (file.id(), page))
}

#[tokio::test]
async fn a_document_is_read_once_and_its_record_changes_only_with_its_size() {
    let (_folder, store, user) = store();
    let chat = chat(&store, user).await;
    let file = add(&store, chat.id(), "a.pdf", MediaType::Pdf, "one").await;
    assert!(store.unread(None).await.unwrap().is_none(), "off");
    turn_on(&store).await;
    let unread = store.unread(None).await.unwrap().unwrap();
    assert_eq!(unread.id(), file.id());
    dirty(&store).await;

    let outcome = read(&["Turn the valve.", "", "Close the lid."]);
    store.finish(&file, &outcome).await.unwrap();
    assert!(store.unread(None).await.unwrap().is_none());
    assert_eq!(
        reading(&store, &file).await,
        Some(outcome.unwrap().reading())
    );
    let of_file = HashSet::from([(RecordKind::File, file.id().uuid())]);
    assert_eq!(dirty(&store).await, of_file, "it has three pages");
    let hits = store.search_files(user, &[file.id()], "valve", 9).await;
    assert_eq!(hits.unwrap()[0].passage.page, Some(1));

    let copy = add(&store, chat.id(), "b.pdf", MediaType::Pdf, "one").await;
    assert!(store.reuse(&copy).await.unwrap());
    assert_eq!(reading(&store, &copy).await, reading(&store, &file).await);
    let hits = store.search_files(user, &[copy.id()], "lid", 9).await;
    assert_eq!(hits.unwrap()[0].passage.name, "b.pdf");

    let damaged = add(&store, chat.id(), "c.pdf", MediaType::Pdf, "two").await;
    assert!(!store.reuse(&damaged).await.unwrap());
    let failure = ReadFailure::Damaged;
    store.finish(&damaged, &Err(failure)).await.unwrap();
    assert_eq!(
        reading(&store, &damaged).await,
        Some(Reading::Failed(failure))
    );
    store.forget_failure(&damaged).await.unwrap();
    let unread = store.unread(None).await.unwrap().unwrap();
    assert_eq!(unread.id(), damaged.id());
}

struct Nowhere;

#[async_trait::async_trait]
impl Server for Nowhere {
    async fn content(&self, _id: FileId) -> DomainResult<Option<Bytes>> {
        Ok(None)
    }

    async fn claim(&self, _record: Outgoing) -> DomainResult<Option<(String, i64)>> {
        Ok(None)
    }
}

#[tokio::test]
async fn a_file_that_nobody_has_does_not_hold_up_the_others() {
    let (_folder, store, user) = store();
    let chat = chat(&store, user).await;
    turn_on(&store).await;
    let gone = add(&store, chat.id(), "a.pdf", MediaType::Pdf, "one").await;
    store
        .write("test", |db| db.execute("DELETE FROM file_contents", []))
        .await
        .unwrap();
    store.set_server(Arc::new(Nowhere));
    let here = add(&store, chat.id(), "b.pdf", MediaType::Pdf, "two").await;

    let reader = Arc::new(ScriptedReader::default());
    reader.push(Ok(Ok(vec!["Text".to_owned()])));
    let shared = Arc::new(store.clone());
    let documents = DocumentService::new(shared.clone(), shared, reader);
    let first = store.unread(None).await.unwrap().unwrap();
    assert_eq!(first.id(), here.id(), "its content is here");
    while documents.next(None).await.unwrap().is_some() {}
    assert!(reading(&store, &here).await.is_some());
    assert!(reading(&store, &gone).await.is_none());
    store.look_again();
    assert!(store.unread(None).await.unwrap().is_some());
}

#[tokio::test]
async fn a_scanned_page_is_paid_for_once() {
    let (_folder, store, user) = store();
    tokio::spawn({
        // An exchange without a server.
        let store = store.clone();
        async move {
            loop {
                store.changed().await;
                store.take_waiting();
            }
        }
    });
    let chat = chat(&store, user).await;
    turn_on(&store).await;
    let file = add(&store, chat.id(), "a.pdf", MediaType::Pdf, "one").await;
    let half = || read(&["", "Printed."]);
    store.finish(&file, &half()).await.unwrap();
    assert_eq!(next(&store, 0).await, None, "waits for the person");
    store.request_scan(&file).await.unwrap();
    assert_eq!(next(&store, 0).await, Some((file.id(), 1)));
    dirty(&store).await;

    let page = DocumentPage {
        page: 1,
        text: "A scanned valve.".to_owned(),
        scanned: true,
    };
    let piece = Piece {
        page: Some(1),
        heading: None,
        text: page.text.clone(),
        scanned: true,
    };
    let pieces = [piece];
    store.finish_scan(&file, &page, &pieces, 40).await.unwrap();
    let of_file = HashSet::from([(RecordKind::File, file.id().uuid())]);
    assert_eq!(dirty(&store).await, of_file, "the other devices get it");
    assert_eq!(next(&store, 9).await, None);
    let found = store.read_file(user, file.id(), ReadFrom::Part(2), 9);
    let found: Vec<u32> = found.await.unwrap().iter().map(|hit| hit.part).collect();
    assert_eq!(found, [2, 1], "in the order of the pages");

    // The same bytes, read again: the text of the scan is known without a model.
    let copy = add(&store, chat.id(), "b.pdf", MediaType::Pdf, "one").await;
    store.finish(&copy, &half()).await.unwrap();
    let shared = Arc::new(store.clone());
    let reader: Arc<dyn DocumentReader> = Arc::new(ScriptedReader::default());
    let gateway = Arc::new(copilot_core::testing::ScriptedGateway::new());
    let scans = Scans::new(
        None,
        shared.clone(),
        shared.clone(),
        reader.clone(),
        gateway,
    );
    let documents =
        DocumentService::new(shared.clone(), shared, reader).with_scans(Some(Arc::new(scans)));
    assert!(documents.next(None).await.unwrap().is_some());
    assert!(documents.next(None).await.unwrap().is_none());
    let hits = store.search_files(user, &[copy.id()], "scanned", 9).await;
    assert_eq!(hits.unwrap().len(), 1);
}

#[tokio::test]
async fn vectors_belong_to_one_model_and_say_what_is_close() {
    let (_folder, store, user) = store();
    let chat = chat(&store, user).await;
    turn_on(&store).await;
    let text = |name, bytes| add(&store, chat.id(), name, MediaType::Text, bytes);
    let (one, two) = (text("a.txt", "one").await, text("b.txt", "two").await);
    let (old, new) = (tag("old"), tag("new"));
    assert!(store.confirmed(old).await.unwrap());
    assert_eq!(store.work(old).await.unwrap().files, 2);

    for file in [&one, &two] {
        let unindexed = store.unindexed_text(None).await.unwrap().unwrap();
        let piece = |text: &str| Piece {
            page: None,
            heading: None,
            text: text.to_owned(),
            scanned: false,
        };
        assert_eq!(unindexed.id(), file.id());
        let pieces = [piece("First."), piece("Second.")];
        store.index(user, file.id(), &pieces).await.unwrap();
    }
    assert!(store.unindexed_text(None).await.unwrap().is_none());
    let unfinished = store.unfinished(old, None).await.unwrap().unwrap();
    assert_eq!(unfinished.id(), one.id());
    assert_eq!(store.missing(old, &one, 1).await.unwrap().len(), 1);
    let given = [(1, Some(vec![3.0, 4.0])), (2, None)];
    store.store_vectors(old, &one, &given).await.unwrap();
    assert!(store.missing(old, &one, 9).await.unwrap().is_empty());
    store.finish_vectors(old, &one).await.unwrap();
    let given = [(1, Some(vec![0.0, 2.0])), (2, Some(vec![1.0, 0.0, 0.0]))];
    store.store_vectors(old, &two, &given).await.unwrap();
    store.finish_vectors(old, &two).await.unwrap();
    assert_eq!(store.work(old).await.unwrap().files, 0);

    let files = [one.id(), two.id()];
    let near = store.nearest(old, user, &files, &[0.0, 7.0], 9).await;
    let near: Vec<(FileId, f32)> = near
        .unwrap()
        .iter()
        .map(|hit| (hit.passage.file_id, (hit.score * 100.0).round()))
        .collect();
    assert_eq!(near, [(two.id(), 100.0), (one.id(), 80.0)], "of one length");
    let near = store.nearest(old, user, &[one.id()], &[1.0, 0.0], 9).await;
    assert_eq!(near.unwrap().len(), 1, "only in the files of the chat");

    let copy = text("a.txt", "one").await;
    store.index(user, copy.id(), &[]).await.unwrap();
    assert!(store.reuse_vectors(old, &copy).await.unwrap());

    assert!(!store.any_vector(new, user, &files).await.unwrap());
    store.store_vectors(new, &one, &given).await.unwrap();
    assert!(store.confirmed(new).await.unwrap());
    assert_eq!(store.work(new).await.unwrap().files, 3, "all over again");
    assert!(!store.any_vector(new, user, &files).await.unwrap());
}

#[tokio::test]
async fn notes_are_found_by_meaning_and_given_again_after_a_correction() {
    let (_folder, store, user) = store();
    let (reader, _) = asked(&store, user).await;
    let (trip, said) = asked(&store, user).await;
    let written = folded(&summary(user, trip, said[2], 10), &[(1, "one"), (3, "two")]);
    save(&store, &written).await;
    let model = tag("old");
    assert!(store.confirmed(model).await.unwrap());
    let left = async || store.unembedded_notes(model, None, 9).await.unwrap();
    assert!(left().await.is_empty(), "off");
    turn_on(&store).await;
    let mut notes = left().await;
    assert_eq!(store.work(model).await.unwrap().notes, 2);
    let given = [Some(vec![3.0, 4.0]), Some(vec![0.0, 2.0])];
    store
        .store_note_vectors(model, &notes, &given)
        .await
        .unwrap();
    assert!(left().await.is_empty());

    let near = async |scope: Option<ChatScope>, filter: ChatFilter| {
        let search = NoteSearch {
            reader,
            scope: scope.as_ref(),
            filter: &filter,
        };
        let near = store.nearest_notes(model, user, &search, &[0.0, 7.0], 9);
        let near = near.await.unwrap().into_iter();
        near.map(|entry| entry.note.content).collect::<Vec<_>>()
    };
    let all = Some(ChatScope::Account);
    assert_eq!(
        near(all.clone(), ChatFilter::default()).await,
        ["two", "one"]
    );
    assert!(near(None, ChatFilter::default()).await.is_empty());
    let early = ChatFilter {
        before: Some(at(2)),
        ..ChatFilter::default()
    };
    let picked = Some(ChatScope::Chats(vec![trip]));
    assert_eq!(near(picked, early).await, ["one"]);

    let corrected = &mut notes[1].note;
    corrected.content = "three".to_owned();
    corrected.corrected_at = Some(at(20));
    assert!(NoteRepository::update(&store, corrected).await.unwrap());
    assert_eq!(near(all.clone(), ChatFilter::default()).await, ["one"]);
    let again = left().await;
    assert_eq!(again[0].note.content, "three");
    store
        .store_note_vectors(model, &again, &[None])
        .await
        .unwrap();
    assert!(left().await.is_empty(), "a refused one is not sent again");
    assert!(store.any_note_vector(model, user).await.unwrap());

    let new = tag("new");
    assert!(!store.any_note_vector(new, user).await.unwrap());
    assert!(store.confirmed(new).await.unwrap());
    assert_eq!(store.work(new).await.unwrap().notes, 2, "all over again");
}
