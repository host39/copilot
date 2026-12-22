use bytes::Bytes;

use super::*;
use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::document::{DocumentService, NewEmbedding};
use crate::domains::file::{FileLimits, FileOwner, FileService};
use crate::domains::provider::{Connections, NewProvider, Preset, Provider};
use crate::domains::settings::{SettingsService, SettingsUpdate};
use crate::ports::clock::Clock;
use crate::shared::net::NetworkScope;
use crate::testing::{FixedClock, MemoryStore, ScriptedReader, WordEmbedder, actor, admin};

struct Fixture {
    store: Arc<MemoryStore>,
    clock: Arc<FixedClock>,
    reader: Arc<ScriptedReader>,
    embedder: Arc<WordEmbedder>,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    Fixture {
        store: Arc::new(MemoryStore::new(clock.clone())),
        clock,
        reader: Arc::default(),
        embedder: Arc::default(),
    }
}

fn model(id: &str) -> EmbeddingModel {
    let local = NewProvider::new("local", Preset::Ollama);
    let local = Provider::define(local, NetworkScope::Private).unwrap();
    let connections = Connections::new(vec![local], None).unwrap();
    let input = NewEmbedding {
        model: format!("local/{id}"),
        dimensions: Some(64),
        query_prefix: "query: ".to_owned(),
        document_prefix: "{title}: ".to_owned(),
        price: 1.0,
    };
    EmbeddingModel::define(input, &connections).unwrap()
}

impl Fixture {
    /// The service as it is after a start with `model`.
    fn start(&self, id: &str) -> (Arc<Embeddings>, DocumentService) {
        let embeddings = Arc::new(Embeddings::new(
            Some(model(id)),
            self.store.clone(),
            self.store.clone(),
            self.store.clone(),
            self.embedder.clone(),
        ));
        let documents =
            DocumentService::new(self.store.clone(), self.store.clone(), self.reader.clone())
                .with_embeddings(Some(embeddings.clone()));
        (embeddings, documents)
    }

    async fn turn(&self, user: &Actor, on: bool) {
        let change = SettingsUpdate {
            documents: Some(on),
            ..SettingsUpdate::default()
        };
        let settings = SettingsService::new(self.store.clone(), self.clock.clone());
        settings.update(user, change).await.unwrap();
    }

    async fn upload(&self, user: &Actor, name: &str, content: &str) -> StoredFile {
        let chat = Chat::create(user.user_id, self.clock.now());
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
        let owner = FileOwner::Chat(chat.id());
        files.upload(user, owner, name, bytes).await.unwrap()
    }
}

/// Works until nothing is left, and gives the users in the order they were served.
async fn work(documents: &DocumentService) -> Vec<UserId> {
    let mut served = Vec::new();
    while let Some(user) = documents.next(served.last().copied()).await.unwrap() {
        served.push(user);
        assert!(served.len() < 100, "the work ends");
    }
    served
}

const MANUAL: &str = "The valve shuts at 80 degrees.";

#[tokio::test]
async fn text_files_and_documents_get_vectors_and_are_found_by_meaning() {
    let f = fixture();
    let (embeddings, documents) = f.start("gemma");
    let (user, other) = (actor(), actor());
    assert_eq!(documents.next(None).await.unwrap(), None);
    let notes = f.upload(&user, "notes.txt", MANUAL).await;
    let pdf = f.upload(&user, "bread.pdf", "%PDF-1.7 bread").await;
    f.upload(&other, "private.txt", "Heat stops here").await;
    assert_eq!(documents.next(None).await.unwrap(), None);
    assert!(f.embedder.asked().is_empty(), "nobody turned documents on");

    f.turn(&user, true).await;
    f.reader.push(Ok(Ok(vec!["Bake it.".to_owned()])));
    assert!(work(&documents).await.iter().all(|id| *id == user.user_id));
    let mut asked = f.embedder.asked();
    asked.sort();
    let expected = ["bread.pdf: Bake it.", &format!("notes.txt: {MANUAL}")];
    assert_eq!(asked, expected);

    let files = [notes.id(), pdf.id()];
    let question = "When is it too hot?";
    let found = embeddings.nearest(user.user_id, &files, question, 1).await;
    assert_eq!(found.unwrap()[0].passage.text, MANUAL);
    assert_eq!(f.embedder.asked(), [format!("query: {question}")]);
    let found = embeddings.nearest(user.user_id, &[], question, 1).await;
    assert!(found.unwrap().is_empty());
    assert!(f.embedder.asked().is_empty(), "nothing to compare with");
}

