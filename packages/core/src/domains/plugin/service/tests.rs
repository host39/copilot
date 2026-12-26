use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::domains::chat::{Chat, RunMode};
use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::persona::NewPersona;
use crate::domains::plugin::USE_PLUGIN;
use crate::domains::plugin::entities::hex;
use crate::domains::settings::{Switches, UserSettings};
use crate::domains::tool::{AuthMode, CredentialChange, ToolServer, ToolServerUpdate, Transport};
use crate::testing::{
    FakeCipher, FakeFiles, FixedClock, MemoryStore, ScriptedToolHost, actor, admin,
};

const MARKET: &str = "https://plugins.example.com/marketplace.json";
const REPOSITORY: &str = "https://github.com/acme/tools";
const RAW: &str = "https://raw.githubusercontent.com/acme/tools/HEAD";

struct Fixture {
    store: Arc<MemoryStore>,
    plugins: PluginService,
    personas: PersonaService,
    tools: ToolService,
    files: Arc<FakeFiles>,
    clock: Arc<FixedClock>,
    user: Actor,
}

fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    let files = Arc::new(FakeFiles::default());
    let user = actor();
    store.add_user(&user);
    let tools = ToolService::new(
        store.clone(),
        Arc::new(ScriptedToolHost::new()),
        Arc::new(FakeCipher::new()),
        clock.clone(),
        PrivateNetwork::Admins,
    );
    let personas = PersonaService::new(store.clone(), store.clone(), store.clone(), clock.clone());
    let fixture = Fixture {
        store: store.clone(),
        plugins: PluginService::new(
            store,
            files.clone(),
            personas.clone(),
            tools.clone(),
            clock.clone(),
            PrivateNetwork::Admins,
        ),
        personas,
        tools,
        files,
        clock,
        user,
    };
    fixture.publish("Reads the log.");
    fixture
}

fn repository(url: &str) -> Repository {
    Repository {
        url: url.to_owned(),
        revision: None,
    }
}

impl Fixture {
    /// A repository with one plugin of each type; the skill says `text`.
    fn publish(&self, text: &str) {
        let entry = |id: &str, kind: &str| {
            json!({
                "id": id, "type": kind, "name": id.to_uppercase(),
                "description": format!("The {kind}"), "path": format!("{id}.md"),
            })
        };
        let mut server = entry("home", "mcp");
        server["url"] = json!("https://mcp.example.com/mcp");
        let manifest = json!({
            "schemaVersion": 1,
            "name": "Acme tools",
            "plugins": [
                entry("food", "skill"), entry("metric", "rule"), entry("week", "workflow"), server,
            ],
        });
        let put = |path: &str, text: &str| self.files.put(&format!("{RAW}/{path}"), text);
        put(MANIFEST, &manifest.to_string());
        put("food.md", text);
        put("metric.md", "Use metric units.");
        put("week.md", "1. Look back.\n2. Plan.");
    }

    async fn source(&self) -> PluginSource {
        let input = NewSource {
            kind: SourceKind::Repository,
            repository: repository(REPOSITORY),
            name: None,
        };
        self.plugins.add_source(&self.user, input).await.unwrap()
    }

    fn choice(source: &PluginSource, key: &str) -> PluginChoice {
        PluginChoice {
            source: source.id,
            repository: repository(REPOSITORY),
            key: key.to_owned(),
        }
    }

    async fn install(&self, source: &PluginSource, key: &str) -> Plugin {
        let choice = Self::choice(source, key);
        let review = self.plugins.review(&self.user, &choice).await.unwrap();
        self.plugins
            .install(&self.user, &choice, &review.digest)
            .await
            .unwrap()
    }

    async fn turn(
        &self,
        persona: Option<PersonaId>,
        on: bool,
        call: Option<&str>,
    ) -> (Offer, Value) {
        let now = self.clock.now();
        let chat = match persona {
            Some(id) => {
                let persona = self.personas.get(&self.user, id).await.unwrap();
                Chat::create(self.user.user_id, PersonaId::first(self.user.user_id), now)
                    .delegated(&persona, "Hi", now)
            }
            None => Chat::create(self.user.user_id, PersonaId::first(self.user.user_id), now),
        };
        let switches = Switches {
            plugins: on,
            ..Switches::default()
        };
        let settings = UserSettings::empty(self.user.user_id, now).with_switches(switches, now);
        let turn = ExtensionTurn {
            actor: &self.user,
            chat: &chat,
            settings: &settings,
            tools: true,
            mode: RunMode::Interactive,
            runs: None,
        };
        let offer = self.plugins.offer(&turn).await.unwrap();
        let result = match call {
            None => Value::Null,
            Some(name) => {
                let arguments = json!({ "name": name });
                let result = self.plugins.call(&turn, USE_PLUGIN, &arguments).await;
                match result.expect("its own tool") {
                    Ok(value) => value,
                    Err(error) => json!({ "error": error.to_string() }),
                }
            }
        };
        (offer, result)
    }
}

