use super::*;
use crate::domains::chat::{Chat, ChatRepository};
use crate::domains::document::DocumentService;
use crate::domains::file::{FileLimits, FileOwner, FileService};
use crate::domains::provider::{NewProvider, Preset, Provider};
use crate::domains::retrieval::{ReadFrom, RetrievalRepository};
use crate::domains::settings::{SettingsService, SettingsUpdate};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::ids::PersonaId;
use crate::shared::net::NetworkScope;
use crate::testing::{FixedClock, MemoryStore, ScriptedGateway, ScriptedReader, actor};

fn connections() -> Connections {
    let local = NewProvider::new("local", Preset::Ollama);
    let local = Provider::define(local, NetworkScope::Private).unwrap();
    Connections::new(vec![local], None).unwrap()
}

fn input() -> NewScans {
    NewScans {
        model: "local/reader".to_owned(),
        prompt: None,
        max_pages: 2,
        page_price: 0.5,
    }
}

struct Fixture {
    store: Arc<MemoryStore>,
    clock: Arc<FixedClock>,
    reader: Arc<ScriptedReader>,
    gateway: Arc<ScriptedGateway>,
    documents: DocumentService,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    let reader = Arc::new(ScriptedReader::default());
    let gateway = Arc::new(ScriptedGateway::new());
    let model = ScanModel::define(input(), &connections()).unwrap();
    let (files, pages) = (store.clone(), store.clone());
    let scans = Scans::new(Some(model), pages, files, reader.clone(), gateway.clone());
    let documents = DocumentService::new(store.clone(), store.clone(), reader.clone())
        .with_scans(Some(Arc::new(scans)));
    Fixture {
        store,
        clock,
        reader,
        gateway,
        documents,
    }
}

impl Fixture {
    async fn user(&self) -> Actor {
        let user = actor();
        let on = SettingsUpdate {
            documents: Some(true),
            ..SettingsUpdate::default()
        };
        let settings = SettingsService::new(self.store.clone(), self.clock.clone());
        settings.update(&user, on).await.unwrap();
        user
    }

