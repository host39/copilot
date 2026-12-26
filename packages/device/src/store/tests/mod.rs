mod documents;
mod notes;
mod retention;
mod statistics;
mod sync;
mod threads;

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use copilot_core::testing::FixedClock;
use copilot_core::{
    Approval, ApprovedTool, AuthMode, BaseUrl, CallDecision, CallId, Capabilities, Chat,
    ChatAccess, ChatAccessMode, ChatCursor, ChatFilter, ChatFork, ChatId, ChatParts, ChatQuery,
    ChatRepository, ChatScope, ContextHash, CreatedBy, CronRule, Decision, DecisionScope, FileCopy,
    FileId, FileOwner, FileRepository, INTERRUPTED, Listed, Location, Measured, MediaType, Memory,
    MemoryId, MemoryQuery, MemoryRepository, Message, MessageId, MessageParts, MessageRepository,
    MessageStatus, ModelId, ModelRepository, NetworkScope, NewProvider, OfferedModel, Part,
    Persona, PersonaId, PersonaKind, PersonaRepository, PersonaRole, Piece, Plugin, PluginId,
    PluginKind, PluginRepository, Preset, Provider, ProviderId, ProviderRepository, ReadFrom,
    Reader, RecordKind, Repository, RetrievalRepository, RunStatus, Schedule, ScheduleRepository,
    ServerOverride, SettingsRepository, SignIn, SignInFlow, SignInRepository, Slug, StoredFile,
    ToolAlias, ToolCallPart, ToolListing, ToolServer, ToolServerRepository, TurnContext,
    TurnContextRepository, UserSettings,
};
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

use super::*;

const KEY: StoreKey = [7; 32];

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000 + seconds, 123_456_000).expect("a valid instant")
}

fn open(folder: &TempDir, user: UserId) -> StoreResult<Store> {
    let clock = Arc::new(FixedClock::new(at(900)));
    Store::new(&folder.path().join("copilot.db"), &KEY, user, clock)
}

fn store() -> (TempDir, Store, UserId) {
    let folder = tempfile::tempdir().expect("a folder");
    let user = UserId::new(Uuid::now_v7());
    let store = open(&folder, user).expect("opens");
    (folder, store, user)
}

/// The records that the server does not have yet, all marked as sent afterwards.
async fn dirty(store: &Store) -> HashSet<(RecordKind, Uuid)> {
    let rows: Vec<(i16, String)> = store
        .write_quietly("test", |db| {
            let kinds = db.values("SELECT kind FROM records WHERE dirty ORDER BY kind, id", [])?;
            let ids = db.values("SELECT id FROM records WHERE dirty ORDER BY kind, id", [])?;
            db.execute("UPDATE records SET dirty = 0", [])?;
            Ok(kinds.into_iter().zip(ids).collect())
        })
        .await
        .unwrap();
    rows.into_iter()
        .map(|(kind, id)| {
            let kind = records::ALL.into_iter().find(|one| one.number() == kind);
            (kind.expect("a kind"), id.parse().expect("an id"))
        })
        .collect()
}

/// The user's first assistant.
async fn home(store: &Store, user: UserId) -> PersonaId {
    let first = Persona::first(user, at(0));
    PersonaRepository::insert_first(store, &first)
        .await
        .unwrap();
    first.id()
}

async fn chat(store: &Store, user: UserId) -> Chat {
    let chat = Chat::create(user, home(store, user).await, at(0));
    ChatRepository::insert(store, &chat).await.unwrap();
    chat
}

async fn server(store: &Store, user: UserId, slug: &str) -> ToolServer {
    let url = BaseUrl::parse("https://mcp.example.com", NetworkScope::Public).unwrap();
    let server = ToolServer::create(user, "Docs", Slug::parse(slug).unwrap(), url, at(0)).unwrap();
    ToolServerRepository::insert(store, &server).await.unwrap();
    server
}

async fn file(store: &Store, user: UserId, owner: FileOwner, bytes: &'static [u8]) -> StoredFile {
    let measured = Measured {
        media_type: MediaType::Png,
        size_bytes: bytes.len() as u64,
        sha256: [1; 32],
        token_estimate: 1,
        page_count: None,
    };
    let file = StoredFile::create(user, owner, "shot.png", measured, at(0)).unwrap();
    let bytes = Bytes::from_static(bytes);
    assert!(store.create(&file, bytes, 1_000).await.unwrap());
    file
}

fn plugin(user: UserId) -> Plugin {
    Plugin {
        id: PluginId::generate(),
        user_id: user,
        repository: Repository {
            url: "https://github.com/acme/tools".to_owned(),
            revision: None,
        },
        listed: Listed {
            key: "notes".to_owned(),
            kind: PluginKind::Skill,
            name: "Notes".to_owned(),
            description: "Takes notes".to_owned(),
            version: None,
            location: "notes.md".to_owned(),
            module: None,
        },
        content: "Take notes.".to_owned(),
        tool_server_id: None,
        enabled: true,
        created_at: at(1),
        updated_at: at(1),
    }
}