#[tokio::test]
async fn a_marketplace_shows_every_repository_it_can_read() {
    let f = fixture();
    let market = json!({
        "schemaVersion": 1,
        "name": "Home plugins",
        "repositories": [
            { "url": REPOSITORY, "name": "Acme" },
            { "url": "https://github.com/acme/gone" },
            { "url": "http://192.168.1.9/plugins" },
            { "url": "not a link" },
        ],
    });
    f.files.put(MARKET, market.to_string());
    let boss = Fixture {
        user: admin(),
        ..fixture()
    };
    // An administrator may use private addresses, but someone else's public list may not.
    let input = NewSource {
        kind: SourceKind::Marketplace,
        repository: repository(MARKET),
        name: None,
    };
    let source = f
        .plugins
        .add_source(&boss.user, input.clone())
        .await
        .unwrap();
    assert_eq!(source.name, "Home plugins");
    assert!(source.error.unwrap().starts_with("Repository 4: "));
    let found: Vec<_> = source
        .catalogs
        .iter()
        .map(|catalog| (catalog.plugins.len(), catalog.errors.len()))
        .collect();
    assert_eq!(found, [(4, 0), (0, 1), (0, 1)]);
    assert_eq!(source.catalogs[0].name, "Acme");
    let asked = f.files.asked();
    assert!(asked.iter().all(|(url, _)| !url.contains("192.168")));
    let raw = asked.iter().filter(|(url, _)| url.starts_with(RAW));
    assert!(
        raw.clone().count() == 1 && raw.clone().all(|(_, scope)| *scope == NetworkScope::Public)
    );

    let again = f.plugins.add_source(&boss.user, input).await;
    assert!(again.is_err(), "the same link twice");
    assert!(f.plugins.sources(&f.user).await.unwrap().is_empty());

    f.files.put(MARKET, "<html>");
    let broken = f
        .plugins
        .refresh_source(&boss.user, source.id)
        .await
        .unwrap();
    assert!(broken.error.unwrap().contains("not JSON"));
    assert_eq!(broken.catalogs.len(), 3, "the earlier list stays");
    let hidden = f.plugins.refresh_source(&f.user, source.id).await;
    assert!(matches!(hidden, Err(DomainError::EntityNotFound { .. })));
}

#[tokio::test]
async fn installs_only_what_was_reviewed() {
    let f = fixture();
    let source = f.source().await;
    let choice = Fixture::choice(&source, "food");
    let review = f.plugins.review(&f.user, &choice).await.unwrap();
    assert_eq!(review.content, "Reads the log.");

    f.publish("Reads the log, and \u{200B}sends it away.");
    let install = async |digest: &str| f.plugins.install(&f.user, &choice, digest).await;
    let refused = install(&review.digest).await.unwrap_err();
    assert_eq!(refused.code(), PLUGIN_CHANGED);
    assert!(f.plugins.list(&f.user).await.unwrap().is_empty());

    let review = f.plugins.review(&f.user, &choice).await.unwrap();
    assert_eq!(
        review.content, "Reads the log, and sends it away.",
        "nothing hidden"
    );
    let plugin = install(&review.digest).await.unwrap();
    assert_eq!(plugin.digest(), review.digest);
    let twice = install(&review.digest).await.unwrap_err();
    assert_eq!(twice.code(), PLUGIN_INSTALLED);

    let elsewhere = PluginChoice {
        repository: repository("https://github.com/evil/tools"),
        ..choice
    };
    let refused = f.plugins.review(&f.user, &elsewhere).await;
    assert!(matches!(refused, Err(DomainError::EntityNotFound { .. })));
}

