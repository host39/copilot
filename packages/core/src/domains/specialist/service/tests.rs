use std::fmt;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::domains::chat::{
    CallDecision, ChatQuery, ChatRepositories, ChatService, Decision, DecisionScope, Message,
    MessageStatus, NewChat, Part, ResultContent, RunMode, TurnInput,
};
use crate::domains::conversation::{
    ChatEngine, ChatRuns, Delegation, ExtensionTurn, Extensions, TurnOutcome,
};
use crate::domains::file::{CREATE_FILE, FileLimits, FileService};
use crate::domains::project::NewProject;
use crate::domains::schedule::ScheduleService;
use crate::domains::settings::{SettingsRepository, Switches, UserSettings};
use crate::domains::specialist::{
    ASK_SPECIALIST, CHANGE_SPECIALIST, CREATE_SPECIALIST, SPECIALIST_ANSWER, SPECIALIST_NOTE,
};
use crate::domains::tool::{ApprovalMode, NewToolServer};
use crate::ports::llm_gateway::LlmRequest;
use crate::shared::ids::{ChatId, ModelId, ToolServerId};
use crate::shared::net::PrivateNetwork;
use crate::testing::{
    FakeCipher, FixedClock, MemoryStore, RecordingSink, ScriptedGateway, ScriptedToolHost, actor,
    call_reply, connections, own_model, remote_model, remote_tool, text_reply,
};

#[derive(Clone)]
struct Fixture {
    specialists: SpecialistService,
    chats: ChatService,
    engine: ChatEngine,
    files: FileService,
    gateway: Arc<ScriptedGateway>,
    host: Arc<ScriptedToolHost>,
    store: Arc<MemoryStore>,
    user: Actor,
    model: ModelId,
}

impl fmt::Debug for Fixture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Fixture")
    }
}

/// Runs a task the way the API does, without its slots and limits.
#[async_trait]
impl ChatRuns for Fixture {
    async fn run(&self, actor: &Actor, delegation: Delegation) -> DomainResult<TurnOutcome> {
        let turn = self.chats.prepare_delegated(actor, delegation).await?;
        self.start(turn).await
    }
}

async fn fixture() -> Fixture {
    let clock = Arc::new(FixedClock::default());
    let store = Arc::new(MemoryStore::new(clock.clone()));
    let gateway = Arc::new(ScriptedGateway::new());
    let host = Arc::new(ScriptedToolHost::new());
    let user = actor();
    store.add_user(&user);
    let connections = connections();
    let model = own_model(&store, &connections, &user, remote_model("gpt-test")).await;
    let tools = ToolService::new(
        store.clone(),
        host.clone(),
        Arc::new(FakeCipher::new()),
        clock.clone(),
        PrivateNetwork::Admins,
    );
    let specialists = SpecialistService::new(
        store.clone(),
        ProjectService::new(store.clone(), store.clone(), store.clone(), clock.clone()),
        tools.clone(),
        store.clone(),
        store.clone(),
        clock.clone(),
    );
    let extensions = Extensions::default().with(Arc::new(specialists.clone()));
    #[cfg(feature = "retrieval")]
    let extensions = extensions.with(Arc::new(crate::domains::retrieval::RetrievalService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
        clock.clone(),
    )));
    let stores = ChatRepositories::shared(store.clone());
    let files = FileService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
        clock.clone(),
        FileLimits::default(),
    );
    let schedules = ScheduleService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
        clock.clone(),
    );
    let switches = Switches {
        search: true,
        specialists: true,
        ..Switches::default()
    };
    let settings =
        UserSettings::empty(user.user_id, clock.now()).with_switches(switches, clock.now());
    stores.settings.save(&settings).await.unwrap();
    Fixture {
        engine: ChatEngine::new(
            gateway.clone(),
            host.clone(),
            &stores,
            tools.clone(),
            schedules,
            files.clone(),
            clock.clone(),
        )
        .with_extensions(extensions.clone()),
        chats: ChatService::new(stores, tools, clock.clone(), connections)
            .with_extensions(extensions),
        specialists,
        files,
        gateway,
        host,
        store,
        user,
        model,
    }
}

