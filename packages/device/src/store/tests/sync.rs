//! Two devices and a server that knows only versions, without the encryption between them.

use std::collections::BTreeMap;

use copilot_core::{RunOutcome, RunRecord, ScheduleId};
use rusqlite::params;

use super::*;
use crate::store::{Content, Incoming, Outgoing, Task};

const KID: &str = "key-1";

#[derive(Default)]
pub(super) struct Server {
    version: i64,
    records: BTreeMap<(i16, Uuid), (i64, String, Content)>,
}

impl Server {
    fn write(&mut self, kid: &str, records: &[Outgoing]) -> Vec<Option<i64>> {
        let mut versions = Vec::new();
        for record in records {
            let id = (record.kind.number(), record.id);
            let here = self.records.get(&id).map_or(0, |(version, ..)| *version);
            versions.push((here == record.base).then(|| {
                self.version += 1;
                let sealed = (self.version, kid.to_owned(), record.content.clone());
                self.records.insert(id, sealed);
                self.version
            }));
        }
        versions
    }

    fn after(&self, version: i64) -> Vec<Incoming> {
        let mut records: Vec<Incoming> = self
            .records
            .iter()
            .filter(|(_, (at, ..))| *at > version)
            .map(|((kind, id), (at, kid, content))| Incoming {
                version: *at,
                kind: records::kind(i64::from(*kind)).unwrap(),
                id: *id,
                kid: kid.clone(),
                content: content.clone(),
            })
            .collect();
        records.sort_by_key(|record| record.version);
        records
    }
}

async fn pull(store: &Store, server: &Server) {
    loop {
        let from = store.standing(KID).await.unwrap().version;
        let page: Vec<_> = server.after(from).into_iter().take(3).collect();
        let last = page.is_empty().then_some(server.version);
        store.receive(page, last).await.unwrap();
        if last.is_some() {
            break;
        }
    }
}

/// Sends everything, or only `batches` requests.
async fn push(store: &Store, server: &mut Server, kid: &str, batches: usize) {
    for _ in 0..batches {
        let records = store.pending(kid).await.unwrap();
        if records.is_empty() {
            break;
        }
        let versions = server.write(kid, &records);
        let sent = records
            .iter()
            .map(|item| (item.kind, item.id, item.content.rev))
            .collect();
        let refused = versions.iter().any(Option::is_none);
        store.sent(kid, sent, versions).await.unwrap();
        if refused {
            break;
        }
    }
}

pub(super) async fn sync(store: &Store, server: &mut Server) {
    for _ in 0..5 {
        pull(store, server).await;
        push(store, server, KID, 100).await;
        if store.standing(KID).await.unwrap().waiting == 0 {
            pull(store, server).await;
        }
    }
}

/// Everything that is synchronized, by record.
pub(super) async fn everything(store: &Store) -> BTreeMap<(i16, Uuid), String> {
    let mut all = BTreeMap::new();
    for kind in records::ALL {
        for record in store.export(kind, None).await.unwrap() {
            all.insert((kind.number(), record.id), record.rows.to_string());
        }
    }
    let replaced = store.read("test.notes", |db| {
        db.values::<String>("SELECT id FROM notes WHERE replaced", [])
    });
    for id in replaced.await.unwrap() {
        let key = (RecordKind::Note.number(), id.parse().unwrap());
        all.insert(key, "replaced".to_owned());
    }
    all
}

pub(super) fn pair() -> ([TempDir; 2], Store, Store, Server, UserId) {
    let (one, first, user) = store();
    let two = tempfile::tempdir().unwrap();
    let second = open(&two, user).unwrap();
    ([one, two], first, second, Server::default(), user)
}

async fn title(store: &Store, user: UserId, chat: ChatId, title: &str) {
    let stored = ChatRepository::get(store, user, chat).await.unwrap();
    let changed = stored.unwrap().titled_by(title);
    ChatRepository::update(store, &changed).await.unwrap();
}

/// Times are stored to the millisecond by the triggers.
async fn later() {
    tokio::time::sleep(std::time::Duration::from_millis(3)).await;
}