#[tokio::test]
async fn a_long_file_goes_in_batches_and_goes_on_after_an_error() {
    let f = fixture();
    let (embeddings, documents) = f.start("gemma");
    let user = actor();
    f.turn(&user, true).await;
    documents.next(None).await.unwrap();
    f.upload(&user, "long.txt", &"word ".repeat(12_000)).await;
    documents.next(None).await.unwrap();
    documents.next(None).await.unwrap();
    assert_eq!(f.embedder.asked().len(), EMBEDDING_BATCH);
    f.embedder.fail(Some("The provider rejected its API key."));
    assert!(documents.next(None).await.is_err());
    let status = embeddings.status(&admin()).await.unwrap();
    let error = status.error.as_deref();
    assert_eq!(error, Some("The provider rejected its API key."));
    f.embedder.asked();

    f.embedder.fail(None);
    let (embeddings, documents) = f.start("gemma");
    work(&documents).await;
    let rest = f.embedder.asked().len();
    assert!((1..EMBEDDING_BATCH).contains(&rest), "{rest}");
    let status = embeddings.status(&admin()).await.unwrap();
    assert_eq!((status.work.files, status.error), (0, None));
}

#[tokio::test]
async fn the_same_file_is_sent_once_for_each_user() {
    let f = fixture();
    let (_, documents) = f.start("gemma");
    let (user, other) = (actor(), actor());
    for user in [&user, &other] {
        f.turn(user, true).await;
    }
    documents.next(None).await.unwrap();
    f.upload(&user, "a.txt", MANUAL).await;
    f.upload(&other, "a.txt", MANUAL).await;
    let served = work(&documents).await;
    assert_ne!(served[0], served[1], "users take turns");
    assert_eq!(f.embedder.asked().len(), 2);
    f.upload(&user, "a.txt", MANUAL).await;
    work(&documents).await;
    assert!(f.embedder.asked().is_empty());
}

#[tokio::test]
async fn another_model_sends_nothing_until_an_administrator_confirms() {
    let f = fixture();
    let (_, documents) = f.start("gemma");
    let user = actor();
    f.turn(&user, true).await;
    documents.next(None).await.unwrap();
    let file = f.upload(&user, "a.txt", MANUAL).await;
    work(&documents).await;
    f.embedder.asked();

    let (embeddings, documents) = f.start("other");
    assert_eq!(documents.next(None).await.unwrap(), None);
    let files = [file.id()];
    let found = embeddings.nearest(user.user_id, &files, "hot", 1);
    assert!(
        found.await.unwrap().is_empty(),
        "the old vectors are not used"
    );
    assert!(f.embedder.asked().is_empty());
    for refused in [
        embeddings.status(&user).await,
        embeddings.confirm(&user).await,
    ] {
        assert!(matches!(refused, Err(DomainError::Forbidden { .. })));
    }
    let admin = admin();
    let status = embeddings.status(&admin).await.unwrap();
    assert_eq!((status.confirmed, status.work.files), (false, 1));
    assert!(status.cost > 0.0 && status.work.tokens > 0);

    assert!(embeddings.confirm(&admin).await.unwrap().confirmed);
    work(&documents).await;
    assert_eq!(f.embedder.asked().len(), 1);
    assert_eq!(embeddings.status(&admin).await.unwrap().work.files, 0);
}

#[tokio::test]
async fn a_text_the_service_refuses_holds_up_nothing_else() {
    let f = fixture();
    let (embeddings, documents) = f.start("gemma");
    let (user, other) = (actor(), actor());
    for user in [&user, &other] {
        f.turn(user, true).await;
    }
    documents.next(None).await.unwrap();
    let long = format!("{}{MANUAL} {}", "word ".repeat(1_000), "poison ".repeat(20));
    let long = f.upload(&user, "long.txt", &long).await;
    let poison = f.upload(&user, "poison.txt", "poison").await;
    let theirs = f.upload(&other, "bread.txt", "Bake it.").await;
    f.embedder.refuse("poison");
    work(&documents).await;
    let status = embeddings.status(&admin()).await.unwrap();
    assert_eq!((status.work.files, status.error), (0, None));

    for (user, file, found) in [
        (&user, &long, true),
        (&user, &poison, false),
        (&other, &theirs, true),
    ] {
        let files = [file.id()];
        let near = embeddings.nearest(user.user_id, &files, "hot bread", 9);
        let near = near.await.unwrap();
        assert_eq!(!near.is_empty(), found, "{}", file.name());
        assert!(near.iter().all(|hit| !hit.passage.text.contains("poison")));
    }
}
