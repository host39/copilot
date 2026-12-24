use bytes::Bytes;

use super::*;
use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::file::{FileLimits, FileOwner, FileService, MediaType, Reading};
use crate::domains::settings::{SettingsService, SettingsUpdate};
use crate::shared::actor::Actor;
use crate::shared::errors::DomainError;
use crate::shared::ids::PersonaId;
use crate::testing::{FixedClock, MemoryStore, ScriptedReader, actor};

struct Fixture {
    documents: DocumentService,
    reader: Arc<ScriptedReader>,
    store: Arc<MemoryStore>,
    clock: Arc<FixedClock>,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    let reader = Arc::new(ScriptedReader::default());
    Fixture {
        documents: DocumentService::new(store.clone(), store.clone(), reader.clone()),
        reader,
        store,
        clock,
    }
}

impl Fixture {
    async fn turn(&self, user: &Actor, on: bool) {
        let change = SettingsUpdate {
            documents: Some(on),
            ..SettingsUpdate::default()
        };
        SettingsService::new(self.store.clone(), self.clock.clone())
            .update(user, change)
            .await
            .unwrap();
    }

    /// Uploads a file to a new chat.
    async fn upload(&self, user: &Actor, name: &str, content: &str) -> StoredFile {
        let chat = Chat::create(
            user.user_id,
            PersonaId::first(user.user_id),
            crate::ports::clock::Clock::now(&*self.clock),
        );
        ChatRepository::insert(&*self.store, &chat).await.unwrap();
        let files = FileService::new(
            self.store.clone(),
            self.store.clone(),
            self.store.clone(),
            self.store.clone(),
            self.clock.clone(),
            FileLimits::default(),
        );
        let bytes = Bytes::from(content.to_owned());
        files
            .upload(user, FileOwner::Chat(chat.id()), name, bytes)
            .await
            .unwrap()
    }

    async fn stored(&self, file: &StoredFile) -> StoredFile {
        FileRepository::get(&*self.store, file.user_id(), file.id())
            .await
            .unwrap()
            .unwrap()
    }
}

fn text(text: &str) -> DomainResult<Result<Vec<String>, ReadFailure>> {
    Ok(Ok(vec![text.to_owned()]))
}

#[tokio::test]
async fn only_the_documents_of_users_who_want_it_are_read() {
    let f = fixture();
    let user = actor();
    let old = f.upload(&user, "old.pdf", "%PDF-1.7 old").await;
    f.upload(&user, "notes.txt", "Text").await;
    assert_eq!(f.documents.next(None).await.unwrap(), None);

    f.turn(&user, true).await;
    f.reader.push(text("Found"));
    let read = f.documents.next(None).await.unwrap();
    assert_eq!(read, Some(user.user_id), "also what was there before");
    assert!(f.stored(&old).await.text_bytes().is_some());
    assert_eq!(f.documents.next(read).await.unwrap(), None);

    f.turn(&user, false).await;
    f.upload(&user, "new.pdf", "%PDF-1.7 new").await;
    assert_eq!(f.documents.next(None).await.unwrap(), None);
    assert!(f.stored(&old).await.text_bytes().is_some(), "kept");
}

#[tokio::test]
async fn users_take_turns() {
    let f = fixture();
    let (first, second) = (actor(), actor());
    for user in [&first, &second] {
        f.turn(user, true).await;
    }
    for (user, name) in [(&first, "1"), (&first, "2"), (&second, "3")] {
        f.upload(user, &format!("{name}.pdf"), &format!("%PDF-1.7 {name}"))
            .await;
        f.reader.push(text(name));
    }
    let mut last = None;
    let mut order = Vec::new();
    while let Some(user) = f.documents.next(last).await.unwrap() {
        order.push(user);
        last = Some(user);
    }
    let (first, second) = (first.user_id, second.user_id);
    assert_eq!(order, [first, second, first]);
}

#[tokio::test]
async fn the_same_bytes_are_read_once_for_each_user() {
    let f = fixture();
    let (user, other) = (actor(), actor());
    let content = "%PDF-1.7 same";
    for user in [&user, &other] {
        f.turn(user, true).await;
    }
    f.upload(&user, "a.pdf", content).await;
    f.reader.push(text("Secret plan"));
    let last = f.documents.next(None).await.unwrap();

    let copy = f.upload(&user, "b.pdf", content).await;
    f.documents.next(last).await.unwrap();
    let pages = f.store.pages(user.user_id, copy.id()).await.unwrap();
    assert_eq!(pages[0].text, "Secret plan");

    f.upload(&other, "c.pdf", content).await;
    f.reader.push(text("Secret plan"));
    f.documents.next(None).await.unwrap();
    assert_eq!(f.reader.left(), 0, "another user's text is not reused");
}

#[tokio::test]
async fn a_failure_of_the_document_is_final_and_one_of_the_server_is_not() {
    let f = fixture();
    let user = actor();
    f.turn(&user, true).await;
    let file = f.upload(&user, "a.pdf", "%PDF-1.7").await;
    f.reader.push(Err(DomainError::Internal {
        key: "documents.reader.start.failed".to_owned(),
        source: None,
    }));
    assert!(f.documents.next(None).await.is_err());
    assert_eq!(f.stored(&file).await.reading(), None);

    f.reader.push(Ok(Err(ReadFailure::Encrypted)));
    f.documents.next(None).await.unwrap();
    let failed = f.stored(&file).await;
    assert_eq!(
        failed.reading(),
        Some(Reading::Failed(ReadFailure::Encrypted))
    );
    assert_eq!(failed.media(), Some(MediaType::Pdf));
    assert_eq!(f.documents.next(None).await.unwrap(), None);
}

#[tokio::test]
async fn a_failed_document_is_read_again_when_asked() {
    let f = fixture();
    let (user, other) = (actor(), actor());
    f.turn(&user, true).await;
    let file = f.upload(&user, "a.pdf", "%PDF-1.7 same").await;
    let copy = f.upload(&user, "b.pdf", "%PDF-1.7 same").await;
    f.reader.push(Ok(Err(ReadFailure::TooComplex)));
    while f.documents.next(None).await.unwrap().is_some() {}
    let failed = Some(Reading::Failed(ReadFailure::TooComplex));
    assert_eq!(f.stored(&copy).await.reading(), failed);

    let denied = f.documents.retry(&other, file.id()).await.unwrap_err();
    assert!(matches!(denied, DomainError::EntityNotFound { .. }));
    let waiting = f.documents.retry(&user, file.id()).await.unwrap();
    assert_eq!(waiting.reading(), None);
    f.reader.push(text("Found"));
    while f.documents.next(None).await.unwrap().is_some() {}
    assert!(f.stored(&file).await.text_bytes().is_some());
    assert!(f.stored(&copy).await.text_bytes().is_some());

    f.documents.retry(&user, file.id()).await.unwrap();
    assert!(f.stored(&file).await.text_bytes().is_some(), "kept");
    assert!(!f.documents.is_reading(file.id()));
}