#[tokio::test]
async fn a_chat_with_everything_arrives_as_it_was() {
    let (_folders, first, second, mut server, user) = pair();
    let docs = super::server(&first, user, "docs").await;
    let persona = Persona::create(user, "Garden", at(0))
        .unwrap()
        .with_tool_servers(vec![docs.id()]);
    PersonaRepository::insert(&first, &persona).await.unwrap();
    let approved = ApprovedTool {
        server_id: docs.id(),
        name: "search".to_owned(),
    };
    let chat = Chat::create(user, persona.id(), at(0))
        .with_tool_overrides(vec![ServerOverride {
            server_id: docs.id(),
            enabled: true,
        }])
        .approving(approved);
    ChatRepository::insert(&first, &chat).await.unwrap();
    let question = Message::user(user, chat.id(), text("Hello, my friend"), at(1));
    first.append(user, &question).await.unwrap();
    let running = answer(&chat, MessageStatus::Streaming, text("Half"), 2);
    first.append(user, &running).await.unwrap();
    file(&first, user, FileOwner::Chat(chat.id()), b"data").await;

    sync(&first, &mut server).await;
    let messages = server.records.keys().filter(|(kind, _)| *kind == 10);
    assert_eq!(messages.count(), 1, "the unfinished answer stays here");
    let mut sent = everything(&first).await;
    sent.remove(&(10, running.id().uuid()));
    sync(&second, &mut server).await;
    assert_eq!(everything(&second).await, sent);
    let hits = second.search(user, "friend", 5).await.unwrap();
    assert_eq!(hits.len(), 1, "it can be found");
    let standing = second.standing(KID).await.unwrap();
    assert_eq!((standing.waiting, standing.complete), (0, true));
    let version = server.version;
    sync(&second, &mut server).await;
    assert_eq!(server.version, version, "nothing is sent back");
}

#[tokio::test]
async fn the_later_change_wins_and_a_deletion_always() {
    let (_folders, first, second, mut server, user) = pair();
    let (kept, gone) = (chat(&first, user).await, chat(&first, user).await);
    sync(&first, &mut server).await;
    sync(&second, &mut server).await;

    title(&second, user, kept.id(), "Earlier").await;
    ChatRepository::delete(&first, user, gone.id())
        .await
        .unwrap();
    later().await;
    title(&first, user, kept.id(), "Later").await;
    title(&second, user, gone.id(), "Still here").await;
    let message = Message::user(user, gone.id(), text("Hi"), at(5));
    second.append(user, &message).await.unwrap();
    for store in [&first, &second, &first, &second] {
        sync(store, &mut server).await;
    }
    for store in [&first, &second] {
        let stored = ChatRepository::get(store, user, kept.id()).await.unwrap();
        assert_eq!(stored.unwrap().title(), "Later");
        let stored = ChatRepository::get(store, user, gone.id()).await.unwrap();
        assert_eq!(stored, None);
    }
    assert_eq!(everything(&first).await, everything(&second).await);
}

/// The sign-in of a tool server lasts until `expires_at`.
async fn sign_in(store: &Store, user: UserId, server: &ToolServer, expires_at: i64) {
    let sign_in = SignIn {
        sealed: format!("tokens {expires_at}").into_bytes(),
        expires_at: Some(at(expires_at)),
        refreshable: true,
    };
    let url = server.url().unwrap();
    let saved = store.save_sign_in(user, server.id(), url, Some(&sign_in), None);
    assert!(saved.await.unwrap());
}

#[tokio::test]
async fn the_newer_tokens_stay_whichever_change_of_a_tool_server_wins() {
    for renews_first in [true, false] {
        let (_folders, first, second, mut server, user) = pair();
        let docs = super::server(&first, user, "docs").await;
        let docs = ToolServer::restore(copilot_core::ToolServerParts {
            auth: AuthMode::OAuth,
            ..docs.to_parts()
        });
        ToolServerRepository::update(&first, &docs).await.unwrap();
        sign_in(&first, user, &docs, 1).await;
        sync(&first, &mut server).await;
        sync(&second, &mut server).await;

        let renamed = ToolServer::restore(copilot_core::ToolServerParts {
            name: "Papers".to_owned(),
            ..docs.to_parts()
        });
        if renews_first {
            sign_in(&first, user, &docs, 2).await;
            later().await;
        }
        ToolServerRepository::update(&second, &renamed)
            .await
            .unwrap();
        if !renews_first {
            later().await;
            sign_in(&first, user, &docs, 2).await;
        }
        for store in [&first, &second, &first, &second] {
            sync(store, &mut server).await;
        }
        for store in [&first, &second] {
            let stored = ToolServerRepository::get(store, user, docs.id()).await;
            let stored = stored.unwrap().unwrap();
            assert_eq!(stored.sign_in().unwrap().sealed, b"tokens 2");
            assert_eq!(stored.name() == "Papers", renews_first);
        }
        let version = server.version;
        sync(&first, &mut server).await;
        assert_eq!(server.version, version, "nothing is sent back");
    }
}