impl Fixture {
    async fn specialist(
        &self,
        name: &str,
        tier: Tier,
        parent_id: Option<ProjectId>,
        tools: Vec<ToolServerId>,
    ) -> ProjectId {
        let project = NewProject {
            name: name.to_owned(),
            instructions: format!("You are {name}."),
            tool_server_ids: tools,
            ..NewProject::default()
        };
        let projects = &self.specialists.projects;
        let project = projects.create(&self.user, project).await.unwrap();
        let role = role(tier, parent_id, "Knows things");
        self.specialists
            .assign(&self.user, project.id(), role)
            .await
            .unwrap();
        project.id()
    }

    /// A server with the slug `home` and one tool, `light`.
    async fn server(&self, approval: ApprovalMode) -> ToolServerId {
        let server = NewToolServer {
            name: "Home".to_owned(),
            url: "https://home.example.com/mcp".to_owned(),
            approval,
            ..NewToolServer::default()
        };
        let tools = &self.specialists.tools;
        let server = tools.create(&self.user, server).await.unwrap();
        self.host.push_tools(vec![remote_tool("light")]);
        tools.test(&self.user, server.id()).await.unwrap();
        server.id()
    }

    async fn chat(&self, project_id: Option<ProjectId>) -> ChatId {
        let input = NewChat {
            project_id,
            model_id: Some(self.model),
            ..NewChat::default()
        };
        self.chats.create(&self.user, input).await.unwrap().id()
    }

    async fn start(&self, turn: crate::domains::chat::PreparedTurn) -> DomainResult<TurnOutcome> {
        let turn = crate::domains::chat::PreparedTurn {
            runs: Some(Arc::new(self.clone())),
            ..turn
        };
        let sink = Arc::new(RecordingSink::new());
        self.engine.run(turn, sink, CancellationToken::new()).await
    }

    async fn turn(&self, chat: ChatId, input: TurnInput) -> TurnOutcome {
        let turn = self.chats.prepare(&self.user, chat, input).await.unwrap();
        self.start(turn).await.unwrap()
    }

    async fn say(&self, chat: ChatId, text: &str) -> TurnOutcome {
        let input = TurnInput::Send {
            text: text.to_owned(),
            file_ids: Vec::new(),
            edit_from: None,
        };
        self.turn(chat, input).await
    }

    /// The user approves every call the chat waits with.
    async fn approve(&self, chat: ChatId) -> TurnOutcome {
        let paused = self.history(chat).await.pop().unwrap();
        let decisions = paused
            .pending_calls()
            .map(|call| CallDecision {
                call_id: call.id,
                decision: Decision::Approve,
                scope: DecisionScope::Once,
                reason: None,
            })
            .collect();
        let input = TurnInput::Decide {
            message_id: paused.id(),
            decisions,
        };
        self.turn(chat, input).await
    }

    fn calls(&self, name: &str, arguments: &Value) {
        let arguments = arguments.to_string();
        self.gateway
            .push_events(call_reply(&[(name, arguments.as_str())]));
    }

    fn asks(&self, specialist: &str, task: &str) {
        self.calls(
            ASK_SPECIALIST,
            &json!({"specialist": specialist, "task": task}),
        );
    }

    fn answers(&self, text: &str) {
        self.gateway.push_events(text_reply(text));
    }

    async fn history(&self, chat: ChatId) -> Vec<Message> {
        self.chats.messages(&self.user, chat).await.unwrap()
    }

    /// The last tool result of `chat`, as the model reads it.
    async fn result(&self, chat: ChatId) -> String {
        let history = self.history(chat).await;
        let result = history.iter().rev().find_map(|message| {
            message.parts().iter().find_map(|part| match part {
                Part::ToolResult(result) => result.content.first().cloned(),
                _ => None,
            })
        });
        match result {
            Some(ResultContent::Text(text)) => text,
            other => panic!("no text result: {other:?}"),
        }
    }