    /// A PDF whose pages have these texts, read.
    async fn upload(&self, user: &Actor, end: &str, pages: &[&str]) -> StoredFile {
        let chat = Chat::create(
            user.user_id,
            PersonaId::first(user.user_id),
            self.clock.now(),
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
        let owner = FileOwner::Chat(chat.id());
        let bytes = Bytes::from(format!("%PDF-1.7 {end}"));
        let file = files.upload(user, owner, "a.pdf", bytes).await.unwrap();
        let pages = pages.iter().map(|page| (*page).to_owned()).collect();
        self.reader.push(Ok(Ok(pages)));
        self.documents.next(None).await.unwrap();
        self.stored(&file).await
    }

    async fn stored(&self, file: &StoredFile) -> StoredFile {
        let stored = FileRepository::get(&*self.store, file.user_id(), file.id());
        stored.await.unwrap().unwrap()
    }

    fn answers(&self, text: &str) {
        self.gateway.push_events(vec![
            LlmEvent::TextDelta {
                index: 0,
                text: text.to_owned(),
            },
            LlmEvent::Finished {
                reason: FinishReason::Stop,
                refusal: None,
            },
        ]);
    }

    fn work(&self, file: &StoredFile) -> Option<ScanWork> {
        self.documents.scans().unwrap().work(file)
    }
}

fn trouble() -> DomainError {
    DomainError::upstream("Away.", "PROVIDER_UNREACHABLE")
}

#[tokio::test]
async fn a_scanned_page_becomes_text_that_says_where_it_is_from() {
    let f = fixture();
    let user = f.user().await;
    let file = f.upload(&user, "", &["Typed one", "", "Typed three"]).await;
    let left = ScanWork {
        pages: 1,
        waits: false,
        cost: Some(0.5),
    };
    assert_eq!(f.work(&file), Some(left));

    f.answers(" Total\0 42 \n");
    let served = f.documents.next(None).await.unwrap();
    assert_eq!(served, Some(user.user_id));
    assert_eq!(f.documents.next(None).await.unwrap(), None);
    let request = &f.gateway.requests()[0];
    let picture = LlmPart::Image {
        media_type: "image/png".to_owned(),
        data: Bytes::from_static(b"picture 2"),
    };
    let sent = [LlmPart::Text(SCAN_PROMPT.to_owned()), picture];
    assert_eq!(
        (request.model.as_str(), &request.messages[0].parts[..]),
        ("reader", &sent[..])
    );

    let file = f.stored(&file).await;
    assert_eq!(f.work(&file), None);
    let pages = f.store.pages(user.user_id, file.id()).await.unwrap();
    let text = document_text(file.media().unwrap(), &pages);
    assert_eq!(
        text,
        "[Page 1]\nTyped one\n\n[Page 2, read from a scan]\nTotal 42\n\n[Page 3]\nTyped three"
    );
    assert_eq!(file.text_bytes(), Some(text.len() as u64));
    let start = ReadFrom::Page(1);
    let found = f.store.read_file(user.user_id, file.id(), start, 9).await;
    let found: Vec<(u32, bool)> = found
        .unwrap()
        .iter()
        .map(|passage| (passage.part, passage.scanned))
        .collect();
    assert_eq!(
        found,
        [(1, false), (3, true), (2, false)],
        "in the order of the pages"
    );
}

#[tokio::test]
async fn a_long_scan_waits_until_its_user_asks() {
    let f = fixture();
    let (user, other) = (f.user().await, f.user().await);
    let file = f.upload(&user, "", &["", "", ""]).await;
    let waits = |file| f.work(file).map(|work| (work.pages, work.waits));
    assert_eq!(waits(&file), Some((3, true)));
    assert_eq!(f.documents.next(None).await.unwrap(), None);
    assert!(f.gateway.requests().is_empty());

    assert!(
        f.documents.scan(&other, file.id()).await.is_err(),
        "not theirs"
    );
    let file = f.documents.scan(&user, file.id()).await.unwrap();
    assert_eq!(waits(&file), Some((3, false)));
    f.answers("One");
    f.documents.next(None).await.unwrap();
    assert_eq!(waits(&f.stored(&file).await), Some((2, false)));
}

#[tokio::test]
async fn a_page_the_model_refuses_holds_up_nothing_and_an_outage_loses_nothing() {
    let f = fixture();
    let user = f.user().await;
    let file = f.upload(&user, "", &["", ""]).await;
    f.gateway.push_stream_error(trouble());
    f.gateway.push_stream_error(trouble());
    assert!(f.documents.next(None).await.is_err());
    assert_eq!(f.work(&f.stored(&file).await).unwrap().pages, 2);

    f.gateway.push_events(vec![LlmEvent::Finished {
        reason: FinishReason::Refusal,
        refusal: None,
    }]);
    f.answers("Hi!");
    f.documents.next(None).await.unwrap();
    f.answers("Two");
    f.documents.next(None).await.unwrap();
    let file = f.stored(&file).await;
    let ready = Reading::Ready {
        text_bytes: "[Page 2, read from a scan]\nTwo".len() as u64,
        blank_pages: 1,
        unscanned_pages: 0,
        scan_requested: false,
    };
    assert_eq!(file.reading(), Some(ready));
}

#[tokio::test]
async fn a_page_is_sent_once_for_each_user_and_never_without_a_picture() {
    let f = fixture();
    let user = f.user().await;
    let files = [
        f.upload(&user, "", &[""]).await,
        f.upload(&user, "", &[""]).await,
    ];
    // The second upload took over what was read of the first.
    assert_eq!(f.reader.left(), 1);
    f.answers("One");
    while f.documents.next(None).await.unwrap().is_some() {}
    assert_eq!(f.gateway.requests().len(), 1);
    for file in &files {
        assert!(f.stored(file).await.text_bytes().is_some());
    }

    let f = fixture();
    let user = f.user().await;
    let file = f.upload(&user, "undrawable", &[""]).await;
    f.documents.next(None).await.unwrap();
    assert!(f.gateway.requests().is_empty());
    assert_eq!(f.work(&f.stored(&file).await), None);
}

#[tokio::test]
async fn a_model_that_repeats_itself_is_stopped_and_a_blank_page_stays_blank() {
    let f = fixture();
    let user = f.user().await;
    let file = f.upload(&user, "", &[""]).await;
    f.answers(&format!("Cash 11,000\n{}", "Señor\n".repeat(90)));
    f.documents.next(None).await.unwrap();
    let pages = f.store.pages(user.user_id, file.id()).await.unwrap();
    assert_eq!(pages[0].text, "Cash 11,000\nSeñor");

    let blank = f.upload(&user, "blank", &[""]).await;
    f.answers("NO TEXT.\n");
    f.documents.next(None).await.unwrap();
    assert_eq!(f.stored(&blank).await.text_bytes(), None);
    assert_eq!(f.work(&f.stored(&blank).await), None);

    assert_eq!(page_text("```markdown\n\n```"), "");
    assert_eq!(page_text("```\nOne\nTwo\n```\n"), "One\nTwo");
    assert_eq!(page_text("One ``` Two"), "One ``` Two");

    let zeros = format!("Total\n{}", "0\n".repeat(60));
    let line = format!("Name {}", "_".repeat(200));
    for page in [zeros.as_str(), line.as_str(), "", "Short"] {
        assert_eq!(repeats_from(page), None, "{page}");
    }
}

#[test]
fn a_mistake_names_the_setting() {
    type Change = fn(&mut NewScans);
    let cases: [(&str, Change); 6] = [
        ("model", |input| input.model = "reader".to_owned()),
        ("model", |input| input.model = "other/reader".to_owned()),
        ("prompt", |input| input.prompt = Some(" ".to_owned())),
        ("max_pages", |input| input.max_pages = u32::MAX),
        ("page_price", |input| input.page_price = -1.0),
        ("page_price", |input| input.page_price = f64::NAN),
    ];
    for (named, change) in cases {
        let mut input = input();
        change(&mut input);
        let error = ScanModel::define(input, &connections()).expect_err("invalid");
        assert!(error.to_string().starts_with(named), "{error}");
    }
}