/// The server as a device asks it on its own.
pub(super) struct Direct(pub(super) Arc<Mutex<Server>>);

#[async_trait::async_trait]
impl crate::store::Server for Direct {
    async fn content(&self, _id: FileId) -> DomainResult<Option<Bytes>> {
        Ok(None)
    }

    async fn claim(&self, record: Outgoing) -> DomainResult<Option<(String, i64)>> {
        let versions = self.0.lock().await.write(KID, &[record]);
        Ok(versions[0].map(|version| (KID.to_owned(), version)))
    }
}

async fn stored(store: &Store, user: UserId, id: ScheduleId) -> Schedule {
    let schedule = ScheduleRepository::get(store, user, id).await;
    schedule.unwrap().unwrap()
}

#[tokio::test]
async fn one_device_takes_a_run_and_a_change_of_another_does_not_bring_it_back() {
    let (_folders, first, second, server, user) = pair();
    let server = Arc::new(Mutex::new(server));
    super::home(&first, user).await;
    let schedule = schedule(user);
    let id = schedule.id();
    ScheduleRepository::insert(&first, &schedule).await.unwrap();
    for store in [&first, &second] {
        store.set_server(Arc::new(Direct(server.clone())));
        sync(store, &mut *server.lock().await).await;
    }

    let running = RunStatus::Running;
    let (one, other) = tokio::join!(
        first.advance(id, at(10), at(99), at(11), running),
        second.advance(id, at(10), at(99), at(12), running),
    );
    let claims = [one.unwrap(), other.unwrap()];
    assert!(claims[0] != claims[1], "{claims:?}");
    let (winner, loser) = match claims[0] {
        true => (&first, &second),
        false => (&second, &first),
    };

    // The other device changes what it still has.
    let renamed = schedule.clone().with_name("Later").unwrap().touched(at(20));
    later().await;
    ScheduleRepository::update(loser, &renamed).await.unwrap();
    sync(loser, &mut *server.lock().await).await;
    let read = stored(loser, user, id).await;
    assert_eq!((read.name(), read.next_run_at()), ("Later", Some(at(99))));
    assert_eq!(read.last_status(), Some(running));

    // Both know an end now: the one of the device that ran it, and that it was given up.
    let started_at = read.last_run_at().unwrap();
    let ok = RunRecord::new(RunOutcome::Ok, started_at);
    ScheduleRepository::record(winner, id, &ok).await.unwrap();
    let lost = RunRecord::follow_up(RunOutcome::Ended("Lost.".to_owned()), started_at);
    later().await;
    ScheduleRepository::record(loser, id, &lost).await.unwrap();
    for store in [winner, loser, winner] {
        sync(store, &mut *server.lock().await).await;
    }
    for store in [winner, loser] {
        let read = stored(store, user, id).await;
        assert_eq!(read.last_status(), Some(RunStatus::Ok));
        assert_eq!((read.name(), read.next_run_at()), ("Later", Some(at(99))));
    }
}

#[tokio::test]
async fn a_schedule_that_was_turned_off_stays_off_after_a_run_elsewhere() {
    let (_folders, first, second, server, user) = pair();
    let server = Arc::new(Mutex::new(server));
    super::home(&first, user).await;
    let schedule = schedule(user);
    let id = schedule.id();
    ScheduleRepository::insert(&first, &schedule).await.unwrap();
    for store in [&first, &second] {
        store.set_server(Arc::new(Direct(server.clone())));
        sync(store, &mut *server.lock().await).await;
    }
    let off = schedule.clone().disabled(None);
    assert!(second.reschedule(&off, &schedule).await.unwrap());
    let running = RunStatus::Running;
    let taken = first.advance(id, at(10), at(99), at(11), running).await;
    assert!(taken.unwrap());
    for store in [&second, &first] {
        sync(store, &mut *server.lock().await).await;
    }
    for store in [&first, &second] {
        let read = stored(store, user, id).await;
        assert_eq!((read.enabled(), read.next_run_at()), (false, None));
        assert_eq!(read.last_run_at(), Some(at(11)));
    }
}