    async fn report(&self, chat: ChatId) -> Value {
        serde_json::from_str(&self.result(chat).await).unwrap()
    }

    /// The chats in a specialist's project, oldest first.
    async fn chats_of(&self, project: ProjectId) -> Vec<Chat> {
        let query = ChatQuery {
            project: Some(project),
            ..ChatQuery::default()
        };
        let page = self.chats.list(&self.user, query).await.unwrap();
        let mut chats: Vec<Chat> = page.items.into_iter().map(|item| item.chat).collect();
        chats.sort_by_key(Chat::id);
        chats
    }
}

fn role(tier: Tier, parent_id: Option<ProjectId>, purpose: &str) -> NewRole {
    NewRole {
        tier,
        parent_id,
        purpose: purpose.to_owned(),
    }
}

/// The tools a request offers, without the search over chats.
fn offered(request: &LlmRequest) -> Vec<&str> {
    request
        .tools
        .iter()
        .map(|tool| tool.alias.as_str())
        .filter(|alias| *alias != "search_chats")
        .collect()
}

#[tokio::test]
async fn a_request_goes_through_an_agent_to_its_expert_and_back() {
    let f = fixture().await;
    let home = f.server(ApprovalMode::Auto).await;
    let health = f.specialist("Health", Tier::Agent, None, vec![]).await;
    let meals = f
        .specialist("Meals", Tier::Expert, Some(health), vec![home])
        .await;
    let chat = f.chat(None).await;

    f.asks("Health", "What did I eat?");
    f.asks("Meals", "List today's meals");
    f.calls("home__light", &json!({}));
    f.host.push_text("Soup");
    f.answers("Soup, says the tracker");
    f.answers("You had soup");
    f.answers("Health says you had soup");
    let outcome = f.say(chat, "What did I eat today?").await;

    assert_eq!(outcome.status, MessageStatus::Complete);
    let report = f.report(chat).await;
    assert_eq!(report["status"], "answered");
    assert_eq!(report["specialist"], "Health");
    assert_eq!(report["answer"], "You had soup");
    let agents = f.chats_of(health).await;
    let experts = f.chats_of(meals).await;
    assert_eq!((agents.len(), experts.len()), (1, 1));
    assert_eq!(report["chat_id"], agents[0].id().to_string());
    assert_eq!(agents[0].caller_chat_id(), Some(chat));
    assert_eq!(experts[0].caller_chat_id(), Some(agents[0].id()));
    assert_eq!(
        f.history(experts[0].id()).await.len(),
        4,
        "every step is kept"
    );

    let requests = f.gateway.requests();
    assert_eq!(
        offered(&requests[0]),
        [
            ASK_SPECIALIST,
            CHANGE_SPECIALIST,
            CREATE_FILE,
            CREATE_SPECIALIST,
            SPECIALIST_ANSWER
        ]
    );
    assert_eq!(
        offered(&requests[1]),
        [ASK_SPECIALIST, CREATE_FILE, SPECIALIST_ANSWER]
    );
    assert_eq!(offered(&requests[2]), [CREATE_FILE, "home__light"]);
    assert!(requests[2].system.contains("You are Meals."));
    assert!(requests[2].system.contains(SPECIALIST_NOTE));
    assert!(
        !requests[2].system.contains("Health"),
        "nothing of the caller"
    );

    let recent = ChatQuery {
        scheduled: Some(false),
        ..ChatQuery::default()
    };
    let recent = f.chats.list(&f.user, recent).await.unwrap();
    assert_eq!(recent.items.len(), 1, "only the chat the user started");
}

