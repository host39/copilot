use bytes::Bytes;
use chrono::Duration;
use serde_json::{Value, json};

use super::*;
use crate::domains::chat::{Message, MessageRepository, Part, RunMode};
use crate::domains::conversation::{Extension, ExtensionTurn};
use crate::domains::file::{FileLimits, FileService, FileUpdate};
use crate::domains::note::Note;
use crate::domains::project::{NewProject, ProjectService};
use crate::domains::retrieval::{SEARCH_CHATS, SEARCH_FILES};
use crate::domains::settings::{Switches, UserSettings};
use crate::shared::constants::SEARCH_QUERY_CHARS;
use crate::shared::ids::{NoteId, ProjectId};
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

    for tool in [SEARCH_FILES, SEARCH_CHATS] {
        let query = |length| json!({"query": "v".repeat(length)});
        assert!(f.call(&chat, tool, query(SEARCH_QUERY_CHARS)).await.is_ok());
        let refused = f.call(&chat, tool, query(SEARCH_QUERY_CHARS + 1)).await;
        assert!(matches!(refused, Err(DomainError::Validation { .. })));
    }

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

#[cfg(feature = "rag")]
#[tokio::test]
async fn an_answer_names_only_passages_the_chat_was_given() {
    use crate::domains::chat::{
        Approval, MessageStatus, ResultContent, Role, ToolCallPart, ToolResultPart, ToolStatus,
    };
    use crate::domains::document::{Document, DocumentRepository};
    use crate::domains::retrieval::{CITE_NOTE, READ_PAGES};
    use crate::domains::tool::ToolAlias;
    use crate::shared::ids::CallId;

    let f = fixture();
    let chat = f.chat(&f.user, "Manual", None, "Hi").await;
    let store = f.store.clone();
    let limits = FileLimits::default();
    let files = FileService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
        f.clock.clone(),
        limits,
    );
    let pdf = Bytes::from_static(b"%PDF-1.7 manual");
    let owner = FileOwner::Chat(chat.id());
    let file = files.upload(&f.user, owner, "a.pdf", pdf).await.unwrap();
    let pages: Vec<String> = (1..=20).map(|page| format!("Step {page}")).collect();
    let document = Document::new(MediaType::Pdf, &pages);
    store.finish(&file, &Ok(document)).await.unwrap();
    let on = Switches {
        search: true,
        documents: true,
        ..Switches::default()
    };
    let settings = f.settings(true).with_switches(on, f.clock.now());
    let turn = f.turn(&chat, &settings);
    let offer = f.search.offer(&turn).await.unwrap();
    assert!(offer.notes.contains(&CITE_NOTE.to_owned()));

    let query = json!({"query": "20"});
    let found = f
        .call_with(&chat, &settings, SEARCH_FILES, query)
        .await
        .unwrap();
    let reference = found["passages"][0]["ref"].as_str().unwrap().to_owned();
    assert!(reference.ends_with(":20"));
    let tag = reference.strip_suffix(":20").unwrap();
    let read = json!({"ref": format!("[[{reference}]]"), "page": 3});
    let read = f
        .call_with(&chat, &settings, READ_PAGES, read)
        .await
        .unwrap();
    let passages = read["passages"].as_array().unwrap();
    assert_eq!(passages.len(), FILE_PASSAGES as usize);
    assert_eq!(
        (&passages[0]["page"], &read["more"]),
        (&json!(3), &json!(true))
    );
    for wrong in [
        json!({"ref": "00000000:1"}),
        json!({"ref": "x"}),
        json!({}),
        json!({"ref": reference, "page": 99}),
        json!({"ref": reference, "page": "two"}),
    ] {
        let refused = f.call_with(&chat, &settings, READ_PAGES, wrong).await;
        assert!(refused.is_err());
    }

    let call = |tool: &'static str, server_id, answer: &Value| {
        let id = CallId::generate();
        let asked = Message::restore(crate::domains::chat::MessageParts {
            role: Role::Assistant,
            status: MessageStatus::Complete,
            parts: vec![Part::ToolCall(ToolCallPart {
                id,
                provider_call_id: None,
                server_id,
                tool_name: tool.to_owned(),
                alias: ToolAlias::builtin(tool),
                arguments_raw: String::new(),
                arguments: None,
                complete: true,
                approval: Approval::Auto,
                deny_reason: None,
            })],
            ..Message::user(f.user.user_id, chat.id(), Vec::new(), f.clock.now()).to_parts()
        });
        let result = ToolResultPart {
            call_id: id,
            status: ToolStatus::Ok,
            is_error: false,
            content: vec![ResultContent::Text(answer.to_string())],
            truncated: false,
        };
        let told = Message::tool(f.user.user_id, chat.id(), vec![result], f.clock.now());
        [asked, told]
    };
    // A tool server cannot pass its own text off as a passage of a file.
    let forged =
        json!({"passages": [{"ref": format!("{tag}:1"), "file_id": file.id().to_string()}]});
    let server = Some(crate::shared::ids::ToolServerId::generate());
    let history: Vec<Message> = [
        call(SEARCH_FILES, None, &found),
        call(READ_PAGES, None, &read),
        call(SEARCH_FILES, server, &forged),
    ]
    .concat();
    let text =
        format!("A [[{reference}]], b [[{tag}:3, {tag}:1]], c [[00000000:1]] [[{reference}]]");
    let sources = f.search.sources(&turn, &history, &text).await.unwrap();
    let named: Vec<(u32, Option<u32>)> = sources
        .iter()
        .map(|source| (source.part, source.page))
        .collect();
    assert_eq!(named, [(20, Some(20)), (3, Some(3))]);
    assert_eq!(sources[0].file_id, file.id());

    let passage = f.search.passage(&f.user, file.id(), 20).await.unwrap();
    assert_eq!(passage.text, "Step 20");
    for (user, part) in [(actor(), 20), (f.user, 21), (f.user, 0)] {
        let refused = f.search.passage(&user, file.id(), part).await;
        assert!(refused.is_err(), "{part}");
    }

    let off = f.settings(true);
    let turn = f.turn(&chat, &off);
    let sources = f.search.sources(&turn, &history, &text).await.unwrap();
    assert!(sources.is_empty(), "documents are off");
}