#[tokio::test]
async fn pages_that_two_devices_had_read_are_all_kept() {
    let (_folders, first, second, mut server, user) = pair();
    let chat = chat(&first, user).await;
    let file = file(&first, user, FileOwner::Chat(chat.id()), b"scan").await;
    sync(&first, &mut server).await;
    sync(&second, &mut server).await;
    for (store, page) in [(&first, 1), (&second, 2)] {
        let id = file.id().to_string();
        let scan = move |db: &Db<'_>| {
            let sql = "INSERT INTO file_scans (file_id, page, content) VALUES (?1, ?2, 'Text')";
            db.execute(sql, params![id, page])
        };
        store.write("test", scan).await.unwrap();
        later().await;
    }
    for store in [&first, &second, &first, &second] {
        sync(store, &mut server).await;
    }
    for store in [&first, &second] {
        let sql = "SELECT page FROM file_scans ORDER BY page";
        let pages: Vec<u32> = store.read("test", |db| db.values(sql, [])).await.unwrap();
        assert_eq!(pages, [1, 2]);
    }
    let version = server.version;
    sync(&first, &mut server).await;
    assert_eq!(server.version, version, "nothing is sent back");
}

#[tokio::test]
async fn a_chat_started_with_a_deleted_persona_goes() {
    let (_folders, first, second, mut server, user) = pair();
    let persona = Persona::create(user, "Garden", at(0)).unwrap();
    PersonaRepository::insert(&first, &persona).await.unwrap();
    sync(&first, &mut server).await;
    sync(&second, &mut server).await;

    let late = Chat::create(user, persona.id(), at(0));
    ChatRepository::insert(&second, &late).await.unwrap();
    let message = Message::user(user, late.id(), text("Hi"), at(1));
    second.append(user, &message).await.unwrap();
    PersonaRepository::delete(&first, user, persona.id())
        .await
        .unwrap();
    for store in [&second, &first, &second, &first] {
        sync(store, &mut server).await;
    }
    for store in [&first, &second] {
        let gone = ChatRepository::get(store, user, late.id()).await.unwrap();
        assert_eq!(gone, None);
    }
    assert_eq!(everything(&first).await, everything(&second).await);
}

#[tokio::test]
async fn the_first_assistant_gives_way_to_a_changed_one() {
    let (_folders, first, second, mut server, user) = pair();
    let id = super::home(&first, user).await;
    let named = Persona::first(user, at(0)).with_name("Luna").unwrap();
    PersonaRepository::update(&first, &named).await.unwrap();
    sync(&first, &mut server).await;
    // This device started before it heard of the change.
    later().await;
    super::home(&second, user).await;
    sync(&second, &mut server).await;
    sync(&first, &mut server).await;
    for store in [&first, &second] {
        let kept = PersonaRepository::get(store, user, id).await.unwrap();
        assert_eq!(kept.unwrap().name(), "Luna");
    }
}

#[tokio::test]
async fn half_of_a_push_waits_for_the_rest() {
    let (_folders, first, second, mut server, user) = pair();
    let chat = chat(&first, user).await;
    let message = Message::user(user, chat.id(), text("Hi"), at(1));
    first.append(user, &message).await.unwrap();
    // The message gets to the server without its chat.
    let records = first.pending(KID).await.unwrap();
    server.write(KID, &records[1..]);
    pull(&second, &server).await;
    assert!(everything(&second).await.is_empty());
    sync(&first, &mut server).await;
    pull(&second, &server).await;
    assert_eq!(everything(&second).await, everything(&first).await);
}

#[tokio::test]
async fn the_same_server_and_plugin_on_two_devices_become_one_of_each_kind() {
    let (_folders, first, second, mut server, user) = pair();
    for store in [&first, &second] {
        super::server(store, user, "docs").await;
        store.save_plugin(&plugin(user)).await.unwrap();
    }
    for store in [&first, &second, &first, &second] {
        sync(store, &mut server).await;
    }
    let servers = ToolServerRepository::list(&second, user).await.unwrap();
    let mut slugs: Vec<_> = servers.iter().map(|item| item.slug().as_str()).collect();
    slugs.sort_unstable();
    assert_eq!(slugs, ["docs", "docs2"]);
    assert_eq!(second.plugins(user, None).await.unwrap().len(), 1);
    assert_eq!(everything(&first).await, everything(&second).await);
}