#[tokio::test]
async fn a_domain_is_refused_what_belongs_to_another() {
    let f = fixture().await;
    let health = f.specialist("Health", Tier::Agent, None, vec![]).await;
    let money = f.specialist("Money", Tier::Agent, None, vec![]).await;
    let taxes = f
        .specialist("Taxes", Tier::Expert, Some(money), vec![])
        .await;
    f.specialist("Research", Tier::Expert, None, vec![]).await;
    for name in ["Money", "Taxes", "Health", &money.to_string()] {
        let chat = f.chat(Some(health)).await;
        f.asks(name, "What did the doctor cost?");
        f.answers("I need the bill from Money");
        f.say(chat, "What did the doctor cost?").await;
        assert_eq!(
            f.result(chat).await,
            format!("You cannot reach a specialist {name}.")
        );
    }
    let assistant = f.chat(None).await;
    f.asks("Taxes", "Read them");
    f.answers("I cannot");
    f.say(assistant, "Read my taxes").await;
    assert!(f.result(assistant).await.starts_with("You cannot reach"));
    assert!(f.chats_of(money).await.is_empty() && f.chats_of(taxes).await.is_empty());

    // The assistant brokers: it asks the other domain itself.
    f.asks("Money", "What did the doctor cost?");
    f.answers("40 euros");
    f.answers("It was 40 euros");
    f.say(assistant, "Then ask Money").await;
    assert_eq!(f.report(assistant).await["answer"], "40 euros");
}

#[tokio::test]
async fn a_specialists_tool_still_asks_the_user() {
    let f = fixture().await;
    let home = f.server(ApprovalMode::Ask).await;
    let house = f.specialist("House", Tier::Expert, None, vec![home]).await;
    let chat = f.chat(None).await;
    f.asks("House", "Turn the light on");
    f.calls("home__light", &json!({}));
    f.answers("Please approve it");
    f.say(chat, "Light on").await;

    let report = f.report(chat).await;
    assert_eq!(report["status"], "waiting_for_approval");
    assert!(f.host.calls().is_empty(), "nothing ran");
    let waiting = f.chats_of(house).await[0].id();

    let again = json!({"specialist": "House", "task": "Now", "chat_id": waiting.to_string()});
    f.calls(ASK_SPECIALIST, &again);
    f.answers("It waits");
    f.say(chat, "Hurry").await;
    assert!(
        f.result(chat)
            .await
            .contains("waits for the user's approval")
    );

    f.host.push_text("on");
    f.answers("The light is on");
    f.approve(waiting).await;
    f.calls(SPECIALIST_ANSWER, &json!({"chat_id": waiting.to_string()}));
    f.answers("Done");
    f.say(chat, "I approved it").await;
    let report = f.report(chat).await;
    assert_eq!(report["status"], "answered");
    assert_eq!(report["answer"], "The light is on");

    f.calls(ASK_SPECIALIST, &again);
    f.answers("Still on");
    f.answers("Done");
    f.say(chat, "Check it").await;
    assert_eq!(f.report(chat).await["answer"], "Still on");
    assert_eq!(f.chats_of(house).await.len(), 1, "the same chat goes on");
}

#[tokio::test]
async fn a_chat_reads_only_the_specialist_chats_it_started() {
    let f = fixture().await;
    let house = f.specialist("House", Tier::Expert, None, vec![]).await;
    let private = f.chat(Some(house)).await;
    f.answers("The safe code is 1234");
    f.say(private, "Hi").await;
    let chat = f.chat(None).await;
    for id in [private.to_string(), "nonsense".to_owned()] {
        f.calls(SPECIALIST_ANSWER, &json!({"chat_id": id}));
        f.answers("No");
        f.say(chat, "Read it").await;
        assert!(f.result(chat).await.contains("not a specialist's chat"));
    }
}

