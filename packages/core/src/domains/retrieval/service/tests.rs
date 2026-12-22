use bytes::Bytes;
use chrono::Duration;
use serde_json::{Value, json};

use super::*;
use crate::domains::chat::{Message, MessageRepository, Part, RunMode};
use crate::domains::conversation::{Extension, ExtensionTurn};
use crate::domains::file::{FileLimits, FileService, FileUpdate};
use crate::domains::project::{NewProject, ProjectService};
use crate::domains::retrieval::{SEARCH_CHATS, SEARCH_FILES};
use crate::domains::settings::{Switches, UserSettings};
use crate::shared::ids::ProjectId;
use crate::testing::{FixedClock, MemoryStore, actor};

struct Fixture {
    search: RetrievalService,
    store: Arc<MemoryStore>,
    clock: Arc<FixedClock>,
    user: Actor,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    Fixture {
        search: RetrievalService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            store.clone(),
            clock.clone(),
        ),
        store,
        clock,
        user: actor(),
    }
}

impl Fixture {
    async fn project(&self) -> ProjectId {
        let store = self.store.clone();
        let projects = ProjectService::new(store.clone(), store.clone(), store, self.clock.clone());
        let input = NewProject {
            name: "Health".to_owned(),
            ..NewProject::default()
        };
        projects.create(&self.user, input).await.unwrap().id()
    }

    /// A chat of `user` with one message.
    async fn chat(
        &self,
        user: &Actor,
        title: &str,
        project: Option<ProjectId>,
        text: &str,
    ) -> Chat {
        let chat = Chat::create(user.user_id, self.clock.now())
            .with_project(project)
            .titled_by(title);
        ChatRepository::insert(&*self.store, &chat).await.unwrap();
        let part = Part::Text {
            text: text.to_owned(),
        };
        let message = Message::user(user.user_id, chat.id(), vec![part], self.clock.now());
        self.store.append(user.user_id, &message).await.unwrap();
        chat
    }

    fn settings(&self, search: bool) -> UserSettings {
        let now = self.clock.now();
        let switches = Switches {
            search,
            ..Switches::default()
        };
        UserSettings::empty(self.user.user_id, now).with_switches(switches, now)
    }

    async fn tools(&self, chat: &Chat, search: bool) -> Vec<String> {
        let settings = self.settings(search);
        let offer = self
            .search
            .offer(&self.turn(chat, &settings))
            .await
            .unwrap();
        offer
            .tools
            .iter()
            .map(|tool| tool.alias.to_string())
            .collect()
    }