#[tokio::test]
async fn an_old_copy_from_the_server_does_not_replace_a_newer_one() {
    let (_folders, first, second, mut server, user) = pair();
    let chat = chat(&first, user).await;
    sync(&first, &mut server).await;
    let old = server.records.clone();
    title(&first, user, chat.id(), "New").await;
    sync(&first, &mut server).await;
    sync(&second, &mut server).await;
    for (id, (_, kid, content)) in old {
        server.version += 1;
        server.records.insert(id, (server.version, kid, content));
    }
    sync(&second, &mut server).await;
    let stored = ChatRepository::get(&second, user, chat.id()).await.unwrap();
    assert_eq!(stored.unwrap().title(), "New");
    sync(&first, &mut server).await;
    let stored = ChatRepository::get(&first, user, chat.id()).await.unwrap();
    assert_eq!(stored.unwrap().title(), "New");
}

/// The server lost what came after its last backup.
#[tokio::test]
async fn a_restored_backup_gets_everything_back() {
    let (_folders, first, second, mut server, user) = pair();
    let old = chat(&first, user).await;
    sync(&first, &mut server).await;
    sync(&second, &mut server).await;
    let backup = (server.version, server.records.clone());
    title(&first, user, old.id(), "New").await;
    later().await;
    let new = chat(&first, user).await;
    sync(&first, &mut server).await;
    (server.version, server.records) = backup;

    assert!(server.version < first.standing(KID).await.unwrap().version);
    first.start_over().await.unwrap();
    sync(&first, &mut server).await;
    sync(&second, &mut server).await;
    let stored = ChatRepository::get(&second, user, old.id()).await.unwrap();
    assert_eq!(stored.unwrap().title(), "New");
    let stored = ChatRepository::get(&second, user, new.id()).await.unwrap();
    assert_eq!(stored, Some(new));
    assert_eq!(everything(&first).await, everything(&second).await);
}

#[tokio::test]
async fn a_replaced_key_is_given_up_when_nothing_needs_it() {
    let (_folders, first, _, mut server, user) = pair();
    chat(&first, user).await;
    sync(&first, &mut server).await;
    assert!(first.note_resealed(KID).await.unwrap());
    assert!(first.is_resealed(KID).await.unwrap());
    assert!(!first.is_resealed("key-2").await.unwrap());
    assert!(!first.note_resealed("key-2").await.unwrap());
    push(&first, &mut server, "key-2", 1).await;
    assert!(first.note_resealed("key-2").await.unwrap());
    assert!(first.is_resealed("key-2").await.unwrap());
}

#[tokio::test]
async fn another_key_sends_everything_again() {
    let (_folders, first, second, mut server, user) = pair();
    let chat = chat(&first, user).await;
    sync(&first, &mut server).await;
    assert_eq!(first.standing("key-2").await.unwrap().waiting, 2);
    push(&first, &mut server, "key-2", 2).await;
    assert_eq!(first.standing("key-2").await.unwrap().waiting, 0);
    let kids: Vec<_> = server.records.values().map(|record| &record.1).collect();
    assert_eq!(kids, ["key-2", "key-2"]);
    pull(&second, &server).await;
    let stored = ChatRepository::get(&second, user, chat.id()).await.unwrap();
    assert_eq!(stored, Some(chat));
}

#[tokio::test]
async fn plaintext_of_the_server_is_imported_to_be_sealed() {
    let (_folders, first, second, mut server, user) = pair();
    let persona = Persona::create(user, "Garden", at(0)).unwrap();
    PersonaRepository::insert(&first, &persona).await.unwrap();
    let chat = Chat::create(user, persona.id(), at(0));
    ChatRepository::insert(&first, &chat).await.unwrap();
    let picture = file(&first, user, FileOwner::Chat(chat.id()), b"data").await;

    super::chat(&second, user).await;
    second.clear(4).await.unwrap();
    assert_eq!(second.task().await.unwrap(), Some(Task::Start));
    // The chat comes before the persona it is in.
    for kind in records::ALL.into_iter().rev() {
        let page = first.export(kind, None).await.unwrap();
        second.import(page).await.unwrap();
    }
    second.finish_import().await.unwrap();
    second
        .keep_file(picture.id().uuid(), b"data".to_vec())
        .await
        .unwrap();
    assert_eq!(second.task().await.unwrap(), Some(Task::TurnOn));
    assert_eq!(everything(&second).await, everything(&first).await);
    let unsent = second.unsent(picture.id().uuid()).await.unwrap();
    assert_eq!(unsent.as_deref(), Some(&b"data"[..]));
    second.file_sent(picture.id().uuid()).await.unwrap();
    assert_eq!(second.unsent(picture.id().uuid()).await.unwrap(), None);
    let standing = second.standing(KID).await.unwrap();
    assert_eq!(
        (standing.version, standing.waiting, standing.complete),
        (4, 3, true)
    );
    server.version = 4;
    push(&second, &mut server, KID, 10).await;
    assert_eq!(server.records.len(), 3);
}