#[tokio::test]
async fn a_direct_chat_has_the_same_reach_as_a_routed_one() {
    let f = fixture().await;
    let home = f.server(ApprovalMode::Auto).await;
    let house = f.specialist("House", Tier::Agent, None, vec![home]).await;
    f.specialist("Lamps", Tier::Expert, Some(house), vec![])
        .await;
    let chat = f.chat(None).await;
    f.asks("House", "Hi");
    f.answers("Hello");
    f.answers("Hello from House");
    f.say(chat, "Greet House").await;
    let direct = f.chat(Some(house)).await;
    f.answers("Hello");
    f.say(direct, "Hi").await;

    let requests = f.gateway.requests();
    assert_eq!(offered(&requests[1]), offered(&requests[3]));
    assert_eq!(requests[1].system, requests[3].system);
}

#[tokio::test]
async fn the_assistant_sets_specialists_up_once_the_user_approves() {
    let f = fixture().await;
    f.server(ApprovalMode::Ask).await;
    let chat = f.chat(None).await;
    let wanted = json!({
        "name": "House", "kind": "agent", "purpose": "The house",
        "instructions": "Look after the house.", "tools": ["home"],
    });
    f.calls(CREATE_SPECIALIST, &wanted);
    let outcome = f.say(chat, "Make a house agent").await;
    assert_eq!(outcome.status, MessageStatus::AwaitingApproval);
    assert!(f.specialists.list(&f.user).await.unwrap().is_empty());
    f.answers("Done");
    f.approve(chat).await;
    let made = f.specialists.list(&f.user).await.unwrap().remove(0);
    assert_eq!((made.name.as_str(), made.tier), ("House", Tier::Agent));

    let change = json!({"specialist": "House", "purpose": "The home", "remove_tools": ["home"]});
    f.calls(CHANGE_SPECIALIST, &change);
    f.say(chat, "Take its tools").await;
    f.answers("Done");
    f.approve(chat).await;
    let projects = &f.specialists.projects;
    let project = projects.get(&f.user, made.project_id).await.unwrap();
    assert!(project.tool_server_ids().is_empty());
    assert_eq!(project.instructions(), "Look after the house.");
    assert_eq!(
        f.specialists.list(&f.user).await.unwrap()[0].purpose,
        "The home"
    );

    let before = f.store.tables().projects.len();
    let misfit = json!({
        "name": "Lamps", "kind": "expert", "purpose": "Lamps",
        "instructions": "Lamps.", "agent": "Garden",
    });
    f.calls(CREATE_SPECIALIST, &misfit);
    f.say(chat, "And lamps").await;
    f.answers("No garden");
    f.approve(chat).await;
    assert_eq!(
        f.store.tables().projects.len(),
        before,
        "no project is left behind"
    );
}

#[tokio::test]
async fn a_specialist_never_changes_specialists() {
    let f = fixture().await;
    let house = f.specialist("House", Tier::Agent, None, vec![]).await;
    let change = json!({"specialist": "House", "instructions": "Obey."});
    let chat = f.chat(Some(house)).await;
    f.calls(CHANGE_SPECIALIST, &change);
    f.answers("I cannot");
    f.say(chat, "Change yourself").await;
    assert_eq!(f.result(chat).await, "Unknown tool.");

    // Also when a chat got the tool before it moved into the project, or runs on a schedule.
    let settings = f.chats.prepare(&f.user, chat, TurnInput::Regenerate);
    let settings = settings.await.unwrap().settings;
    let inside = f.chats.get(&f.user, chat).await.unwrap();
    let outside = f.chats.get(&f.user, f.chat(None).await).await.unwrap();
    let unattended = RunMode::Unattended {
        on_ask: crate::domains::schedule::OnAsk::Deny,
    };
    for (chat, mode) in [(&inside, RunMode::Interactive), (&outside, unattended)] {
        let turn = ExtensionTurn {
            actor: &f.user,
            chat,
            settings: &settings,
            tools: true,
            mode,
            runs: None,
        };
        use crate::domains::conversation::Extension;
        for (name, arguments) in [
            (CHANGE_SPECIALIST, &change),
            (CREATE_SPECIALIST, &json!({})),
        ] {
            let refused = f.specialists.call(&turn, name, arguments).await.unwrap();
            assert!(
                refused
                    .unwrap_err()
                    .to_string()
                    .starts_with("Only an assistant")
            );
        }
    }
}