#[tokio::test]
async fn plugin_updates_are_atomic() {
    let (_folder, store, user) = store();
    let original = server(&store, user, "docs").await;
    let mut installed = plugin(user);
    installed.listed.kind = PluginKind::Mcp;
    installed.tool_server_id = Some(original.id());
    installed.content = original.url().unwrap().as_str().to_owned();
    store.save_plugin(&installed).await.unwrap();
    let mut next = installed.clone();
    next.updated_at = at(2);
    next.content = "https://new.example.com/".into();
    let url = BaseUrl::parse(&next.content, NetworkScope::Public).unwrap();
    let moved = original.clone().with_url(url).touched(at(2));
    let update = async || {
        store
            .update_plugin(&next, installed.updated_at, Some(&moved), None)
            .await
    };
    let read = async || {
        ToolServerRepository::get(&store, user, original.id())
            .await
            .unwrap()
            .unwrap()
    };
    store.write_quietly("test", |db| {
        db.execute("CREATE TRIGGER refuse_update BEFORE UPDATE ON plugins BEGIN SELECT RAISE(ABORT, 'failed'); END", [])?;
        Ok(())
    }).await.unwrap();
    assert!(update().await.is_err());
    assert_eq!(read().await.url(), original.url());
    assert_eq!(
        store.plugins(user, None).await.unwrap()[0].plugin,
        installed
    );
    store
        .write_quietly("test", |db| {
            db.execute("DROP TRIGGER refuse_update", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(update().await.unwrap());
    let saved = read().await;
    assert_eq!(saved.url(), moved.url());
    assert!(saved.review_required());
    assert_eq!(store.plugins(user, None).await.unwrap()[0].plugin, next);
}

fn text(value: &str) -> Vec<Part> {
    vec![Part::Text {
        text: value.to_owned(),
    }]
}

fn call(name: &str, approval: Approval) -> ToolCallPart {
    ToolCallPart {
        id: CallId::generate(),
        provider_call_id: Some(format!("call_{name}")),
        server_id: None,
        tool_name: name.to_owned(),
        alias: ToolAlias::restore(name.to_owned()),
        arguments_raw: "{}".to_owned(),
        arguments: Some(json!({})),
        complete: true,
        approval,
        deny_reason: None,
    }
}

fn answer(chat: &Chat, status: MessageStatus, parts: Vec<Part>, seconds: i64) -> Message {
    let model = ModelId::new(Uuid::now_v7());
    let provider = ProviderId::of_key("openai");
    let message = Message::assistant(chat.user_id(), chat.id(), model, provider, at(seconds));
    Message::restore(MessageParts {
        status,
        parts,
        ..message.to_parts()
    })
}

#[tokio::test]
async fn the_file_is_encrypted_and_another_key_does_not_open_it() {
    let (folder, store, user) = store();
    let secret = "a secret instruction";
    let settings = UserSettings::empty(user, at(0)).with_instructions(secret, at(1));
    SettingsRepository::save(&store, &settings).await.unwrap();
    assert_eq!(
        SettingsRepository::get(&store, user).await.unwrap(),
        Some(settings.clone())
    );
    let path = folder.path().join("copilot.db");
    for file in Store::files(&path) {
        let bytes = std::fs::read(&file).unwrap_or_default();
        let is_plain = |text: &str| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        };
        assert!(!is_plain(secret) && !is_plain("SQLite format"), "{file:?}");
    }
    drop(store);
    let clock = Arc::new(FixedClock::new(at(0)));
    assert!(Store::open(&path, &[8; 32], user, clock).is_err());
    let clock = Arc::new(FixedClock::new(at(900)));
    let again = Store::open(&path, &KEY, user, clock).expect("opens again");
    assert_eq!(
        SettingsRepository::get(&again, user).await.unwrap(),
        Some(settings)
    );
}

#[tokio::test]
async fn every_column_of_a_record_has_a_place() {
    let (_folder, store, _) = store();
    store
        .read("test", |db| {
            for part in records::ALL.iter().flat_map(|kind| records::parts(*kind)) {
                let columns = part.columns.join(", ");
                let sql = format!("SELECT {}, {columns} FROM {}", part.id, part.table);
                db.values::<String>(&sql, [])?;
            }
            Ok(())
        })
        .await
        .expect("the layout and the schema agree");
}

#[tokio::test]
async fn a_chat_keeps_its_choices_and_only_grows_approvals() {
    let (_folder, store, user) = store();
    let (docs, web) = (
        server(&store, user, "docs").await,
        server(&store, user, "web").await,
    );
    let choice = |server: &ToolServer, enabled| ServerOverride {
        server_id: server.id(),
        enabled,
    };
    let approved = |server: &ToolServer| ApprovedTool {
        server_id: server.id(),
        name: "search".to_owned(),
    };
    let created = Chat::create(user, home(&store, user).await, at(0))
        .with_instructions("Be brief.")
        .with_tool_overrides(vec![choice(&docs, true), choice(&web, false)])
        .approving(approved(&docs));
    ChatRepository::insert(&store, &created).await.unwrap();
    let stored = ChatRepository::get(&store, user, created.id()).await;
    assert_eq!(stored.unwrap(), Some(created.clone()));

    let changed = Chat::restore(ChatParts {
        approved_tools: Vec::new(),
        updated_at: at(50),
        ..created
            .clone()
            .titled_by("What is Rust?")
            .with_tool_overrides(vec![choice(&web, true)])
            .to_parts()
    });
    ChatRepository::update(&store, &changed).await.unwrap();
    store
        .approve(user, created.id(), &[approved(&web), approved(&web)])
        .await
        .unwrap();
    ToolServerRepository::delete(&store, user, docs.id())
        .await
        .unwrap();
    // It was read before the server was deleted.
    ChatRepository::update(&store, &created).await.unwrap();
    let stored = ChatRepository::get(&store, user, created.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.approved_tools(), [approved(&web)]);
    assert_eq!(stored.tool_overrides(), [choice(&web, false)]);
    assert_eq!(stored.updated_at(), at(0));
}

#[tokio::test]
async fn chats_are_listed_by_page_with_what_waits() {
    let (_folder, store, user) = store();
    let mut chats = Vec::new();
    for seconds in 0..5 {
        let chat = chat(&store, user).await;
        let question = Message::user(user, chat.id(), text("Hi"), at(seconds));
        store.append(user, &question).await.unwrap();
        chats.push(chat.id());
    }
    chats.reverse();
    let newest = ChatRepository::get(&store, user, chats[0]).await.unwrap();
    let waiting = answer(
        &newest.unwrap(),
        MessageStatus::AwaitingApproval,
        Vec::new(),
        9,
    );
    store.append(user, &waiting).await.unwrap();
    store.mark_read(user, chats[1], at(100)).await.unwrap();
    let page = |cursor: Option<ChatCursor>| ChatQuery {
        limit: 2,
        cursor,
        scheduled: Some(false),
        ..ChatQuery::default()
    };
    let first = ChatRepository::list(&store, user, page(None))
        .await
        .unwrap();
    let flags: Vec<_> = first
        .items
        .iter()
        .map(|item| (item.chat.id(), item.unread, item.awaiting_approval))
        .collect();
    assert_eq!(flags, [(chats[0], true, true), (chats[1], false, false)]);
    let second = ChatRepository::list(&store, user, page(first.next)).await;
    let ids: Vec<ChatId> = second
        .unwrap()
        .items
        .iter()
        .map(|item| item.chat.id())
        .collect();
    assert_eq!(ids, chats[2..4]);
    let pinned = ChatQuery {
        pinned: Some(true),
        ..ChatQuery::default()
    };
    let none = ChatRepository::list(&store, user, pinned).await.unwrap();
    assert!(none.items.is_empty() && none.next.is_none());
}

#[tokio::test]
async fn messages_keep_their_order_and_their_tail_can_go() {
    let (_folder, store, user) = store();
    let chat = chat(&store, user).await;
    let owner = FileOwner::Chat(chat.id());
    let picture = file(&store, user, owner, b"data").await;
    let mut messages = Vec::new();
    for number in 0..4 {
        // All at the same time, so only their order of arrival tells them apart.
        let message = Message::user(user, chat.id(), text(&format!("Number {number}")), at(1));
        store.append(user, &message).await.unwrap();
        messages.push(message);
    }
    assert_eq!(store.history(user, chat.id()).await.unwrap(), messages);
    let deleted = store.delete_after(user, chat.id(), messages[2].id(), &[]);
    assert_eq!(deleted.await.unwrap(), 1);
    let edited = Message::user(user, chat.id(), text("Edited"), at(7));
    store
        .replace_tail(user, chat.id(), messages[1].id(), &edited, &[picture.id()])
        .await
        .unwrap();
    let history = store.history(user, chat.id()).await.unwrap();
    assert_eq!(history, [messages[0].clone(), edited.clone()]);
    assert_eq!(store.usage(user).await.unwrap(), 0, "the picture went too");
    let stored = ChatRepository::get(&store, user, chat.id()).await.unwrap();
    assert_eq!(stored.unwrap().updated_at(), at(7));
}

#[tokio::test]
async fn a_decision_counts_once_and_what_stopped_midway_is_an_error() {
    let (_folder, store, user) = store();
    let first = chat(&store, user).await;
    let (allowed, denied) = (
        call("search", Approval::Pending),
        call("delete", Approval::Pending),
    );
    let decision = |id, decision| CallDecision {
        call_id: id,
        decision,
        scope: DecisionScope::Once,
        reason: None,
    };
    let decisions = [
        decision(allowed.id, Decision::Approve),
        decision(denied.id, Decision::Deny),
    ];
    let parts = vec![Part::ToolCall(allowed), Part::ToolCall(denied)];
    let paused = answer(&first, MessageStatus::AwaitingApproval, parts, 1);
    store.append(user, &paused).await.unwrap();
    let (one, two) = tokio::join!(
        store.decide(user, paused.id(), &decisions),
        store.decide(user, paused.id(), &decisions),
    );
    assert_ne!(one.unwrap(), two.unwrap());
    let decided = store.history(user, first.id()).await.unwrap();
    assert_eq!(decided[0], paused.decided(&decisions, at(900)));

    let second = chat(&store, user).await;
    let running = answer(&second, MessageStatus::Streaming, text("Half"), 2);
    store.append(user, &running).await.unwrap();
    let third = chat(&store, user).await;
    let parts = vec![Part::ToolCall(call("search", Approval::Auto))];
    let done = answer(&third, MessageStatus::Complete, parts, 3);
    store.append(user, &done).await.unwrap();
    let results = Message::tool(user, third.id(), Vec::new(), at(4));
    store.append(user, &results).await.unwrap();
    let recovered = store.recover(at(9)).await.unwrap();
    assert_eq!(recovered, 2, "the decided call never ran");
    let history = store.history(user, second.id()).await.unwrap();
    assert_eq!(history[0].error(), Some(INTERRUPTED));
    let history = store.history(user, third.id()).await.unwrap();
    assert_eq!(history[0], done);
}

#[tokio::test]
async fn search_finds_words_by_their_beginning() {
    let (_folder, store, user) = store();
    let titled =
        Chat::create(user, home(&store, user).await, at(0)).titled_by("Größenwahn im Garten");
    ChatRepository::insert(&store, &titled).await.unwrap();
    let other = chat(&store, user).await;
    let long = format!("{} the rust-lang  book\nis good", "word ".repeat(200));
    let message = Message::user(user, other.id(), text(&long), at(1));
    store.append(user, &message).await.unwrap();
    let hindi = Message::user(user, other.id(), text("मेरा हिन्दी पाठ"), at(2));
    store.append(user, &hindi).await.unwrap();
    let found = async |query: &str| -> Vec<(ChatId, Option<MessageId>)> {
        let hits = store.search(user, query, 10).await.unwrap();
        hits.iter()
            .map(|hit| (hit.chat_id, hit.message_id))
            .collect()
    };
    assert_eq!(found("grö gart").await, [(titled.id(), None)]);
    let expected = [(other.id(), Some(message.id()))];
    assert_eq!(found("rust-la boo").await, expected);
    assert_eq!(found("हिन्दी").await, [(other.id(), Some(hindi.id()))]);
    for nothing in ["", "\" OR *", "lang-rust", "grö book"] {
        assert_eq!(found(nothing).await, [], "{nothing}");
    }
    let hits = store.search(user, "book", 10).await.unwrap();
    assert!(hits[0].snippet.contains("the rust-lang book is good"));
    assert!(hits[0].snippet.len() < 200);
    ChatRepository::delete(&store, user, other.id())
        .await
        .unwrap();
    assert_eq!(found("book").await, []);
}

#[tokio::test]
async fn a_fork_copies_what_the_chat_has_within_the_quota() {
    let (_folder, store, user) = store();
    let source = chat(&store, user).await;
    let picture = file(&store, user, FileOwner::Chat(source.id()), b"data").await;
    let forked = source.forked(at(1));
    let copy = FileId::generate();
    let hash = ContextHash::new([3; 32]);
    let fork = ChatFork {
        messages: vec![
            Message::user(user, forked.id(), text("One"), at(0)),
            Message::user(user, forked.id(), text("Two"), at(0)),
        ],
        context: Some(TurnContext {
            hash,
            system: "Be brief.".to_owned(),
            memories: vec![MemoryId::generate()],
            tools: Vec::new(),
            files: Vec::new(),
            summary: None,
            window_start_id: None,
            reasoning: None,
        }),
        files: vec![FileCopy {
            from: picture.id(),
            to: copy,
        }],
        chat: forked.clone(),
    };
    assert!(!store.insert_fork(&fork, 7).await.unwrap());
    assert!(store.insert_fork(&fork, 8).await.unwrap());
    ChatRepository::delete(&store, user, source.id())
        .await
        .unwrap();
    let history = store.history(user, forked.id()).await.unwrap();
    assert_eq!(history, fork.messages);
    let context = TurnContextRepository::get(&store, user, forked.id(), &hash);
    assert_eq!(context.await.unwrap(), fork.context);
    let piece = store.piece(user, copy, 1, 2).await.unwrap();
    assert_eq!(piece, Some(Bytes::from_static(b"at")));
    let stored = ChatRepository::get(&store, user, forked.id()).await;
    assert_eq!(stored.unwrap().unwrap().forked_from_id(), None);
}

/// A server that has every file and agrees to everything.
#[derive(Default)]
struct Upstream(AtomicUsize);

#[async_trait::async_trait]
impl Server for Upstream {
    async fn content(&self, _id: FileId) -> DomainResult<Option<Bytes>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Some(Bytes::from_static(b"remote")))
    }

    async fn claim(&self, record: Outgoing) -> DomainResult<Option<(String, i64)>> {
        Ok(Some(("key".to_owned(), record.base + 1)))
    }
}