/// Numbers that look random and are the same in every run.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % sides
    }

    pub(super) fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.roll(items.len())])
    }
}

async fn ids(store: &Store, kind: RecordKind) -> Vec<Uuid> {
    let records = store.export(kind, None).await.unwrap();
    records.into_iter().map(|record| record.id).collect()
}

/// Does something that a person could do.
async fn act(store: &Store, user: UserId, dice: &mut Dice, step: usize) {
    let chat = dice
        .pick(&ids(store, RecordKind::Chat).await)
        .map(ChatId::new);
    let persona = dice
        .pick(&ids(store, RecordKind::Persona).await)
        .map(copilot_core::PersonaId::new);
    match (dice.roll(9), chat, persona) {
        (0, ..) => {
            let persona = Persona::create(user, &format!("Persona {step}"), at(0)).unwrap();
            PersonaRepository::insert(store, &persona).await.unwrap();
        }
        (1 | 2, _, persona) => {
            let persona = match persona {
                Some(persona) => persona,
                None => super::home(store, user).await,
            };
            let chat = Chat::create(user, persona, at(0));
            ChatRepository::insert(store, &chat).await.unwrap();
        }
        (3 | 4, Some(chat), _) => {
            let message = Message::user(user, chat, text(&format!("Text {step}")), at(1));
            store.append(user, &message).await.unwrap();
        }
        (5, Some(chat), _) => {
            let stored = ChatRepository::get(store, user, chat).await.unwrap();
            let changed = stored.unwrap().with_instructions(&format!("Rule {step}"));
            ChatRepository::update(store, &changed).await.unwrap();
        }
        (6, Some(chat), _) => {
            let source = ChatRepository::get(store, user, chat).await.unwrap();
            let fork = ChatFork {
                chat: source.unwrap().forked(at(1)),
                messages: Vec::new(),
                context: None,
                files: Vec::new(),
            };
            store.insert_fork(&fork, 1_000).await.unwrap();
        }
        (7, Some(chat), _) => {
            ChatRepository::delete(store, user, chat).await.unwrap();
        }
        (8, _, Some(persona)) if dice.roll(2) == 0 => {
            PersonaRepository::delete(store, user, persona)
                .await
                .unwrap();
        }
        _ => {}
    }
}

#[tokio::test]
async fn devices_that_do_anything_in_any_order_end_up_the_same() {
    for seed in 0..6 {
        let (_folders, first, second, mut server, user) = pair();
        let mut dice = Dice(seed);
        for step in 0..60 {
            let store = if dice.roll(2) == 0 { &first } else { &second };
            act(store, user, &mut dice, step).await;
            match dice.roll(6) {
                0 => sync(store, &mut server).await,
                1 => pull(store, &server).await,
                // Interrupted, or the answer got lost.
                2 => {
                    pull(store, &server).await;
                    let records = store.pending(KID).await.unwrap();
                    let some = dice.roll(records.len() + 1);
                    server.write(KID, &records[..some]);
                }
                _ => {}
            }
        }
        for store in [&first, &second, &first, &second] {
            sync(store, &mut server).await;
        }
        let version = server.version;
        let (one, two) = (everything(&first).await, everything(&second).await);
        assert_eq!(one, two, "seed {seed}");
        assert_eq!(server.version, version);
        let live = server
            .records
            .values()
            .filter(|item| item.2.tables.is_some());
        assert_eq!(live.count(), one.len(), "seed {seed}");
        for store in [&first, &second] {
            let staged = store
                .read("test", |db| {
                    db.value::<i64>("SELECT count(*) FROM incoming", [])
                })
                .await
                .unwrap();
            assert_eq!(staged, Some(0), "seed {seed}");
        }
    }
}