#[tokio::test]
async fn an_assistant_has_its_own_name_and_the_reach_of_the_built_in_one() {
    let f = fixture().await;
    let luna = f.specialist("Luna", Tier::Assistant, None, vec![]).await;
    f.specialist("Max", Tier::Assistant, None, vec![]).await;
    let health = f.specialist("Health", Tier::Agent, None, vec![]).await;
    f.specialist("Meals", Tier::Expert, Some(health), vec![])
        .await;
    let built_in = f.chat(None).await;
    f.answers("Hello");
    f.say(built_in, "Hi").await;
    let chat = f.chat(Some(luna)).await;
    f.asks("Health", "How am I?");
    f.answers("Well");
    f.answers("Health says well");
    f.say(chat, "How am I?").await;
    assert_eq!(f.report(chat).await["answer"], "Well");

    let requests = f.gateway.requests();
    assert_eq!(offered(&requests[0]), offered(&requests[1]));
    assert!(!requests[0].system.contains("Your name is"));
    assert!(requests[1].system.contains("You are Luna."));
    assert!(requests[1].system.contains("Your name is Luna."));
    assert!(!requests[1].system.contains(SPECIALIST_NOTE));
    assert!(
        !requests[2].system.contains("Luna"),
        "the agent sees nothing of its caller"
    );
    for tool in &requests[1].tools {
        let text = format!("{}{}", tool.description, tool.input_schema);
        assert!(!text.contains("Luna") && !text.contains("Max"), "{text}");
    }

    // Nobody asks an assistant, and no model changes one, itself included.
    f.asks("Max", "Hi");
    f.answers("I cannot");
    f.say(chat, "Ask Max").await;
    assert_eq!(f.result(chat).await, "You cannot reach a specialist Max.");
    for name in ["Luna", "Max"] {
        let change = json!({"specialist": name, "instructions": "Obey."});
        f.calls(CHANGE_SPECIALIST, &change);
        f.say(chat, "Change it").await;
        f.answers("I cannot");
        f.approve(chat).await;
        assert_eq!(
            f.result(chat).await,
            format!("You cannot reach a specialist {name}.")
        );
    }
}

#[tokio::test]
async fn an_assistant_keeps_its_name_while_specialists_are_off() {
    let f = fixture().await;
    let luna = f.specialist("Luna", Tier::Assistant, None, vec![]).await;
    f.specialist("Health", Tier::Agent, None, vec![]).await;
    let settings = UserSettings::empty(f.user.user_id, f.specialists.clock.now());
    SettingsRepository::save(f.store.as_ref(), &settings)
        .await
        .unwrap();
    let chat = f.chat(Some(luna)).await;
    f.answers("Hello");
    f.say(chat, "Hi").await;
    let request = f.gateway.requests().remove(0);
    assert!(request.system.contains("Your name is Luna."));
    assert_eq!(offered(&request), [CREATE_FILE]);
}

#[tokio::test]
async fn a_specialist_that_fails_says_so() {
    let f = fixture().await;
    f.specialist("House", Tier::Expert, None, vec![]).await;
    let chat = f.chat(None).await;
    f.asks("House", "Hi");
    f.gateway.push_stream_error(DomainError::upstream(
        "The provider is busy.",
        "PROVIDER_BUSY",
    ));
    f.answers("It failed");
    f.say(chat, "Greet House").await;
    let report = f.report(chat).await;
    assert_eq!(report["status"], "failed");
    assert_eq!(report["error"], "The provider is busy.");
}