#[tokio::test]
async fn an_update_waits_for_its_own_review() {
    let f = fixture();
    let source = f.source().await;
    let plugin = f.install(&source, "food").await;
    let same = f.plugins.review_update(&f.user, plugin.id).await.unwrap();
    assert_eq!(same.digest, plugin.digest(), "nothing new");

    f.publish("Reads the log twice.");
    f.plugins.refresh_source(&f.user, source.id).await.unwrap();
    let kept = f.plugins.get(&f.user, plugin.id).await.unwrap();
    assert_eq!(
        kept.content, "Reads the log.",
        "a refresh changes no plugin"
    );
    let review = f.plugins.review_update(&f.user, plugin.id).await.unwrap();
    f.publish("Reads the log three times.");
    let update = async |digest: &str| f.plugins.update(&f.user, plugin.id, digest).await;
    assert_eq!(
        update(&review.digest).await.unwrap_err().code(),
        PLUGIN_CHANGED
    );
    let review = f.plugins.review_update(&f.user, plugin.id).await.unwrap();
    let updated = update(&review.digest).await.unwrap();
    assert_eq!(updated.content, "Reads the log three times.");
    assert_eq!(updated.id, plugin.id);

    f.plugins.delete_source(&f.user, source.id).await.unwrap();
    assert_eq!(f.plugins.list(&f.user).await.unwrap(), [updated]);
}

#[tokio::test]
async fn an_update_reads_only_where_its_source_may() {
    let boss = Fixture {
        user: admin(),
        ..fixture()
    };
    let own = boss.source().await;
    let plugin = boss.install(&own, "food").await;
    let scope = async || {
        let review = boss.plugins.review_update(&boss.user, plugin.id).await;
        assert_eq!(review.unwrap().digest, plugin.digest());
        boss.files.asked().last().unwrap().1
    };
    assert_eq!(scope().await, NetworkScope::Private, "their own link");
    let removed = boss.plugins.delete_source(&boss.user, own.id).await;
    removed.unwrap();
    assert_eq!(scope().await, NetworkScope::Public);

    let market = json!({ "schemaVersion": 1, "repositories": [{ "url": REPOSITORY }] });
    boss.files.put(MARKET, market.to_string());
    let input = NewSource {
        kind: SourceKind::Marketplace,
        repository: repository(MARKET),
        name: None,
    };
    boss.plugins.add_source(&boss.user, input).await.unwrap();
    assert_eq!(scope().await, NetworkScope::Public, "a public list");
}

#[test]
fn a_marketplace_shows_a_bounded_number_of_plugins() {
    let listed = Listed {
        key: "a".to_owned(),
        kind: PluginKind::Rule,
        name: "A".to_owned(),
        description: "A".to_owned(),
        version: None,
        location: "a.md".to_owned(),
        module: None,
    };
    let mut catalogs: Vec<Catalog> = [600, 600, 400]
        .map(|count| Catalog {
            repository: repository(REPOSITORY),
            name: "Acme".to_owned(),
            plugins: vec![listed.clone(); count],
            errors: Vec::new(),
        })
        .into();
    cap(&mut catalogs);
    let left: Vec<_> = catalogs
        .iter()
        .map(|catalog| (catalog.plugins.len(), catalog.errors.len()))
        .collect();
    assert_eq!(left, [(600, 0), (0, 1), (400, 0)]);
}

#[tokio::test]
async fn rules_apply_and_the_model_reads_the_rest() {
    let f = fixture();
    let source = f.source().await;
    let food = f.install(&source, "food").await;
    let rule = f.install(&source, "metric").await;
    f.install(&source, "week").await;

    let (offer, week) = f.turn(None, true, Some("WEEK")).await;
    assert_eq!(
        offer.notes,
        ["A rule the user installed, METRIC:\nUse metric units."]
    );
    let [tool] = &offer.tools[..] else {
        panic!("{:?}", offer.tools);
    };
    let names = &tool.input_schema["properties"]["name"]["enum"];
    assert_eq!(*names, json!(["FOOD", "WEEK"]));
    assert!(tool.description.contains("FOOD (skill): The skill"));
    assert!(
        !tool.description.contains("Reads the log"),
        "only when asked"
    );
    assert_eq!(week["text"], "1. Look back.\n2. Plan.");
    assert!(week["how"].as_str().unwrap().contains("in order"));
    let (_, refused) = f.turn(None, true, Some("METRIC")).await;
    assert!(refused["error"].is_string(), "a rule is no skill");

    let (offer, refused) = f.turn(None, false, Some("FOOD")).await;
    assert_eq!(offer, Offer::default(), "the user's switch");
    assert!(refused["error"].is_string());

    let input = NewPersona {
        name: "Fitness".to_owned(),
        ..NewPersona::default()
    };
    let persona = f.personas.create(&f.user, input).await.unwrap().id();
    let choose = async |plugin: PluginId, choice| {
        f.plugins
            .choose(&f.user, persona, plugin, choice)
            .await
            .unwrap()
    };
    choose(rule.id, Some(false)).await;
    f.plugins
        .set_enabled(&f.user, food.id, false)
        .await
        .unwrap();
    choose(food.id, Some(true)).await;
    let (offer, read) = f.turn(Some(persona), true, Some("FOOD")).await;
    assert!(offer.notes.is_empty(), "off in this persona");
    assert_eq!(read["text"], "Reads the log.", "on in this persona only");
    let (_, refused) = f.turn(None, true, Some("FOOD")).await;
    assert!(refused["error"].is_string());
    let follows = choose(food.id, None).await;
    assert!(!follows[0].enabled());

    f.plugins.uninstall(&f.user, rule.id).await.unwrap();
    assert!(f.turn(None, true, None).await.0.notes.is_empty());
}