#[tokio::test]
async fn content_is_fetched_once_when_it_is_not_here() {
    let (_folder, store, user) = store();
    let source = Arc::new(Upstream::default());
    store.set_server(source.clone());
    let chat = chat(&store, user).await;
    let picture = file(&store, user, FileOwner::Chat(chat.id()), b"local").await;
    let content = async || store.content(user, picture.id()).await.unwrap();
    assert_eq!(content().await, Some(Bytes::from_static(b"local")));
    let forget = |db: &Db<'_>| db.execute("DELETE FROM file_contents", []);
    store.write_quietly("test", forget).await.unwrap();
    for _ in 0..2 {
        assert_eq!(content().await, Some(Bytes::from_static(b"remote")));
    }
    assert_eq!(source.0.load(Ordering::Relaxed), 1);
    let unknown = store.content(user, FileId::generate()).await.unwrap();
    assert_eq!(unknown, None);
}

#[tokio::test]
async fn a_persona_goes_with_its_chats_files_and_agents() {
    let (_folder, store, user) = store();
    let first = home(&store, user).await;
    let persona = Persona::create(user, "Garden", at(3)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let chat = Chat::create(user, persona.id(), at(0));
    ChatRepository::insert(&store, &chat).await.unwrap();
    let picture = file(&store, user, FileOwner::Persona(persona.id()), b"data").await;
    let personas = PersonaRepository::list(&store, user).await.unwrap();
    let ids: Vec<_> = personas.iter().map(Persona::id).collect();
    assert_eq!(ids, [persona.id(), first]);
    let files = FileRepository::list(&store, user, FileOwner::Persona(persona.id()));
    assert_eq!(files.await.unwrap().len(), 1);

    let role = PersonaRole {
        kind: PersonaKind::Agent,
        parent_id: Some(persona.id()),
        purpose: "Knows roses".to_owned(),
        ..PersonaRole::default()
    };
    let roses = Persona::create(user, "Roses", at(3)).unwrap();
    PersonaRepository::insert(&store, &roses).await.unwrap();
    let docs = server(&store, user, "docs").await;
    let changed = roses
        .with_name("Rose garden")
        .unwrap()
        .with_role(role)
        .unwrap()
        .with_tool_servers(vec![docs.id()]);
    PersonaRepository::update(&store, &changed).await.unwrap();
    let stored = PersonaRepository::get(&store, user, changed.id()).await;
    assert_eq!(stored.unwrap(), Some(changed.clone()));
    dirty(&store).await;
    PersonaRepository::delete(&store, user, persona.id())
        .await
        .unwrap();
    let gone = [
        (RecordKind::Persona, persona.id().uuid()),
        (RecordKind::Persona, changed.id().uuid()),
        (RecordKind::Chat, chat.id().uuid()),
        (RecordKind::File, picture.id().uuid()),
    ];
    assert_eq!(dirty(&store).await, HashSet::from(gone));
}

/// Due at `at(10)`.
fn schedule(user: UserId) -> Schedule {
    let rule = CronRule::parse("0 9 * * *", "UTC", at(0)).unwrap();
    Schedule::restore(copilot_core::ScheduleParts {
        id: copilot_core::ScheduleId::generate(),
        user_id: user,
        persona_id: PersonaId::first(user),
        model_id: None,
        source_chat_id: None,
        name: "Daily".to_owned(),
        rule,
        prompt: "Summarize.".to_owned(),
        reasoning: None,
        on_ask: copilot_core::OnAsk::Deny,
        on_missed: copilot_core::OnMissed::Run,
        review: None,
        created_by: CreatedBy::User,
        enabled: true,
        next_run_at: Some(at(10)),
        last_run_at: None,
        last_status: None,
        last_error: None,
        consecutive_failures: 0,
        disabled_reason: None,
        created_at: at(0),
        updated_at: at(0),
    })
}

#[tokio::test]
async fn what_a_review_reads_is_stored() {
    let (_folder, store, user) = store();
    let review = |tokens| copilot_core::Review {
        personas: vec![PersonaId::generate()],
        chats: vec![ChatId::generate()],
        tokens,
    };
    home(&store, user).await;
    let created = schedule(user).reviewing(review(1_000));
    ScheduleRepository::insert(&store, &created).await.unwrap();
    let changed = created.reviewing(review(2_000));
    ScheduleRepository::update(&store, &changed).await.unwrap();
    let read = ScheduleRepository::get(&store, user, changed.id()).await;
    assert_eq!(read.unwrap(), Some(changed));
}

#[tokio::test]
async fn a_schedule_is_claimed_once_and_an_edit_does_not_undo_it() {
    let (_folder, store, user) = store();
    home(&store, user).await;
    let schedule = schedule(user);
    ScheduleRepository::insert(&store, &schedule).await.unwrap();
    let due = async |now| store.due(now, 5, &[], &[]).await.unwrap().len();
    assert_eq!(due(at(10)).await, 0, "not before the account is all here");
    store.receive(Vec::new(), Some(0)).await.unwrap();
    assert_eq!((due(at(9)).await, due(at(10)).await), (0, 1));
    assert!(store.due(at(10), 5, &[], &[user]).await.unwrap().is_empty());
    let running = RunStatus::Running;
    let claim = async || {
        store
            .advance(schedule.id(), at(10), at(99), at(11), running)
            .await
    };
    assert!(!claim().await.unwrap(), "nobody asked the server");
    store.set_server(Arc::new(Upstream::default()));
    assert!(claim().await.unwrap());
    assert!(!claim().await.unwrap());
    let edited = store.reschedule(&schedule, &schedule).await.unwrap();
    assert!(!edited, "it was read before the claim");
    let read = ScheduleRepository::get(&store, user, schedule.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (read.next_run_at(), read.last_run_at()),
        (Some(at(99)), Some(at(11)))
    );
    assert_eq!(read.last_status(), Some(running));
    let sent = store.pending("key").await.unwrap();
    let kinds: Vec<_> = sent.iter().map(|record| record.kind).collect();
    assert_eq!(
        kinds,
        [RecordKind::Persona],
        "the server has the schedule already"
    );
    assert!(store.reschedule(&schedule, &read).await.unwrap());
    assert_eq!(store.count_enabled(user).await.unwrap(), 1);
}

#[tokio::test]
async fn review_checks_stored_tools() {
    let (_folder, store, user) = store();
    let docs = server(&store, user, "docs").await;
    let mut listing = ToolListing {
        tools: vec![copilot_core::testing::remote_tool("search")],
        ttl: None,
        protocol_version: "2026-07-28".to_owned(),
    };
    let get = async || {
        ToolServerRepository::get(&store, user, docs.id())
            .await
            .unwrap()
            .unwrap()
    };
    let save = async |listing: &ToolListing| {
        assert!(
            store
                .save_listing(user, docs.id(), docs.location(), listing, true, at(1))
                .await
                .unwrap()
        );
    };
    save(&listing).await;
    let shown = get().await;
    // The fetch time is identical, but the schema changed.
    listing.tools[0].input_schema = serde_json::json!({"type": "object", "required": ["city"]});
    save(&listing).await;
    assert!(!store.accept_listing(&shown, at(2)).await.unwrap());
    let latest = get().await;
    assert!(latest.review_required());
    store.stale(user, docs.id()).await.unwrap();
    assert!(store.accept_listing(&latest, at(3)).await.unwrap());
    assert!(!get().await.review_required());
}

#[tokio::test]
async fn a_settings_write_keeps_the_sign_in_that_ran_meanwhile() {
    let (_folder, store, user) = store();
    let url = BaseUrl::parse("https://mcp.example.com", NetworkScope::Public).unwrap();
    let created = server(&store, user, "docs").await;
    let oauth = ToolServer::restore(copilot_core::ToolServerParts {
        auth: AuthMode::OAuth,
        ..created.to_parts()
    });
    ToolServerRepository::update(&store, &oauth).await.unwrap();
    let sign_in = SignIn {
        sealed: b"tokens".to_vec(),
        expires_at: Some(at(5)),
        refreshable: true,
    };
    let save = async |previous: Option<&[u8]>| {
        let saved = store.save_sign_in(user, oauth.id(), &url, Some(&sign_in), previous);
        saved.await.unwrap()
    };
    assert!(!save(Some(b"other")).await);
    assert!(save(None).await);
    let listing = ToolListing {
        tools: Vec::new(),
        ttl: None,
        protocol_version: "2026-07-28".to_owned(),
    };
    let place = Location::Http(url.clone());
    let listed = store.save_listing(user, oauth.id(), &place, &listing, true, at(6));
    assert!(listed.await.unwrap());
    let get = async || {
        let server = ToolServerRepository::get(&store, user, oauth.id()).await;
        server.unwrap().unwrap()
    };
    ToolServerRepository::update(&store, &oauth).await.unwrap();
    let stored = get().await;
    assert_eq!(stored.sign_in(), Some(&sign_in));
    assert!(stored.review_required(), "the new list was not reviewed");
    assert_eq!(stored.protocol_version(), Some("2026-07-28"));
    store.stale(user, oauth.id()).await.unwrap();
    assert!(get().await.cache().unwrap().ttl.unwrap().is_zero());

    let elsewhere = BaseUrl::parse("https://other.example.com", NetworkScope::Public).unwrap();
    let moved = ToolServer::restore(copilot_core::ToolServerParts {
        location: Location::Http(elsewhere),
        ..oauth.to_parts()
    });
    ToolServerRepository::update(&store, &moved).await.unwrap();
    assert_eq!(get().await.sign_in(), None);
    let listed = store.save_listing(user, oauth.id(), &place, &listing, false, at(7));
    assert!(!listed.await.unwrap(), "the list of the old address");

    let flow = SignInFlow {
        id: Uuid::now_v7(),
        user_id: user,
        server_id: oauth.id(),
        state_hash: vec![1; 32],
        sealed: b"flow".to_vec(),
        confirm_hash: None,
        attempts: 0,
        created_at: at(1),
        expires_at: at(2),
    };
    SignInRepository::insert(&store, &flow).await.unwrap();
    assert_eq!(store.attempt(flow.id).await.unwrap(), 1);
    let taken = SignInRepository::take(&store, &[1; 32]).await.unwrap();
    assert_eq!(taken.unwrap().id, flow.id);
    let twice = SignInRepository::take(&store, &[1; 32]).await.unwrap();
    assert!(twice.is_none());
}

#[tokio::test]
async fn models_have_the_same_id_on_every_device() {
    let (_one, first, user) = store();
    let (_two, second, _) = store();
    let provider = Provider::define(
        NewProvider::new("openai", Preset::OpenAi),
        NetworkScope::Public,
    )
    .unwrap();
    let offered = |id: &str| OfferedModel {
        remote_id: id.to_owned(),
        display_name: id.to_uppercase(),
        context_window: Some(1_000),
        max_output_tokens: None,
        capabilities: Capabilities::default(),
    };
    for store in [&first, &second] {
        let connections = std::slice::from_ref(&provider);
        store.register(connections).await.unwrap();
        let models = vec![offered("a"), offered("b")];
        store.sync(provider.id(), models).await.unwrap();
    }
    let models = ModelRepository::list(&first, user).await.unwrap();
    let others = ModelRepository::list(&second, user).await.unwrap();
    let ids = |models: &[copilot_core::Model]| -> Vec<ModelId> {
        models.iter().map(copilot_core::Model::id).collect()
    };
    assert_eq!((models.len(), ids(&models)), (2, ids(&others)));

    let used = Chat::create(user, home(&first, user).await, at(0)).with_model(Some(models[1].id()));
    ChatRepository::insert(&first, &used).await.unwrap();
    first.sync(provider.id(), Vec::new()).await.unwrap();
    let left = first.all().await.unwrap();
    assert_eq!(ids(&left), [models[1].id()], "the one a chat names");
    assert!(!left[0].available());
    first.register(&[]).await.unwrap();
    let listed = ModelRepository::list(&first, user).await.unwrap();
    assert!(listed.is_empty());
}

#[tokio::test]
async fn memories_have_levels_and_plugins_choices() {
    let (_folder, store, user) = store();
    let chat = chat(&store, user).await;
    let persona = Persona::create(user, "Garden", at(0)).unwrap();
    PersonaRepository::insert(&store, &persona).await.unwrap();
    let memory = |content: &str, persona| {
        let row = copilot_records::rows::MemoryRow {
            created_at: at(0),
            updated_at: at(0),
            id: Uuid::now_v7(),
            user_id: user.uuid(),
            persona_id: persona,
            chat_id: None,
            accepted: true,
            enabled: true,
            source: "user".to_owned(),
            content: content.to_owned(),
        };
        Memory::try_from(row).unwrap()
    };
    let own = memory("Likes ÄPFEL", None);
    let local = memory("Grows roses", Some(persona.id().uuid()));
    let insert = async |memory: &Memory| MemoryRepository::insert(&store, memory, 1).await;
    assert!(insert(&own).await.unwrap() && insert(&local).await.unwrap());
    assert!(!insert(&memory("Too many", None)).await.unwrap());
    let find = MemoryQuery {
        persona: Some(None),
        accepted: Some(true),
        text: Some("äpfel".to_owned()),
    };
    let found = MemoryRepository::list(&store, user, &find).await.unwrap();
    assert_eq!(found, std::slice::from_ref(&own));
    store
        .set_for_chat(user, chat.id(), own.id(), false)
        .await
        .unwrap();
    let active = store.of_chat(user, chat.id(), persona.id()).await;
    let active: Vec<_> = active
        .unwrap()
        .into_iter()
        .map(|entry| (entry.memory.id(), entry.enabled))
        .collect();
    assert_eq!(active, [(own.id(), false), (local.id(), true)]);

    let plugin = plugin(user);
    store.save_plugin(&plugin).await.unwrap();
    for choice in [Some(false), Some(true), None] {
        let chosen = store.choose(user, persona.id(), plugin.id, choice);
        chosen.await.unwrap();
        let listed = store.plugins(user, Some(persona.id())).await.unwrap();
        assert_eq!((&listed[0].plugin, listed[0].choice), (&plugin, choice));
    }
}

#[tokio::test]
async fn files_and_earlier_chats_are_searched_by_the_rarest_word() {
    let (_folder, store, user) = store();
    let (reader, other) = (chat(&store, user).await, chat(&store, user).await);
    let notes = file(&store, user, FileOwner::Chat(reader.id()), b"data").await;
    let piece = |page, text: &str| Piece {
        page: Some(page),
        heading: None,
        text: text.to_owned(),
        scanned: false,
    };
    let pieces = [
        piece(1, "the tulip and the rose"),
        piece(2, "the the the the"),
        piece(3, "the shed"),
    ];
    assert_eq!(
        store.unindexed(user, &[notes.id()]).await.unwrap(),
        [notes.id()]
    );
    for _ in 0..2 {
        store.index(user, notes.id(), &pieces).await.unwrap();
    }
    assert!(
        store
            .unindexed(user, &[notes.id()])
            .await
            .unwrap()
            .is_empty()
    );
    let hits = store
        .search_files(user, &[notes.id()], "the Tulip, the", 2)
        .await
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].passage.page, Some(1));
    assert!((hits[0].score - 1.0).abs() < 0.001 && hits[1].score < 0.3);
    let read = store
        .read_file(user, notes.id(), ReadFrom::Page(2), 5)
        .await
        .unwrap();
    let parts: Vec<u32> = read.iter().map(|passage| passage.part).collect();
    assert_eq!(parts, [2, 3]);

    let earlier = Message::user(user, other.id(), text("My tulip died"), at(1));
    store.append(user, &earlier).await.unwrap();
    let later = Message::user(user, other.id(), text("Thanks"), at(2));
    store.append(user, &later).await.unwrap();
    let search = async |scope: ChatScope, query: Option<&str>| -> Vec<MessageId> {
        let filter = ChatFilter {
            query: query.map(ToOwned::to_owned),
            ..ChatFilter::default()
        };
        let found = store.search_chats(user, reader.id(), &scope, &filter, 5);
        let found = found.await.unwrap();
        found.iter().map(|passage| passage.message_id).collect()
    };
    let account = || ChatScope::Account;
    assert_eq!(search(account(), Some("rose tulip")).await, [earlier.id()]);
    assert_eq!(search(account(), None).await, [later.id(), earlier.id()]);
    assert_eq!(search(ChatScope::Chats(Vec::new()), None).await, []);
    assert_eq!(search(account(), Some("?!")).await, []);

    let access = ChatAccess {
        mode: ChatAccessMode::Selected,
        chats: vec![other.id()],
    };
    let of_reader = Reader::Chat(reader.id());
    assert!(
        store
            .set_access(user, of_reader, Some(&access))
            .await
            .unwrap()
    );
    assert_eq!(store.access(user, of_reader).await.unwrap(), Some(access));
    let unknown = ChatAccess {
        mode: ChatAccessMode::Selected,
        chats: vec![ChatId::generate()],
    };
    assert!(
        !store
            .set_access(user, of_reader, Some(&unknown))
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_change_marks_the_record_it_belongs_to() {
    let (_folder, store, user) = store();
    let docs = server(&store, user, "docs").await;
    let chat = chat(&store, user).await;
    let message = Message::user(user, chat.id(), text("Hi"), at(1));
    store.append(user, &message).await.unwrap();
    let chat_record = (RecordKind::Chat, chat.id().uuid());
    let message_record = (RecordKind::Message, message.id().uuid());
    let all = [
        (RecordKind::Persona, chat.persona_id().uuid()),
        (RecordKind::ToolServer, docs.id().uuid()),
        chat_record,
        message_record,
    ];
    assert_eq!(dirty(&store).await, HashSet::from(all));

    let approved = ApprovedTool {
        server_id: docs.id(),
        name: "search".to_owned(),
    };
    store.approve(user, chat.id(), &[approved]).await.unwrap();
    assert_eq!(dirty(&store).await, HashSet::from([chat_record]));
    // The approval goes with its server.
    ToolServerRepository::delete(&store, user, docs.id())
        .await
        .unwrap();
    let both = [(RecordKind::ToolServer, docs.id().uuid()), chat_record];
    assert_eq!(dirty(&store).await, HashSet::from(both));
    let quietly = |db: &Db<'_>| {
        db.execute("INSERT INTO quiet (id) VALUES (1)", [])?;
        db.execute("DELETE FROM chats", [])?;
        db.execute("DELETE FROM quiet", [])
    };
    store.write_quietly("test", quietly).await.unwrap();
    assert_eq!(dirty(&store).await, HashSet::new());
}