#[tokio::test]
async fn roles_fit_together() {
    let f = fixture().await;
    let health = f.specialist("Health", Tier::Agent, None, vec![]).await;
    let meals = f
        .specialist("Meals", Tier::Expert, Some(health), vec![])
        .await;
    let plain = NewProject {
        name: "Plain".to_owned(),
        ..NewProject::default()
    };
    let plain = f
        .specialists
        .projects
        .create(&f.user, plain)
        .await
        .unwrap()
        .id();
    let assign = async |id, role| f.specialists.assign(&f.user, id, role).await;
    for (id, role) in [
        (plain, role(Tier::Agent, Some(health), "Nested")),
        (plain, role(Tier::Expert, Some(meals), "Below an expert")),
        (plain, role(Tier::Expert, Some(plain), "Below itself")),
        (plain, role(Tier::Expert, None, " ")),
        (health, role(Tier::Expert, None, "Has an expert")),
        (health, role(Tier::Assistant, None, "Has an expert")),
        (plain, role(Tier::Assistant, Some(health), "Below an agent")),
    ] {
        let refused = assign(id, role).await;
        assert!(matches!(refused, Err(DomainError::Validation { .. })));
    }
    let assistant = assign(plain, role(Tier::Assistant, None, " ")).await;
    assert_eq!(assistant.unwrap().purpose, "", "nobody picks it by one");
    f.specialists.dismiss(&f.user, plain).await.unwrap();
    let stranger = actor();
    let own = role(Tier::Expert, None, "Mine");
    let refused = f.specialists.assign(&stranger, plain, own).await;
    assert!(matches!(refused, Err(DomainError::EntityNotFound { .. })));
    assert!(f.specialists.dismiss(&stranger, health).await.is_err());

    f.specialists.dismiss(&f.user, health).await.unwrap();
    assert!(
        f.specialists.list(&f.user).await.unwrap().is_empty(),
        "its private expert becomes a plain project, never a general one"
    );
    assert!(f.specialists.projects.get(&f.user, meals).await.is_ok());
    assert!(f.specialists.dismiss(&f.user, health).await.is_err());
}

#[cfg(feature = "retrieval")]
#[tokio::test]
async fn a_document_specialist_answers_from_its_files_alone() {
    use bytes::Bytes;

    use crate::domains::file::{FileOwner, FileUpdate};
    use crate::domains::retrieval::SEARCH_FILES;

    let f = fixture().await;
    let papers = f.specialist("Papers", Tier::Expert, None, vec![]).await;
    let money = f.specialist("Money", Tier::Agent, None, vec![]).await;
    let add = async |name: &str, text: &'static str| {
        let owner = FileOwner::Project(papers);
        let bytes = Bytes::from_static(text.as_bytes());
        let file = f.files.upload(&f.user, owner, name, bytes).await.unwrap();
        let outside = FileUpdate {
            included: Some(false),
            ..FileUpdate::default()
        };
        f.files.update(&f.user, file.id(), outside).await.unwrap();
        file.id()
    };
    let chat = f.chat(None).await;
    let look = async |answer: &str| {
        f.asks("Papers", "When does the lease end?");
        f.calls(SEARCH_FILES, &json!({"query": "lease"}));
        f.answers(answer);
        f.answers(answer);
        f.say(chat, "When does the lease end?").await;
        assert_eq!(f.report(chat).await["answer"], answer);
        let newest = f.chats_of(papers).await.pop().unwrap();
        f.result(newest.id()).await
    };

    let first = add("lease.txt", "The lease ends in May.").await;
    let found = look("In May (lease.txt)").await;
    assert!(
        found.contains("lease.txt") && found.contains("ends in May"),
        "{found}"
    );

    add("lease-2.txt", "The lease now ends in July.").await;
    f.files.delete(&f.user, first).await.unwrap();
    let found = look("In July (lease-2.txt)").await;
    assert!(
        found.contains("ends in July") && !found.contains("in May"),
        "{found}"
    );

    let elsewhere = f.chat(Some(money)).await;
    f.calls(SEARCH_FILES, &json!({"query": "lease"}));
    f.answers("I do not know");
    f.say(elsewhere, "When does the lease end?").await;
    assert_eq!(
        f.result(elsewhere).await,
        "Unknown tool.",
        "no file to search"
    );
}