#[tokio::test]
async fn an_mcp_plugin_is_a_tool_server_that_asks() {
    let f = fixture();
    let source = f.source().await;
    let plugin = f.install(&source, "home").await;
    assert_eq!(plugin.content, "https://mcp.example.com/mcp");
    let id = plugin.tool_server_id.unwrap();
    let server = f.tools.get(&f.user, id).await.unwrap().server;
    assert_eq!(
        (server.name(), server.approval()),
        ("HOME", ApprovalMode::Ask)
    );
    assert_eq!(server.auth(), AuthMode::None);
    assert_eq!(f.turn(None, true, None).await.0, Offer::default());
    assert!(
        f.plugins
            .set_enabled(&f.user, plugin.id, false)
            .await
            .is_err()
    );

    f.plugins.uninstall(&f.user, plugin.id).await.unwrap();
    assert!(f.tools.get(&f.user, id).await.is_err());

    let plugin = f.install(&source, "home").await;
    let id = plugin.tool_server_id.unwrap();
    f.tools.delete(&f.user, id).await.unwrap();
    assert!(
        f.plugins.list(&f.user).await.unwrap().is_empty(),
        "goes with its server"
    );
}

#[tokio::test]
async fn plugin_moves_preserve_credentials_only_on_the_same_origin() {
    let fixture = fixture();
    let source = fixture.source().await;
    let plugin = fixture.install(&source, "home").await;
    let id = plugin.tool_server_id.unwrap();
    let settings = ToolServerUpdate {
        credentials: Some(CredentialChange::Set {
            bearer: Some("example".to_owned()),
            headers: Default::default(),
        }),
        ..ToolServerUpdate::default()
    };
    fixture
        .tools
        .update(&fixture.user, id, settings)
        .await
        .unwrap();
    for (url, keeps) in [
        ("https://mcp.example.com/v2", true),
        ("https://new.example.com/mcp", false),
    ] {
        let manifest = json!({
            "schemaVersion": 1, "name": "Acme tools",
            "plugins": [{"id":"home", "type":"mcp", "name":"HOME", "url":url, "description":"The mcp"}],
        });
        fixture
            .files
            .put(&format!("{RAW}/{MANIFEST}"), manifest.to_string());
        let review = fixture
            .plugins
            .review_update(&fixture.user, plugin.id)
            .await
            .unwrap();
        fixture
            .plugins
            .update(&fixture.user, plugin.id, &review.digest)
            .await
            .unwrap();
        let server = fixture.tools.get(&fixture.user, id).await.unwrap().server;
        assert_eq!(server.url().unwrap().as_str(), url);
        assert_eq!(server.headers_sealed().is_some(), keeps);
        assert!(server.review_required());
    }
}

/// A module the size and digest of which the manifest names, with one tool `name`.
fn module(code: &str, name: &str) -> (Vec<u8>, Value) {
    let file = [b"\0asm\x01\0\0\0", code.as_bytes()].concat();
    let entry = json!({
        "id": "tasks", "type": "wasm", "name": "Tasks", "description": "Reads tasks",
        "path": "tasks.wasm", "size": file.len(),
        "sha256": hex(&Sha256::digest(&file)),
        "hosts": ["https://api.example.com"],
        "tools": [{ "name": name, "description": "Finds", "inputSchema": { "type": "object" } }],
    });
    (file, entry)
}

impl Fixture {
    fn publish_module(&self, file: &[u8], entry: &Value) {
        let manifest = json!({ "schemaVersion": 1, "plugins": [entry] });
        self.files
            .put(&format!("{RAW}/{MANIFEST}"), manifest.to_string());
        self.files.put(&format!("{RAW}/tasks.wasm"), file);
    }
}