    fn turn<'a>(&'a self, chat: &'a Chat, settings: &'a UserSettings) -> ExtensionTurn<'a> {
        ExtensionTurn {
            actor: &self.user,
            chat,
            settings,
            tools: true,
            mode: RunMode::Interactive,
            runs: None,
        }
    }

    async fn call(&self, chat: &Chat, name: &str, arguments: Value) -> DomainResult<Value> {
        self.call_with(chat, &self.settings(true), name, arguments)
            .await
    }

    async fn call_with(
        &self,
        chat: &Chat,
        settings: &UserSettings,
        name: &str,
        arguments: Value,
    ) -> DomainResult<Value> {
        let turn = self.turn(chat, settings);
        self.search.call(&turn, name, &arguments).await.unwrap()
    }

    /// The titles of the chats `arguments` finds messages in.
    async fn found(&self, chat: &Chat, arguments: Value) -> Vec<String> {
        let found = self.call(chat, SEARCH_CHATS, arguments).await.unwrap();
        let mut titles: Vec<String> = found["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["chat"].as_str().unwrap().to_owned())
            .collect();
        titles.sort();
        titles
    }

    async fn access(&self, chat: &Chat, mode: ChatAccessMode, chats: Vec<ChatId>) {
        let access = Some(ChatAccess { mode, chats });
        self.search
            .set_access(&self.user, Reader::Chat(chat.id()), access)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_chat_reads_the_chats_its_access_allows() {
    let f = fixture();
    let project = f.project().await;
    let food = f
        .chat(
            &f.user,
            "Nutrition",
            Some(project),
            "Lunch had 600 calories",
        )
        .await;
    f.chat(&f.user, "Exercise", None, "The run burned 400 calories")
        .await;
    f.chat(&actor(), "Stranger", None, "My 900 calories").await;
    let asking = f.chat(&f.user, "Asking", None, "How many calories?").await;
    let words = json!({"query": "calories"});

    let both = f.found(&asking, words.clone()).await;
    assert_eq!(
        both,
        ["Exercise", "Nutrition"],
        "all of the user's, not itself"
    );
    let inside = f
        .chat(&f.user, "Inside", Some(project), "How many calories?")
        .await;
    assert_eq!(f.found(&inside, words.clone()).await, ["Nutrition"]);

    f.access(
        &asking,
        ChatAccessMode::Selected,
        vec![food.id(), asking.id()],
    )
    .await;
    assert_eq!(f.found(&asking, words.clone()).await, ["Nutrition"]);

    for mode in [
        ChatAccessMode::None,
        ChatAccessMode::Selected,
        // It is in no project.
        ChatAccessMode::Project,
    ] {
        f.access(&asking, mode, Vec::new()).await;
        assert!(f.tools(&asking, true).await.is_empty(), "{mode}");
        assert!(f.call(&asking, SEARCH_CHATS, words.clone()).await.is_err());
    }
    let reset = f
        .search
        .set_access(&f.user, Reader::Chat(asking.id()), None)
        .await;
    assert_eq!(reset.unwrap().mode, ChatAccessMode::Account);
}

#[tokio::test]
async fn a_projects_chats_have_its_access_until_one_has_its_own() {
    let f = fixture();
    let agent = f.project().await;
    let food = f
        .chat(&f.user, "Nutrition", None, "Lunch had 600 calories")
        .await;
    f.chat(&f.user, "Exercise", None, "The run burned 400 calories")
        .await;
    let asking = f
        .chat(&f.user, "Asking", Some(agent), "How many calories?")
        .await;
    let words = json!({"query": "calories"});
    let set = async |reader: Reader, mode: ChatAccessMode, chats: Vec<ChatId>| {
        let access = Some(ChatAccess { mode, chats });
        f.search.set_access(&f.user, reader, access).await.unwrap();
    };
    assert!(f.found(&asking, words.clone()).await.is_empty());

    set(Reader::Project(agent), ChatAccessMode::Account, Vec::new()).await;
    let both = f.found(&asking, words.clone()).await;
    assert_eq!(both, ["Exercise", "Nutrition"]);
    let picked = vec![food.id()];
    set(Reader::Project(agent), ChatAccessMode::Selected, picked).await;
    assert_eq!(f.found(&asking, words.clone()).await, ["Nutrition"]);
    set(Reader::Chat(asking.id()), ChatAccessMode::None, Vec::new()).await;
    assert!(f.tools(&asking, true).await.is_empty());

    let stranger = actor();
    let foreign = f.search.access(&stranger, Reader::Project(agent)).await;
    assert!(matches!(foreign, Err(DomainError::EntityNotFound { .. })));
}

#[tokio::test]
async fn access_never_names_another_users_chat() {
    let f = fixture();
    let theirs = f.chat(&actor(), "Stranger", None, "Hi").await;
    let mine = f.chat(&f.user, "Mine", None, "Hi").await;
    let picked = ChatAccess {
        mode: ChatAccessMode::Selected,
        chats: vec![theirs.id()],
    };
    let refused = f
        .search
        .set_access(&f.user, Reader::Chat(mine.id()), Some(picked))
        .await;
    assert!(matches!(refused, Err(DomainError::EntityNotFound { .. })));
    assert!(
        f.search
            .access(&f.user, Reader::Chat(theirs.id()))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn messages_are_found_by_time() {
    let f = fixture();
    f.chat(&f.user, "Yesterday", None, "Pasta").await;
    f.clock.advance(Duration::days(1));
    let today = f.clock.now().to_rfc3339();
    f.chat(&f.user, "Today", None, "Salad").await;
    let asking = f.chat(&f.user, "Asking", None, "What did I eat?").await;
    assert_eq!(f.found(&asking, json!({"after": today})).await, ["Today"]);
    assert_eq!(
        f.found(&asking, json!({"before": today})).await,
        ["Yesterday"]
    );
    let wrong = f
        .call(&asking, SEARCH_CHATS, json!({"after": "today"}))
        .await;
    assert!(wrong.is_err());
}

#[tokio::test]
async fn project_files_outside_the_prompt_are_searched() {
    let f = fixture();
    let project = f.project().await;
    let chat = f.chat(&f.user, "Manual", Some(project), "Hi").await;
    let files = FileService::new(
        f.store.clone(),
        f.store.clone(),
        f.store.clone(),
        f.store.clone(),
        f.clock.clone(),
        FileLimits::default(),
    );
    let text = format!(
        "{}The valve closes at 80 degrees.",
        "Filler line.\n".repeat(400)
    );
    let owner = FileOwner::Project(project);
    let file = files
        .upload(&f.user, owner, "manual.txt", Bytes::from(text))
        .await
        .unwrap();
    assert_eq!(
        f.tools(&chat, true).await,
        [SEARCH_CHATS],
        "an included file is in the prompt already"
    );

    let out = FileUpdate {
        included: Some(false),
        ..FileUpdate::default()
    };
    files.update(&f.user, file.id(), out).await.unwrap();
    assert_eq!(f.tools(&chat, true).await, [SEARCH_FILES, SEARCH_CHATS]);
    assert!(f.tools(&chat, false).await.is_empty(), "off by default");

    let query = json!({"query": "valve"});
    let found = f.call(&chat, SEARCH_FILES, query.clone()).await.unwrap();
    let passage = &found["passages"][0];
    assert_eq!(passage["file"], "manual.txt");
    assert!(passage["text"].as_str().unwrap().contains("80 degrees"));

    files.delete(&f.user, file.id()).await.unwrap();
    let found = f.call(&chat, SEARCH_FILES, query).await.unwrap();
    assert_eq!(found["passages"], json!([]), "a deleted file is not found");
}

#[cfg(feature = "rag")]
#[tokio::test]
async fn documents_are_searched_by_page_while_the_user_has_them_read() {
    use crate::domains::document::{Document, DocumentRepository};

    let f = fixture();
    let chat = f.chat(&f.user, "Manual", None, "Hi").await;
    let files = FileService::new(
        f.store.clone(),
        f.store.clone(),
        f.store.clone(),
        f.store.clone(),
        f.clock.clone(),
        FileLimits::default(),
    );
    let owner = FileOwner::Chat(chat.id());
    let mut uploaded = Vec::new();
    let files = files.with_documents(true);
    for name in [
        "manual.pdf",
        "waiting.pdf",
        "locked.pdf",
        "scan.pdf",
        "guide.docx",
    ] {
        let magic = if name.ends_with("docx") {
            "PK\u{3}\u{4}[Content_Types].xml word/"
        } else {
            "%PDF-1.7"
        };
        let bytes = Bytes::from(format!("{magic} {name}"));
        uploaded.push(files.upload(&f.user, owner, name, bytes).await.unwrap());
    }
    let mut pages = vec!["Filler".to_owned(); 40];
    pages[39] = "The valve closes at 80 degrees.".to_owned();
    let store = &*f.store;
    store
        .finish(&uploaded[0], &Ok(Document::new(MediaType::Pdf, &pages)))
        .await
        .unwrap();
    store
        .finish(&uploaded[2], &Err(ReadFailure::Encrypted))
        .await
        .unwrap();
    let scan = Document::new(MediaType::Pdf, &[String::new()]);
    store.finish(&uploaded[3], &Ok(scan)).await.unwrap();
    let guide = Document::new(MediaType::Docx, &["# Care\nOil the hinge.".to_owned()]);
    store.finish(&uploaded[4], &Ok(guide)).await.unwrap();

    assert_eq!(
        f.tools(&chat, true).await,
        [SEARCH_CHATS],
        "documents are off"
    );
    let on = Switches {
        search: true,
        documents: true,
        ..Switches::default()
    };
    let settings = f.settings(true).with_switches(on, f.clock.now());
    let offer = f.search.offer(&f.turn(&chat, &settings)).await.unwrap();
    assert!(offer.tools[0].description.contains("documents"));

    let query = json!({"query": "valve"});
    let found = f
        .call_with(&chat, &settings, SEARCH_FILES, query)
        .await
        .unwrap();
    assert_eq!(found["passages"].as_array().unwrap().len(), 1);
    assert_eq!(found["passages"][0]["file"], "manual.pdf");
    assert_eq!(found["passages"][0]["page"], 40);
    let query = json!({"query": "hinge"});
    let guide = f
        .call_with(&chat, &settings, SEARCH_FILES, query)
        .await
        .unwrap();
    assert_eq!(guide["passages"][0]["heading"], "Care");
    assert!(guide["passages"][0].get("page").is_none());
    let missing: Vec<&str> = found["not_searched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["file"].as_str().unwrap())
        .collect();
    assert_eq!(missing, ["waiting.pdf", "locked.pdf", "scan.pdf"]);
}