#[tokio::test]
async fn a_main_thread_is_one_and_follows_its_assistants_name() {
    let (_folder, store, user) = store();
    let thread = chat(&store, user).await;
    let home = PersonaRepository::get(&store, user, thread.persona_id());
    let home = home.await.unwrap().unwrap();
    let main = Chat::main(&home, at(0));
    for _ in 0..2 {
        ChatRepository::insert_main(&store, &main).await.unwrap();
    }
    let query = ChatQuery {
        main: Some(true),
        ..ChatQuery::default()
    };
    let page = ChatRepository::list(&store, user, query).await.unwrap();
    assert_eq!(page.items.len(), 1);
    let renamed = home.with_name("Luna").unwrap();
    PersonaRepository::update(&store, &renamed).await.unwrap();
    let main = ChatRepository::get(&store, user, main.id()).await.unwrap();
    assert_eq!(main.unwrap().title(), "Luna");

    let main = Chat::main(&renamed, at(1));
    assert!(
        ChatRepository::delete(&store, user, main.id())
            .await
            .unwrap()
    );
    ChatRepository::insert_main(&store, &main).await.unwrap();
    let again = ChatRepository::get(&store, user, main.id()).await.unwrap();
    assert!(again.is_some(), "cleared, and there again");
}

#[test]
fn an_orphaned_sidecar_or_unsupported_schema_is_never_a_fresh_store() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("copilot.db");
    let user = UserId::new(Uuid::now_v7());
    let clock = || Arc::new(FixedClock::new(at(0)));
    assert!(Store::open(&path, &KEY, user, clock()).is_err());
    assert!(!path.exists());
    for sidecar in Store::files(&path).into_iter().skip(1) {
        fs::write(&sidecar, b"pending").unwrap();
        assert!(Store::new(&path, &KEY, user, clock()).is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(&sidecar).unwrap(), b"pending");
        fs::remove_file(sidecar).unwrap();
    }
    for version in [0, VERSION + 1] {
        let db = connect(&path, &KEY, OpenFlags::default()).unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        drop(db);
        let before = fs::read(&path).unwrap();
        assert!(Store::open(&path, &KEY, user, clock()).is_err());
        assert!(Store::new(&path, &KEY, user, clock()).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}