#[cfg(feature = "rag")]
struct Meanings(DomainResult<Vec<u32>>);

#[cfg(feature = "rag")]
#[async_trait::async_trait]
impl MeaningSearch for Meanings {
    async fn nearest(
        &self,
        _user: crate::shared::ids::UserId,
        files: &[FileId],
        _query: &str,
        _limit: u32,
    ) -> DomainResult<Vec<Hit>> {
        let parts = match &self.0 {
            Ok(parts) => parts,
            Err(error) => return Err(DomainError::validation(error.to_string())),
        };
        let hits = parts.iter().enumerate();
        Ok(hits
            .map(|(place, part)| hit(files[0], *part, 0.9 - place as f32 / 100.0))
            .collect())
    }

    async fn nearest_notes(
        &self,
        user: crate::shared::ids::UserId,
        _search: &NoteSearch<'_>,
        _query: &str,
        _limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        match &self.0 {
            Ok(parts) => Ok(parts.iter().map(|part| entry(user, *part)).collect()),
            Err(error) => Err(DomainError::validation(error.to_string())),
        }
    }
}

#[cfg(feature = "rag")]
fn hit(file: FileId, part: u32, score: f32) -> Hit {
    let passage = FilePassage {
        file_id: file,
        name: "a.txt".to_owned(),
        part,
        page: None,
        heading: None,
        text: format!("Text {part}"),
        scanned: false,
    };
    Hit { passage, score }
}

#[cfg(feature = "rag")]
#[test]
fn words_and_meaning_add_up() {
    let file = FileId::generate();
    let list = |hits: &[(u32, f32)]| {
        let hits = hits.iter().map(|(part, score)| hit(file, *part, *score));
        hits.collect::<Vec<_>>()
    };
    let order = |words: &[(u32, f32)], nearest: &[(u32, f32)]| {
        let merged = merged(list(words), list(nearest));
        merged
            .iter()
            .map(|hit| hit.passage.part)
            .collect::<Vec<_>>()
    };
    let nearest = [(1, 0.6), (2, 0.5), (3, 0.3), (4, 0.2)];
    assert_eq!(order(&[(9, 0.1), (4, 0.1)], &nearest), [1, 2, 3, 9, 4]);
    assert_eq!(order(&[(9, 0.9), (2, 0.5)], &nearest)[..2], [2, 1]);
    assert_eq!(order(&[(9, 0.4)], &[]), [9]);
    assert_eq!(order(&[], &[(7, 0.4)]), [7]);
}