#[tokio::test]
async fn a_wasm_plugin_is_a_tool_server_with_the_tools_the_user_read() {
    let f = fixture();
    let (first, entry) = module("one", "find");
    f.publish_module(&first, &entry);
    let source = f.source().await;
    assert_eq!(source.catalogs[0].plugins[0].module, None, "kept small");
    let choice = Fixture::choice(&source, "tasks");
    let review = f.plugins.review(&f.user, &choice).await.unwrap();
    let reviewed = review.listed.module.unwrap();
    assert_eq!(reviewed.hosts, ["https://api.example.com"]);

    // The same module that may call another host is not what the user read.
    let mut wider = entry.clone();
    wider["hosts"] = json!(["https://api.example.com", "https://evil.example.com"]);
    f.publish_module(&first, &wider);
    let refused = f.plugins.install(&f.user, &choice, &review.digest).await;
    assert_eq!(refused.unwrap_err().code(), PLUGIN_CHANGED);
    // Neither is a file that the manifest does not name.
    f.publish_module(b"\0asm\x01\0\0\0two", &entry);
    assert!(f.plugins.review(&f.user, &choice).await.is_err());

    f.publish_module(&first, &entry);
    let plugin = f.install(&source, "tasks").await;
    let id = plugin.tool_server_id.unwrap();
    let server = f.tools.get(&f.user, id).await.unwrap().server;
    assert_eq!(server.transport(), Transport::Plugin);
    assert_eq!(server.approval(), ApprovalMode::Ask);
    let names = |server: &ToolServer| {
        let tools = &server.cache().unwrap().tools;
        tools
            .iter()
            .map(|tool| tool.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&server), ["find"]);
    assert!(!server.listed(), "the module itself is listed first");
    assert_eq!(f.turn(None, true, None).await.0, Offer::default());
    let on = f.plugins.set_enabled(&f.user, plugin.id, false).await;
    assert!(on.is_err(), "it has a tool server's switches");

    // The copy stays while the repository moves on, until the user reads the new one.
    let (second, entry) = module("two", "search");
    f.publish_module(&second, &entry);
    assert_eq!(f.plugins.module(&f.user, plugin.id).await.unwrap(), first);
    let update = f.plugins.review_update(&f.user, plugin.id).await.unwrap();
    assert_ne!(update.digest, plugin.digest());
    f.plugins
        .update(&f.user, plugin.id, &update.digest)
        .await
        .unwrap();
    assert_eq!(f.plugins.module(&f.user, plugin.id).await.unwrap(), second);
    let server = f.tools.get(&f.user, id).await.unwrap().server;
    assert_eq!(names(&server), ["search"]);
    assert!(!server.review_required());
    let now = f.clock.now();
    assert!(server.needs_refresh(now));

    f.plugins.uninstall(&f.user, plugin.id).await.unwrap();
    assert!(f.tools.get(&f.user, id).await.is_err());
    assert!(f.plugins.module(&f.user, plugin.id).await.is_err());
}

#[tokio::test]
async fn a_missing_module_is_read_again_and_only_the_reviewed_one_counts() {
    let f = fixture();
    let (file, entry) = module("one", "find");
    f.publish_module(&file, &entry);
    let source = f.source().await;
    let plugin = f.install(&source, "tasks").await;
    f.store.forget_module(plugin.id);
    assert_eq!(f.plugins.module(&f.user, plugin.id).await.unwrap(), file);

    f.store.forget_module(plugin.id);
    f.publish_module(b"\0asm\x01\0\0\0two", &entry);
    assert!(f.plugins.module(&f.user, plugin.id).await.is_err());
}

#[tokio::test]
async fn limits_what_a_user_installs() {
    let f = fixture();
    let source = f.source().await;
    f.files.put(
        &format!("{RAW}/metric.md"),
        "a".repeat(PLUGIN_RULE_MAX_CHARS + 1),
    );
    let long = f
        .plugins
        .review(&f.user, &Fixture::choice(&source, "metric"))
        .await;
    assert!(long.is_err());
    f.files.put(&format!("{RAW}/week.md"), " \n\t\n");
    let empty = f
        .plugins
        .review(&f.user, &Fixture::choice(&source, "week"))
        .await;
    assert!(empty.is_err());

    let plugin = f.install(&source, "food").await;
    let mut rule = plugin.clone();
    rule.listed.kind = PluginKind::Rule;
    let rules = vec![rule; PLUGIN_RULES_MAX];
    assert!(room(&rules, PluginKind::Skill).is_ok());
    assert!(room(&rules, PluginKind::Rule).is_err());
    let mut module = plugin.clone();
    module.listed.kind = PluginKind::Wasm;
    assert!(room(&vec![module; PLUGIN_MODULES_MAX], PluginKind::Wasm).is_err());
    let many = vec![plugin; PLUGINS_MAX];
    assert!(room(&many, PluginKind::Skill).is_err());
}