#[cfg(feature = "rag")]
#[tokio::test]
async fn a_search_by_meaning_joins_the_words_only_with_documents_on() {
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
    let text = Bytes::from_static(b"The valve");
    files.upload(&f.user, owner, "a.txt", text).await.unwrap();
    let parts = async |meanings, documents| {
        let search = f.search.clone();
        let search = search.with_meanings(Some(Arc::new(Meanings(meanings))));
        let found = search
            .search_files(&f.user, &chat, "valve", documents)
            .await;
        let found = found.unwrap().passages;
        found
            .iter()
            .map(|(_, passage)| passage.part)
            .collect::<Vec<_>>()
    };
    assert_eq!(parts(Ok(vec![7, 1]), true).await, [1, 7]);
    assert_eq!(parts(Ok(vec![7, 1]), false).await, [1]);
    let many = parts(Ok((2..40).collect()), true).await;
    assert_eq!(many.len(), FILE_PASSAGES as usize);
    let down = Err(DomainError::validation("down"));
    assert_eq!(parts(down, true).await, [1], "the words still answer");
}

#[tokio::test]
async fn notes_are_found_in_the_own_chat_and_in_those_it_may_read() {
    let f = fixture();
    let trip = f.chat(&f.user, "Trip", None, "Hi").await;
    let asking = f.chat(&f.user, "Asking", None, "Hi").await;
    for (chat, content) in [
        (&trip, "The hotel is Lisboa."),
        (&asking, "The hotel has a pool."),
    ] {
        let now = f.clock.now();
        let note = Note {
            id: NoteId::generate(),
            user_id: f.user.user_id,
            chat_id: chat.id(),
            starts_at: now - Duration::days(9),
            ends_at: now - Duration::days(8),
            content: content.to_owned(),
            created_at: now,
            corrected_at: None,
        };
        f.store.add_note(note);
    }
    let found = async |arguments: Value| {
        let found = f.call(&asking, SEARCH_CHATS, arguments).await.unwrap();
        let notes = found["notes"].as_array().unwrap().iter();
        let mut texts: Vec<String> = notes
            .map(|note| note["text"].as_str().unwrap().to_owned())
            .collect();
        texts.sort();
        texts
    };
    let both = ["The hotel has a pool.", "The hotel is Lisboa."];
    assert_eq!(found(json!({"query": "hotel"})).await, both);
    assert_eq!(found(json!({"query": "pool"})).await, both[..1]);
    let since = |days| (f.clock.now() - Duration::days(days)).to_rfc3339();
    assert_eq!(found(json!({"after": since(8)})).await, both);
    assert!(found(json!({"after": since(7)})).await.is_empty());

    f.access(&asking, ChatAccessMode::None, Vec::new()).await;
    assert_eq!(f.tools(&asking, true).await, [SEARCH_CHATS]);
    assert_eq!(found(json!({"query": "hotel"})).await, both[..1], "its own");
}

#[cfg(feature = "rag")]
fn entry(user: crate::shared::ids::UserId, number: u32) -> NoteEntry {
    let at = chrono::DateTime::UNIX_EPOCH;
    NoteEntry {
        note: Note {
            id: NoteId::new(uuid::Uuid::from_u128(number.into())),
            user_id: user,
            chat_id: ChatId::generate(),
            starts_at: at,
            ends_at: at,
            content: number.to_string(),
            created_at: at,
            corrected_at: None,
        },
        chat_title: String::new(),
        project_id: None,
    }
}

#[cfg(feature = "rag")]
#[tokio::test]
async fn notes_found_by_meaning_and_by_word_take_turns() {
    let f = fixture();
    let numbers = |entries: Vec<NoteEntry>| {
        let entries = entries.into_iter();
        entries.map(|entry| entry.note.content).collect::<Vec<_>>()
    };
    let list = |of: &[u32]| of.iter().map(|part| entry(f.user.user_id, *part)).collect();
    let turns = |words, nearest| numbers(taking_turns(list(words), list(nearest)));
    assert_eq!(turns(&[1, 2, 3], &[4, 1]), ["4", "1", "2", "3"]);
    let many: Vec<u32> = (1..40).collect();
    assert_eq!(turns(&many, &[]).len(), NOTE_PASSAGES as usize);

    let chat = f.chat(&f.user, "Trip", None, "Hi").await;
    let found = async |meanings, query: Option<&str>, documents| {
        let search = f.search.clone();
        let search = search.with_meanings(Some(Arc::new(Meanings(meanings))));
        let filter = ChatFilter {
            query: query.map(str::to_owned),
            ..ChatFilter::default()
        };
        let found = search.search_chats(&f.user, &chat, &filter, documents);
        numbers(found.await.unwrap().1)
    };
    assert_eq!(found(Ok(vec![7]), Some("hot"), true).await, ["7"]);
    assert!(found(Ok(vec![7]), Some("hot"), false).await.is_empty());
    assert!(
        found(Ok(vec![7]), None, true).await.is_empty(),
        "the latest"
    );
    let down = Err(DomainError::validation("down"));
    assert!(found(down, Some("hot"), true).await.is_empty());
}
