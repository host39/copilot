//! Contract conformance, Rust side: writes sample JSON for every contract type on the wire to
//! `packages/contracts/test/fixtures/`, where `test/fixtures.test.ts` parses each sample with its
//! Zod schema.
//!
//! - `types/<Type>.json`: an array of samples of one generated type. Enums list every value,
//!   tagged unions every variant, and structs a sample with every optional field set (plus a
//!   minimal one where fields are optional or nullable).
//! - `bodies/<name>.json`: samples of the success body that `ts/index.ts` names
//!   `<name>BodySchema` (the envelope around a response DTO).
//!
//! Every sample must read back in Rust to the value that wrote it. `cargo test` (and
//! `make contracts`) rewrites the files and removes stale ones; CI fails when the committed files
//! differ from what this test writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use copilot_contracts::{
    Access, AnswerDetails, AnswerSource, AnswerTotals, AppEncryption, AppEncryptionState,
    AppStatus, Approval, ApprovalMode, ApprovedTool, Audience, AuthMode, BackgroundModels,
    BackgroundModelsResponse, BuiltinTool, CallDecision, Capabilities, CapabilitiesResponse,
    Capability, Capacity, CapacityLevel, ChatAccess, ChatAccessMode, ChatListQuery,
    ChatMemoryRequest, ChatMemoryResponse, ChatResponse, ChatStreamEvent, ChatSummaryResponse,
    ConnectRequest, ConnectionRequest, ConnectionResponse, CreateChatRequest, CreateMemoryRequest,
    CreateProjectRequest, CreateScheduleRequest, CreateToolServerRequest, CreatedBy,
    CredentialMode, Credentials, Decision, DecisionScope, DecisionsRequest, DetailsResponse,
    DeviceEvent, DeviceLinkQuery, DeviceReply, DeviceStatus, DeviceStop, DocumentFailure,
    DocumentReading, EmbeddingResponse, EncryptionPhase, EncryptionStatus, ErrorResponse, Features,
    FileResponse, FinishReason, ForkChatRequest, FullChat, HealthResponse, HistorySummaryResponse,
    InstallPluginRequest, KeyState, ListResponse, LitellmRouting, MemoryLevel, MemoryListQuery,
    MemoryResponse, MemorySource, MessagePartDto, MessageResponse, MessageStatus, ModelChoice,
    ModelGrant, ModelResponse, MoveFileRequest, NewKeyRequest, NewPluginSourceRequest,
    NoteListQuery, NoteResponse, OAuthClientInput, OAuthConfirmRequest, OAuthStartRequest,
    OAuthStartResponse, OAuthStatus, OnAsk, OnMissed, PageResponse, PartKind, PassageResponse,
    PluginCatalog, PluginListing, PluginModule, PluginRef, PluginResponse, PluginReviewResponse,
    PluginSecret, PluginSourceKind, PluginSourceResponse, PluginSummary, PluginType, Preset,
    ProjectDetailsResponse, ProjectListQuery, ProjectPluginRequest, ProjectPluginResponse,
    ProjectResponse, ProviderAccessRequest, ProviderAccessResponse, ProviderApi, ProviderKind,
    ProviderModel, ProviderResponse, ProviderStatus, ReadyResponse, ReasoningLevel,
    RecoveryKeyResponse, Refusal, ResultContent, RetentionPreviewResponse, RetentionResponse,
    RetentionRules, RetentionRun, ReviewPluginRequest, Role, RunStatus, ScannedPages,
    ScheduleListQuery, SchedulePreviewRequest, SchedulePreviewResponse, ScheduleResponse,
    ScheduleReview, ScheduleRunResponse, SearchHitResponse, SearchModelChoice, SearchQuery,
    SendMessageRequest, ServerTool, SettingsResponse, SharedTool, SharedToolServerResponse,
    SignInState, SpecialistRequest, SpecialistResponse, SpecialistTier, StatisticsLine,
    StatisticsQuery, StatisticsResponse, StdioInput, StdioPatch, StdioProgram, StreamQuery,
    ToolCallTotals, ToolChanges, ToolMode, ToolOverride, ToolServerAccessRequest,
    ToolServerAccessResponse, ToolServerResponse, ToolServerSharing, ToolStatus, ToolTestResponse,
    Transport, UnlockRequest, UnlockWay, UnlockWayKind, UpdateChatRequest, UpdateFileRequest,
    UpdateMemoryRequest, UpdateNoteRequest, UpdatePluginRequest, UpdatePluginSourceRequest,
    UpdateProjectRequest, UpdateScheduleRequest, UpdateSettingsRequest, UpdateToolServerRequest,
    UpgradePluginRequest, Usage, UserAccessRequest, UserAccessResponse, UserEvent,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

/// Writes the fixture files and remembers them, so stale ones can be removed afterwards.
struct Fixtures {
    root: PathBuf,
    written: BTreeSet<PathBuf>,
}

impl Fixtures {
    fn new() -> Self {
        Self {
            root: Path::new(env!("CARGO_MANIFEST_DIR")).join("test/fixtures"),
            written: BTreeSet::new(),
        }
    }

    /// `types/<name>.json`: samples of the generated type `name`.
    fn types<T>(&mut self, name: &str, samples: &[T])
    where
        T: Serialize + DeserializeOwned + PartialEq + Debug,
    {
        self.write("types", name, samples);
    }

    /// `bodies/<name>.json`: samples of the route body `<name>BodySchema`.
    fn bodies<T>(&mut self, name: &str, samples: &[T])
    where
        T: Serialize + DeserializeOwned + PartialEq + Debug,
    {
        self.write("bodies", name, samples);
    }

    fn write<T>(&mut self, folder: &str, name: &str, samples: &[T])
    where
        T: Serialize + DeserializeOwned + PartialEq + Debug,
    {
        assert!(!samples.is_empty(), "{folder}/{name} needs a sample");
        let values: Vec<Value> = samples
            .iter()
            .map(|sample| readback(name, sample))
            .collect();
        let text = serde_json::to_string_pretty(&values).expect("samples serialize") + "\n";
        let path = self.root.join(folder).join(format!("{name}.json"));
        assert!(
            self.written.insert(path.clone()),
            "{folder}/{name} written twice"
        );
        fs::create_dir_all(path.parent().expect("fixture folder")).expect("creates the folder");
        if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            fs::write(&path, text).expect("writes the fixture");
        }
    }

    /// Removes fixture files this run did not write (a type or body that no longer exists).
    fn prune(&self) {
        for folder in ["types", "bodies"] {
            let entries = fs::read_dir(self.root.join(folder)).expect("reads the folder");
            for entry in entries {
                let path = entry.expect("reads an entry").path();
                if !self.written.contains(&path) {
                    fs::remove_file(&path).expect("removes a stale fixture");
                }
            }
        }
    }
}

/// The sample as JSON, after checking that it reads back to the same value.
fn readback<T>(name: &str, sample: &T) -> Value
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let value = serde_json::to_value(sample).expect("sample serializes");
    let back: T = serde_json::from_value(value.clone())
        .unwrap_or_else(|error| panic!("{name} does not read its own JSON: {error}"));
    assert_eq!(&back, sample, "{name} reads back to another value");
    value
}

/// A distinct, valid version 7 UUID per `n` (Zod's `z.uuid()` checks version and variant).
fn id(n: u16) -> Uuid {
    Uuid::from_u128(0x019a_bf6c_2f6e_7a51_8c3e_0000_0000_0000 | u128::from(n))
}

/// A timestamp with microseconds, `minute` minutes after noon UTC on 2026-11-26.
fn at(minute: u32) -> DateTime<Utc> {
    format!("2026-11-26T12:{minute:02}:00.123456Z")
        .parse()
        .expect("valid timestamp")
}

#[test]
fn export_fixtures() {
    let mut fixtures = Fixtures::new();
    shared(&mut fixtures);
    retention(&mut fixtures);
    statistics(&mut fixtures);
    encryption(&mut fixtures);
    app(&mut fixtures);
    memories(&mut fixtures);
    notes(&mut fixtures);
    specialists(&mut fixtures);
    plugins(&mut fixtures);
    chat_access(&mut fixtures);
    providers(&mut fixtures);
    models(&mut fixtures);
    files(&mut fixtures);
    projects(&mut fixtures);
    tool_servers(&mut fixtures);
    schedules(&mut fixtures);
    messages(&mut fixtures);
    chats(&mut fixtures);
    events(&mut fixtures);
    access(&mut fixtures);
    fixtures.prune();
}

fn shared(fixtures: &mut Fixtures) {
    fixtures.types(
        "ReasoningLevel",
        &[
            ReasoningLevel::Off,
            ReasoningLevel::Low,
            ReasoningLevel::Medium,
            ReasoningLevel::High,
        ],
    );
    fixtures.types("BuiltinTool", &[BuiltinTool::Schedules, BuiltinTool::Files]);
    fixtures.types(
        "KeyState",
        &[KeyState::Missing, KeyState::Set, KeyState::Unreadable],
    );
    fixtures.types(
        "HealthResponse",
        &[HealthResponse {
            status: "healthy".to_owned(),
        }],
    );
    fixtures.types(
        "ReadyResponse",
        &[ReadyResponse {
            status: "ready".to_owned(),
            database: "connected".to_owned(),
        }],
    );
    fixtures.types(
        "ErrorResponse",
        &[
            ErrorResponse {
                error: "Name is required.".to_owned(),
                code: Some("VALIDATION_ERROR".to_owned()),
                field: Some("name".to_owned()),
                details: Some(BTreeMap::from([("retryAfterSecs".to_owned(), json!(30))])),
                request_id: Some("c0ffee".to_owned()),
            },
            ErrorResponse::new("Chat not found.", "NOT_FOUND"),
        ],
    );

    let settings = SettingsResponse {
        instructions: "Answer in English.".to_owned(),
        summarize_chats: true,
        memories: true,
        propose_memories: false,
        search: false,
        documents: false,
        specialists: false,
        plugins: false,
        statistics: false,
    };
    fixtures.types("SettingsResponse", std::slice::from_ref(&settings));
    fixtures.types(
        "UpdateSettingsRequest",
        &[
            UpdateSettingsRequest {
                instructions: Some("Be brief.".to_owned()),
                summarize_chats: Some(false),
                memories: Some(true),
                propose_memories: Some(true),
                search: Some(true),
                documents: Some(true),
                specialists: Some(true),
                plugins: Some(true),
                statistics: Some(true),
            },
            UpdateSettingsRequest::default(),
        ],
    );
    fixtures.bodies("settings", &[DetailsResponse { data: settings }]);
}

fn statistics(fixtures: &mut Fixtures) {
    fixtures.types("StatisticsQuery", &[StatisticsQuery { days: 30 }]);
    let all = AnswerTotals {
        answers: 120,
        failed: 3,
        average_ms: Some(4_200),
        slowest_ms: 61_000,
        input_tokens: 900_000,
        output_tokens: 80_000,
        cost: 1.25,
    };
    let unknown = AnswerTotals {
        average_ms: None,
        ..all
    };
    fixtures.types("AnswerTotals", &[all, unknown]);
    let line = |name: Option<&str>, totals| StatisticsLine {
        name: name.map(ToOwned::to_owned),
        totals,
    };
    let models = vec![line(Some("gpt-5-mini"), all)];
    let projects = vec![line(Some("Home Server"), all), line(None, unknown)];
    fixtures.types("StatisticsLine", &projects);
    let tool = ToolCallTotals {
        name: "web__search".to_owned(),
        calls: 40,
        failed: 2,
    };
    fixtures.types("ToolCallTotals", std::slice::from_ref(&tool));
    let chat = FullChat {
        id: id(3),
        title: "Backup Plan".to_owned(),
        tokens: 118_000,
        context_window: 128_000,
    };
    fixtures.types("FullChat", std::slice::from_ref(&chat));
    let response = StatisticsResponse {
        all,
        models,
        projects,
        specialists: vec![line(Some("Researcher"), all)],
        tools: vec![tool],
        full_chats: vec![chat],
    };
    fixtures.types("StatisticsResponse", std::slice::from_ref(&response));
    fixtures.bodies("statistics", &[DetailsResponse { data: response }]);
}

fn retention(fixtures: &mut Fixtures) {
    let off = RetentionRules::default();
    let on = RetentionRules {
        chat_days: Some(365),
        message_days: Some(90),
        limit_mb: Some(2_000),
    };
    fixtures.types("RetentionRules", &[on, off]);
    let run = RetentionRun {
        at: at(2),
        chats: 3,
        messages: 40,
    };
    fixtures.types("RetentionRun", std::slice::from_ref(&run));
    let responses = [
        RetentionResponse {
            rules: on,
            starts_at: Some(at(1)),
            last_run: Some(run),
        },
        RetentionResponse {
            rules: off,
            starts_at: None,
            last_run: None,
        },
    ];
    fixtures.types("RetentionResponse", &responses);
    let bodies = responses.map(|data| DetailsResponse { data });
    fixtures.bodies("retention", &bodies);
    let preview = RetentionPreviewResponse {
        chats: 3,
        messages: 40,
        used_bytes: 120_000_000,
    };
    fixtures.types("RetentionPreviewResponse", std::slice::from_ref(&preview));
    fixtures.bodies("retentionPreview", &[DetailsResponse { data: preview }]);
}

fn memory() -> MemoryResponse {
    MemoryResponse {
        id: id(31),
        project_id: Some(id(8)),
        chat_id: Some(id(20)),
        content: "Vegetarian.".to_owned(),
        source: MemorySource::Model,
        accepted: false,
        enabled: true,
        created_at: at(1),
        updated_at: at(2),
    }
}

fn encryption(fixtures: &mut Fixtures) {
    let on = EncryptionStatus {
        kid: Some("k1".to_owned()),
        phase: Some(EncryptionPhase::Sealed),
        version: 7,
    };
    let off = EncryptionStatus {
        kid: None,
        phase: None,
        version: 0,
    };
    let phases = [
        EncryptionPhase::Sealing,
        EncryptionPhase::Sealed,
        EncryptionPhase::Opening,
        EncryptionPhase::Opened,
    ];
    fixtures.types("EncryptionPhase", &phases);
    fixtures.types("EncryptionStatus", &[on.clone(), off.clone()]);
    let bodies = [on, off].map(|data| DetailsResponse { data });
    fixtures.bodies("encryption", &bodies);
}

fn app(fixtures: &mut Fixtures) {
    let connected = AppStatus {
        server: Some("https://copilot.example.com/".to_owned()),
    };
    fixtures.types(
        "AppStatus",
        &[connected.clone(), AppStatus { server: None }],
    );
    fixtures.bodies("app", &[DetailsResponse { data: connected }]);
    fixtures.types(
        "ConnectRequest",
        &[ConnectRequest {
            server: "https://copilot.example.com".to_owned(),
        }],
    );
    fixtures.types(
        "AppEncryptionState",
        &[
            AppEncryptionState::Off,
            AppEncryptionState::Locked,
            AppEncryptionState::Unproven,
            AppEncryptionState::Loading,
            AppEncryptionState::TurningOn,
            AppEncryptionState::TurningOff,
            AppEncryptionState::On,
        ],
    );
    let kinds = [
        UnlockWayKind::Password,
        UnlockWayKind::Passphrase,
        UnlockWayKind::RecoveryKey,
    ];
    fixtures.types("UnlockWayKind", &kinds);
    let way = UnlockWay {
        id: "w1".to_owned(),
        kind: UnlockWayKind::Password,
        label: "Sign-In Password".to_owned(),
        stale: true,
    };
    fixtures.types("UnlockWay", std::slice::from_ref(&way));
    let off = AppEncryption {
        state: AppEncryptionState::Off,
        elsewhere: false,
        problem: None,
        unsent: 0,
        remembered: false,
        ways: Vec::new(),
    };
    let on = AppEncryption {
        state: AppEncryptionState::On,
        problem: Some("The server cannot be reached.".to_owned()),
        unsent: 3,
        remembered: true,
        ways: vec![way],
        ..off.clone()
    };
    fixtures.types("AppEncryption", &[on.clone(), off.clone()]);
    let bodies = [on, off].map(|data| DetailsResponse { data });
    fixtures.bodies("appEncryption", &bodies);
    let recovery_key = RecoveryKeyResponse {
        recovery_key: "ABCD-EFGH".to_owned(),
    };
    fixtures.types("RecoveryKeyResponse", std::slice::from_ref(&recovery_key));
    fixtures.bodies("recoveryKey", &[DetailsResponse { data: recovery_key }]);
    let key = NewKeyRequest {
        recovery_key: "ABCD-EFGH".to_owned(),
        export_key: None,
        passphrase: None,
    };
    fixtures.types(
        "NewKeyRequest",
        &[
            key.clone(),
            NewKeyRequest {
                export_key: Some("AAAA".to_owned()),
                passphrase: Some("seven blue whales sing".to_owned()),
                ..key
            },
        ],
    );
    let unlock = |kind| UnlockRequest {
        kind,
        secret: "seven blue whales sing".to_owned(),
    };
    fixtures.types("UnlockRequest", &kinds.map(unlock));
    let connection = ConnectionRequest {
        name: "Claude".to_owned(),
        preset: Preset::Anthropic,
        kind: None,
        api: None,
        base_url: None,
        api_key: Some(Some("sk-example".to_owned())),
        headers: BTreeMap::new(),
        models: Vec::new(),
    };
    fixtures.types(
        "ConnectionRequest",
        &[
            connection.clone(),
            ConnectionRequest {
                name: "Proxy".to_owned(),
                preset: Preset::Custom,
                kind: Some(ProviderKind::OpenAi),
                api: Some(ProviderApi::ChatCompletions),
                base_url: Some("https://llm.example.com/v1".to_owned()),
                api_key: None,
                headers: BTreeMap::from([
                    ("X-Team".to_owned(), Some("core".to_owned())),
                    ("X-Kept".to_owned(), None),
                ]),
                models: vec!["small".to_owned()],
            },
            ConnectionRequest {
                api_key: Some(None),
                ..connection
            },
        ],
    );
    let answer = |models| ConnectionResponse {
        provider: provider(),
        models,
    };
    let chosen = vec!["small".to_owned()];
    let answers = [answer(Vec::new()), answer(chosen)];
    fixtures.types("ConnectionResponse", &answers);
    fixtures.bodies("connectionList", &[list(&answers)]);
    let search = SearchModelChoice {
        connection_id: id(1),
        model: "embeddinggemma".to_owned(),
        query_prefix: "task: search result | query: ".to_owned(),
        document_prefix: "title: {title} | text: ".to_owned(),
    };
    let scans = ModelChoice {
        connection_id: id(2),
        model: "gemma4".to_owned(),
    };
    fixtures.types("SearchModelChoice", std::slice::from_ref(&search));
    fixtures.types("ModelChoice", std::slice::from_ref(&scans));
    let both = BackgroundModels {
        search: Some(search),
        scans: Some(scans),
    };
    let models = [BackgroundModels::default(), both.clone()];
    fixtures.types("BackgroundModels", &models);
    let answer = |models, files, error: Option<&str>| BackgroundModelsResponse {
        models,
        files,
        error: error.map(str::to_owned),
    };
    let answers = [
        answer(BackgroundModels::default(), 0, None),
        answer(both, 3, Some("Ollama is not reachable.")),
    ];
    fixtures.types("BackgroundModelsResponse", &answers);
    fixtures.bodies(
        "backgroundModels",
        &answers.map(|data| DetailsResponse { data }),
    );
}

fn notes(fixtures: &mut Fixtures) {
    let written = NoteResponse {
        id: id(61),
        chat_id: id(5),
        chat_title: "Lisbon Trip".to_owned(),
        project_id: Some(id(2)),
        starts_at: at(1),
        ends_at: at(9),
        content: "The hotel is booked from June 3 to June 7.".to_owned(),
        created_at: at(20),
        corrected_at: None,
    };
    let corrected = NoteResponse {
        id: id(62),
        project_id: None,
        corrected_at: Some(at(30)),
        ..written.clone()
    };
    fixtures.types("NoteResponse", &[written.clone(), corrected.clone()]);
    fixtures.types(
        "NoteListQuery",
        &[
            NoteListQuery {
                project_id: Some(id(2)),
                chat_id: Some(id(5)),
                q: Some("hotel".to_owned()),
                cursor: Some(id(61).to_string()),
            },
            NoteListQuery::default(),
        ],
    );
    fixtures.types(
        "UpdateNoteRequest",
        &[UpdateNoteRequest {
            content: "The hotel is booked from June 3 to June 8.".to_owned(),
        }],
    );
    fixtures.bodies(
        "notePage",
        &[PageResponse {
            next: Some(id(61).to_string()),
            items: vec![corrected.clone(), written],
        }],
    );
    fixtures.bodies("note", &[DetailsResponse { data: corrected }]);
}

fn memories(fixtures: &mut Fixtures) {
    let written = MemoryResponse {
        project_id: None,
        chat_id: None,
        source: MemorySource::User,
        accepted: true,
        enabled: false,
        ..memory()
    };
    fixtures.types("MemorySource", &[MemorySource::User, MemorySource::Model]);
    fixtures.types("MemoryLevel", &[MemoryLevel::User]);
    fixtures.types("MemoryResponse", &[memory(), written.clone()]);
    fixtures.types(
        "MemoryListQuery",
        &[
            MemoryListQuery {
                level: Some(MemoryLevel::User),
                accepted: Some(false),
                q: Some("vegetarian".to_owned()),
                project_id: None,
            },
            MemoryListQuery {
                project_id: Some(id(8)),
                ..MemoryListQuery::default()
            },
        ],
    );
    fixtures.types(
        "CreateMemoryRequest",
        &[
            CreateMemoryRequest {
                content: "Vegetarian.".to_owned(),
                project_id: Some(id(8)),
            },
            CreateMemoryRequest {
                content: "Vegetarian.".to_owned(),
                project_id: None,
            },
        ],
    );
    fixtures.types(
        "UpdateMemoryRequest",
        &[
            UpdateMemoryRequest {
                content: Some("Vegan.".to_owned()),
                enabled: Some(false),
                accept: Some(true),
            },
            UpdateMemoryRequest::default(),
        ],
    );
    let applied = [
        ChatMemoryResponse {
            memory: MemoryResponse {
                accepted: true,
                ..memory()
            },
            enabled: false,
        },
        ChatMemoryResponse {
            memory: written.clone(),
            enabled: true,
        },
    ];
    fixtures.types("ChatMemoryResponse", &applied);
    fixtures.types(
        "ChatMemoryRequest",
        &[
            ChatMemoryRequest { enabled: true },
            ChatMemoryRequest { enabled: false },
        ],
    );
    fixtures.bodies(
        "memoryList",
        &[ListResponse {
            total: 2,
            items: vec![memory(), written],
        }],
    );
    fixtures.bodies("memory", &[DetailsResponse { data: memory() }]);
    fixtures.bodies(
        "chatMemoryList",
        &[ListResponse {
            total: 2,
            items: applied.to_vec(),
        }],
    );
}

fn specialists(fixtures: &mut Fixtures) {
    let tiers = [
        SpecialistTier::Assistant,
        SpecialistTier::Agent,
        SpecialistTier::Expert,
    ];
    fixtures.types("SpecialistTier", &tiers);
    let agent = SpecialistResponse {
        project_id: id(4),
        name: "Health".to_owned(),
        tier: SpecialistTier::Agent,
        parent_id: None,
        purpose: "Meals and workouts".to_owned(),
        created_at: at(1),
        updated_at: at(2),
    };
    let expert = SpecialistResponse {
        project_id: id(8),
        name: "Meals".to_owned(),
        tier: SpecialistTier::Expert,
        parent_id: Some(id(4)),
        purpose: "Reads the food log".to_owned(),
        ..agent.clone()
    };
    let assistant = SpecialistResponse {
        project_id: id(9),
        name: "Luna".to_owned(),
        tier: SpecialistTier::Assistant,
        purpose: String::new(),
        ..agent.clone()
    };
    let requests = [&agent, &expert, &assistant].map(|specialist| SpecialistRequest {
        tier: specialist.tier,
        parent_id: specialist.parent_id,
        purpose: specialist.purpose.clone(),
    });
    fixtures.types("SpecialistRequest", &requests);
    let all = [agent.clone(), expert, assistant];
    fixtures.types("SpecialistResponse", &all);
    fixtures.bodies("specialist", &[DetailsResponse { data: agent }]);
    let list = ListResponse {
        total: 3,
        items: all.to_vec(),
    };
    fixtures.bodies("specialistList", &[list]);
}

fn plugins(fixtures: &mut Fixtures) {
    use PluginType::{Mcp, Rule, Skill, Wasm, Workflow};
    let types = [Skill, Rule, Workflow, Mcp, Wasm];
    let kinds = [PluginSourceKind::Marketplace, PluginSourceKind::Repository];
    fixtures.types("PluginType", &types);
    fixtures.types("PluginSourceKind", &kinds);
    let marketplace = PluginRef {
        url: "https://example.com/marketplace.json".to_owned(),
        revision: None,
    };
    let repository = PluginRef {
        url: "https://github.com/acme/plugins".to_owned(),
        revision: Some("v1".to_owned()),
    };
    fixtures.types("PluginRef", &[marketplace.clone(), repository.clone()]);
    let notes = PluginListing {
        key: "meeting-notes".to_owned(),
        kind: Skill,
        name: "meeting-notes".to_owned(),
        description: "Writes meeting notes".to_owned(),
        version: Some("1.0.0".to_owned()),
        location: "skills/meeting-notes/SKILL.md".to_owned(),
        module: None,
    };
    let home = PluginListing {
        key: "home".to_owned(),
        kind: Mcp,
        version: None,
        location: "https://mcp.example.com/mcp".to_owned(),
        ..notes.clone()
    };
    let module = PluginModule {
        sha256: "0a".repeat(32),
        size: 81_920,
        hosts: vec!["https://api.example.com".to_owned()],
        address: Some("The address of your app".to_owned()),
        secrets: vec![PluginSecret {
            name: "token".to_owned(),
            label: "Access Token".to_owned(),
            optional: false,
        }],
        tools: vec![ServerTool {
            name: "find".to_owned(),
            title: None,
            description: "Finds a task.".to_owned(),
            input_schema: json!({ "type": "object" }),
            read_only: true,
        }],
    };
    let hosted = PluginModule {
        address: None,
        secrets: Vec::new(),
        ..module.clone()
    };
    fixtures.types("PluginSecret", &module.secrets);
    fixtures.types("PluginModule", &[module.clone(), hosted]);
    let tasks = PluginListing {
        key: "tasks".to_owned(),
        kind: Wasm,
        location: "tasks.wasm".to_owned(),
        module: Some(module),
        ..notes.clone()
    };
    fixtures.types("PluginListing", &[notes.clone(), home.clone(), tasks]);
    let catalog = PluginCatalog {
        repository: repository.clone(),
        name: "Acme".to_owned(),
        plugins: vec![notes.clone(), home.clone()],
        errors: vec!["Plugin 3 has no type.".to_owned()],
    };
    fixtures.types("PluginCatalog", std::slice::from_ref(&catalog));
    let sources = [
        PluginSourceResponse {
            id: id(41),
            kind: PluginSourceKind::Marketplace,
            link: marketplace.clone(),
            name: "Acme".to_owned(),
            catalogs: vec![catalog],
            error: None,
            created_at: at(1),
            updated_at: at(2),
        },
        PluginSourceResponse {
            id: id(42),
            kind: PluginSourceKind::Repository,
            link: repository.clone(),
            name: "Gone".to_owned(),
            catalogs: Vec::new(),
            error: Some("The file does not exist.".to_owned()),
            created_at: at(1),
            updated_at: at(2),
        },
    ];
    fixtures.types("PluginSourceResponse", &sources);
    fixtures.types(
        "NewPluginSourceRequest",
        &[
            NewPluginSourceRequest {
                kind: PluginSourceKind::Marketplace,
                link: marketplace,
                name: None,
            },
            NewPluginSourceRequest {
                kind: PluginSourceKind::Repository,
                link: repository.clone(),
                name: Some("Acme".to_owned()),
            },
        ],
    );
    let rename = UpdatePluginSourceRequest {
        name: "Acme".to_owned(),
    };
    fixtures.types("UpdatePluginSourceRequest", &[rename]);
    let review = ReviewPluginRequest {
        source_id: id(41),
        repository: repository.clone(),
        key: "meeting-notes".to_owned(),
    };
    fixtures.types("ReviewPluginRequest", &[review]);
    let digest = "0f".repeat(32);
    let install = InstallPluginRequest {
        source_id: id(41),
        repository: repository.clone(),
        key: "meeting-notes".to_owned(),
        digest: digest.clone(),
    };
    fixtures.types("InstallPluginRequest", &[install]);
    let upgrade = UpgradePluginRequest {
        digest: digest.clone(),
    };
    fixtures.types("UpgradePluginRequest", &[upgrade]);
    let reviewed = PluginReviewResponse {
        repository: repository.clone(),
        plugin: notes.clone(),
        content: "Write short notes.".to_owned(),
        digest: digest.clone(),
    };
    fixtures.types("PluginReviewResponse", std::slice::from_ref(&reviewed));
    let skill = PluginSummary {
        id: id(43),
        repository,
        plugin: notes,
        tool_server_id: None,
        enabled: true,
        created_at: at(1),
        updated_at: at(2),
    };
    let server = PluginSummary {
        id: id(44),
        plugin: home,
        tool_server_id: Some(id(9)),
        ..skill.clone()
    };
    let installed = [skill.clone(), server.clone()];
    fixtures.types("PluginSummary", &installed);
    let full = PluginResponse {
        plugin: skill.clone(),
        content: "Write short notes.".to_owned(),
        digest,
    };
    fixtures.types("PluginResponse", std::slice::from_ref(&full));
    let switches = [true, false].map(|enabled| UpdatePluginRequest { enabled });
    fixtures.types("UpdatePluginRequest", &switches);
    let choices = [None, Some(false)].map(|choice| ProjectPluginRequest { choice });
    fixtures.types("ProjectPluginRequest", &choices);
    let in_project = [
        ProjectPluginResponse {
            plugin: skill.clone(),
            choice: Some(false),
            enabled: false,
        },
        ProjectPluginResponse {
            plugin: server,
            choice: None,
            enabled: true,
        },
    ];
    fixtures.types("ProjectPluginResponse", &in_project);

    let source = DetailsResponse {
        data: sources[0].clone(),
    };
    fixtures.bodies("pluginSource", &[source]);
    fixtures.bodies("pluginSourceList", &[list(&sources)]);
    fixtures.bodies("pluginReview", &[DetailsResponse { data: reviewed }]);
    fixtures.bodies("pluginSummary", &[DetailsResponse { data: skill }]);
    fixtures.bodies("plugin", &[DetailsResponse { data: full }]);
    fixtures.bodies("pluginList", &[list(&installed)]);
    fixtures.bodies("projectPluginList", &[list(&in_project)]);
}

fn list<T: Clone>(items: &[T]) -> ListResponse<T> {
    ListResponse {
        total: items.len() as u64,
        items: items.to_vec(),
    }
}

fn chat_access(fixtures: &mut Fixtures) {
    let modes = [
        ChatAccessMode::None,
        ChatAccessMode::Selected,
        ChatAccessMode::Project,
        ChatAccessMode::Account,
    ];
    fixtures.types("ChatAccessMode", &modes);
    let samples = modes.map(|mode| ChatAccess {
        mode,
        chat_ids: match mode {
            ChatAccessMode::Selected => vec![id(20), id(21)],
            _ => Vec::new(),
        },
    });
    fixtures.types("ChatAccess", &samples);
    fixtures.bodies("chatAccess", &samples.map(|data| DetailsResponse { data }));
}

fn provider() -> ProviderResponse {
    ProviderResponse {
        id: id(1),
        key: "openrouter".to_owned(),
        name: "OpenRouter".to_owned(),
        kind: ProviderKind::OpenAi,
        preset: Preset::OpenRouter,
        api: Some(ProviderApi::ChatCompletions),
        base_url: "https://openrouter.ai/api/v1".to_owned(),
        has_api_key: true,
        header_names: Vec::new(),
        tags: Vec::new(),
        audience: Audience::Everyone,
        status: Some(ProviderStatus {
            checked_at: at(1),
            error: None,
        }),
        models: vec![ProviderModel {
            id: id(2),
            remote_id: "example/model-large".to_owned(),
            display_name: "Model Large".to_owned(),
            available: true,
        }],
    }
}

fn providers(fixtures: &mut Fixtures) {
    fixtures.types(
        "ProviderKind",
        &[ProviderKind::OpenAi, ProviderKind::Anthropic],
    );
    fixtures.types(
        "ProviderApi",
        &[ProviderApi::ChatCompletions, ProviderApi::Responses],
    );
    fixtures.types(
        "Preset",
        &[
            Preset::OpenAi,
            Preset::Anthropic,
            Preset::Gemini,
            Preset::OpenRouter,
            Preset::Ollama,
            Preset::Custom,
        ],
    );
    let claude = ProviderResponse {
        key: "claude".to_owned(),
        name: "Anthropic".to_owned(),
        kind: ProviderKind::Anthropic,
        preset: Preset::Anthropic,
        api: None,
        base_url: "https://api.anthropic.com".to_owned(),
        has_api_key: false,
        status: None,
        models: Vec::new(),
        ..provider()
    };
    let gateway = ProviderResponse {
        key: "gateway".to_owned(),
        name: "LiteLLM".to_owned(),
        preset: Preset::Custom,
        api: Some(ProviderApi::Responses),
        base_url: "https://llm.example.com/v1".to_owned(),
        header_names: vec![
            "CF-Access-Client-Id".to_owned(),
            "CF-Access-Client-Secret".to_owned(),
        ],
        tags: vec!["team:core".to_owned(), "restricted".to_owned()],
        audience: Audience::Selected,
        status: Some(ProviderStatus {
            checked_at: at(1),
            error: Some("The provider rejected its API key.".to_owned()),
        }),
        ..provider()
    };
    fixtures.types(
        "ProviderStatus",
        &[
            provider().status.expect("a status"),
            gateway.status.clone().expect("a status"),
        ],
    );
    fixtures.types("ProviderModel", &provider().models);
    fixtures.types("ProviderResponse", &[provider(), claude, gateway]);
    fixtures.bodies(
        "providerList",
        &[
            ListResponse {
                items: vec![provider()],
                total: 1,
            },
            ListResponse {
                items: Vec::new(),
                total: 0,
            },
        ],
    );
}

fn capabilities(reasoning: bool) -> Capabilities {
    Capabilities {
        vision: true,
        pdf: false,
        tools: true,
        audio_in: false,
        audio_out: false,
        image_out: false,
        image_only: false,
        reasoning,
        reasoning_levels: if reasoning {
            vec![
                ReasoningLevel::Low,
                ReasoningLevel::Medium,
                ReasoningLevel::High,
            ]
        } else {
            Vec::new()
        },
        default_reasoning: reasoning.then_some(ReasoningLevel::Medium),
    }
}

fn model() -> ModelResponse {
    ModelResponse {
        id: id(2),
        provider_id: id(1),
        provider_name: "OpenRouter".to_owned(),
        kind: ProviderKind::OpenAi,
        preset: Preset::OpenRouter,
        remote_id: "example/model-large".to_owned(),
        display_name: "Model Large".to_owned(),
        context_window: Some(200_000),
        max_output_tokens: Some(32_768),
        capabilities: capabilities(true),
        reasoning_off_with_tools: false,
        is_default: true,
    }
}

fn models(fixtures: &mut Fixtures) {
    fixtures.types(
        "Capability",
        &[
            Capability::Vision,
            Capability::Pdf,
            Capability::Tools,
            Capability::AudioIn,
            Capability::AudioOut,
            Capability::ImageOut,
            Capability::ImageOnly,
            Capability::Reasoning,
        ],
    );
    fixtures.types("Capabilities", &[capabilities(true), capabilities(false)]);
    let bare = ModelResponse {
        context_window: None,
        max_output_tokens: None,
        reasoning_off_with_tools: true,
        is_default: false,
        ..model()
    };
    fixtures.types("ModelResponse", &[model(), bare]);
    fixtures.bodies(
        "modelList",
        &[ListResponse {
            items: vec![model()],
            total: 1,
        }],
    );
}

fn file() -> FileResponse {
    FileResponse {
        id: id(3),
        project_id: Some(id(4)),
        chat_id: None,
        name: "report.pdf".to_owned(),
        media_type: "application/pdf".to_owned(),
        size_bytes: 524_288,
        token_estimate: 12_000,
        page_count: Some(12),
        document: Some(DocumentReading::Ready {
            blank_pages: 2,
            scans: None,
        }),
        included: true,
        created_at: at(4),
    }
}

fn files(fixtures: &mut Fixtures) {
    let attachment = FileResponse {
        project_id: None,
        chat_id: Some(id(5)),
        name: "photo.png".to_owned(),
        media_type: "image/png".to_owned(),
        page_count: None,
        document: None,
        included: false,
        ..file()
    };
    let locked = FileResponse {
        document: Some(DocumentReading::Failed {
            reason: DocumentFailure::Encrypted,
        }),
        ..file()
    };
    let opened = FileResponse {
        document: Some(DocumentReading::Reading),
        ..file()
    };
    fixtures.types("FileResponse", &[file(), attachment, locked, opened]);
    let passage = PassageResponse {
        file_id: id(3),
        name: "report.pdf".to_owned(),
        part: 14,
        page: Some(3),
        heading: None,
        text: "The valve closes at 80 degrees.".to_owned(),
    };
    let section = PassageResponse {
        name: "guide.docx".to_owned(),
        page: None,
        heading: Some("Care".to_owned()),
        ..passage.clone()
    };
    fixtures.types("PassageResponse", &[passage.clone(), section]);
    fixtures.bodies("passage", &[DetailsResponse { data: passage }]);
    let scans = ScannedPages {
        pages: 40,
        waiting: true,
        cost: Some(0.08),
    };
    let running = ScannedPages {
        pages: 3,
        waiting: false,
        cost: None,
    };
    fixtures.types("ScannedPages", &[scans, running]);
    fixtures.types(
        "DocumentReading",
        &[
            DocumentReading::Reading,
            DocumentReading::Ready {
                blank_pages: 2,
                scans: None,
            },
            DocumentReading::Ready {
                blank_pages: 40,
                scans: Some(scans),
            },
            DocumentReading::Failed {
                reason: DocumentFailure::TooLarge,
            },
        ],
    );
    fixtures.types(
        "DocumentFailure",
        &[
            DocumentFailure::Damaged,
            DocumentFailure::Encrypted,
            DocumentFailure::TooLarge,
            DocumentFailure::TooComplex,
        ],
    );
    fixtures.types(
        "UpdateFileRequest",
        &[
            UpdateFileRequest {
                name: Some("summary.pdf".to_owned()),
                included: Some(false),
            },
            UpdateFileRequest::default(),
        ],
    );
    fixtures.types("MoveFileRequest", &[MoveFileRequest { project_id: id(4) }]);
    fixtures.types(
        "CapacityLevel",
        &[
            CapacityLevel::Unknown,
            CapacityLevel::Fits,
            CapacityLevel::Warn,
            CapacityLevel::Over,
        ],
    );
    fixtures.types(
        "Capacity",
        &[
            Capacity {
                used: 12_000,
                window: Some(200_000),
                level: CapacityLevel::Fits,
            },
            Capacity {
                used: 0,
                window: None,
                level: CapacityLevel::Unknown,
            },
        ],
    );
    fixtures.bodies(
        "fileList",
        &[ListResponse {
            items: vec![file()],
            total: 1,
        }],
    );
    fixtures.bodies("file", &[DetailsResponse { data: file() }]);
}

fn project() -> ProjectResponse {
    ProjectResponse {
        id: id(4),
        name: "Research".to_owned(),
        icon: "🔬".to_owned(),
        instructions: "Cite sources.".to_owned(),
        default_model_id: Some(id(2)),
        reasoning: Some(ReasoningLevel::High),
        builtin_tools: vec![BuiltinTool::Schedules],
        tool_server_ids: vec![id(6)],
        pinned: true,
        created_at: at(5),
        updated_at: at(6),
    }
}

fn projects(fixtures: &mut Fixtures) {
    let bare = ProjectResponse {
        icon: String::new(),
        instructions: String::new(),
        default_model_id: None,
        reasoning: None,
        builtin_tools: Vec::new(),
        tool_server_ids: Vec::new(),
        pinned: false,
        ..project()
    };
    let details = ProjectDetailsResponse {
        project: project(),
        capacity: Capacity {
            used: 180_000,
            window: Some(200_000),
            level: CapacityLevel::Warn,
        },
    };
    fixtures.types("ProjectResponse", &[project(), bare.clone()]);
    fixtures.types("ProjectDetailsResponse", std::slice::from_ref(&details));
    fixtures.types(
        "ProjectListQuery",
        &[
            ProjectListQuery {
                pinned: Some(true),
                limit: Some(5),
            },
            ProjectListQuery::default(),
        ],
    );
    fixtures.types(
        "CreateProjectRequest",
        &[
            CreateProjectRequest {
                name: "Research".to_owned(),
                icon: Some("🔬".to_owned()),
                instructions: Some("Cite sources.".to_owned()),
                default_model_id: Some(id(2)),
                reasoning: Some(ReasoningLevel::Low),
                builtin_tools: Some(vec![BuiltinTool::Schedules]),
                tool_server_ids: Some(vec![id(6)]),
                pinned: Some(true),
            },
            CreateProjectRequest {
                name: "Notes".to_owned(),
                ..CreateProjectRequest::default()
            },
        ],
    );
    fixtures.types(
        "UpdateProjectRequest",
        &[
            UpdateProjectRequest {
                name: Some("Renamed".to_owned()),
                icon: Some("📚".to_owned()),
                instructions: Some(String::new()),
                default_model_id: Some(Some(id(2))),
                reasoning: Some(Some(ReasoningLevel::Off)),
                builtin_tools: Some(Vec::new()),
                tool_server_ids: Some(vec![id(6)]),
                pinned: Some(false),
            },
            UpdateProjectRequest {
                default_model_id: Some(None),
                reasoning: Some(None),
                ..UpdateProjectRequest::default()
            },
            UpdateProjectRequest::default(),
        ],
    );
    fixtures.bodies(
        "projectList",
        &[ListResponse {
            items: vec![project(), bare],
            total: 2,
        }],
    );
    fixtures.bodies("project", &[DetailsResponse { data: project() }]);
    fixtures.bodies("projectDetails", &[DetailsResponse { data: details }]);
}

fn tool_server() -> ToolServerResponse {
    ToolServerResponse {
        id: id(6),
        name: "Weather".to_owned(),
        slug: "weather".to_owned(),
        transport: Transport::Http,
        url: Some("https://mcp.example.com/weather".to_owned()),
        stdio: None,
        device: None,
        approval: ApprovalMode::Ask,
        tool_modes: BTreeMap::from([
            ("forecast".to_owned(), ToolMode::Auto),
            ("set_alert".to_owned(), ToolMode::Ask),
        ]),
        enabled: true,
        credentials: KeyState::Set,
        auth_mode: AuthMode::Headers,
        oauth: None,
        protocol_version: Some("2025-11-25".to_owned()),
        tools: Some(vec![ServerTool {
            name: "forecast".to_owned(),
            title: Some("Forecast".to_owned()),
            description: "The forecast for a city.".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": { "city": { "type": "string" } },
                "required": ["city"]
            }),
            read_only: true,
        }]),
        tools_fetched_at: Some(at(7)),
        review_required: false,
        shared: None,
        access: Access::Owner,
        created_at: at(7),
        updated_at: at(8),
    }
}

fn tool_servers(fixtures: &mut Fixtures) {
    fixtures.types("ApprovalMode", &[ApprovalMode::Ask, ApprovalMode::Auto]);
    fixtures.types("ToolMode", &[ToolMode::Off, ToolMode::Ask, ToolMode::Auto]);
    fixtures.types(
        "ServerTool",
        &[
            ServerTool {
                name: "set_alert".to_owned(),
                title: Some("Set an alert".to_owned()),
                description: "Alerts when rain is expected.".to_owned(),
                input_schema: json!({ "type": "object", "properties": {} }),
                read_only: false,
            },
            ServerTool {
                name: "ping".to_owned(),
                title: None,
                description: String::new(),
                input_schema: json!({ "type": "object" }),
                read_only: true,
            },
        ],
    );
    let untested = ToolServerResponse {
        id: id(7),
        tool_modes: BTreeMap::new(),
        credentials: KeyState::Missing,
        auth_mode: AuthMode::Oauth,
        oauth: Some(OAuthStatus {
            state: SignInState::NeedsSignIn,
            client_id: None,
            client_secret: KeyState::Missing,
            expires_at: None,
            redirect_uri: None,
        }),
        protocol_version: None,
        tools: None,
        tools_fetched_at: None,
        review_required: true,
        ..tool_server()
    };
    let signed_in = OAuthStatus {
        state: SignInState::SignedIn,
        client_id: Some("copilot-client".to_owned()),
        client_secret: KeyState::Set,
        expires_at: Some(at(9)),
        redirect_uri: Some(
            "https://copilot.example.com/api/oauth/callback/f7mcEwYDYdtgG-u6lN8a0g".to_owned(),
        ),
    };
    let oauth = ToolServerResponse {
        id: id(9),
        credentials: KeyState::Missing,
        auth_mode: AuthMode::Oauth,
        oauth: Some(signed_in.clone()),
        shared: Some(ToolServerSharing {
            audience: Audience::Everyone,
            credentials: CredentialMode::PerUser,
        }),
        access: Access::Admin,
        ..tool_server()
    };
    let program = StdioProgram {
        command: "/usr/local/bin/files-mcp".to_owned(),
        args: vec!["--root".to_owned(), "/srv/data dir".to_owned()],
        env_names: vec!["API_KEY".to_owned(), "MODE".to_owned()],
        env: KeyState::Set,
        cwd: "files".to_owned(),
    };
    let stdio = ToolServerResponse {
        id: id(10),
        name: "Files".to_owned(),
        slug: "files".to_owned(),
        transport: Transport::Stdio,
        url: None,
        stdio: Some(program.clone()),
        credentials: KeyState::Missing,
        auth_mode: AuthMode::None,
        ..tool_server()
    };
    let device = ToolServerResponse {
        id: id(24),
        name: "Files on My Laptop".to_owned(),
        slug: "files".to_owned(),
        transport: Transport::Device,
        url: None,
        device: Some(DeviceStatus {
            name: Some("laptop".to_owned()),
            online: true,
        }),
        credentials: KeyState::Missing,
        auth_mode: AuthMode::None,
        ..tool_server()
    };
    fixtures.types(
        "DeviceStatus",
        &[
            device.device.clone().expect("a computer"),
            DeviceStatus {
                name: None,
                online: false,
            },
        ],
    );
    fixtures.types(
        "Transport",
        &[
            Transport::Http,
            Transport::Stdio,
            Transport::Device,
            Transport::Plugin,
        ],
    );

    fixtures.types(
        "StdioProgram",
        &[
            program,
            StdioProgram {
                command: "/opt/mcp/server".to_owned(),
                args: Vec::new(),
                env_names: Vec::new(),
                env: KeyState::Unreadable,
                cwd: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708192".to_owned(),
            },
        ],
    );
    let program_input = StdioInput {
        command: "/usr/local/bin/files-mcp".to_owned(),
        args: vec!["--root".to_owned(), "/srv/data dir".to_owned()],
        env: BTreeMap::from([("API_KEY".to_owned(), "key-sample".to_owned())]),
        cwd: Some("files".to_owned()),
    };
    fixtures.types(
        "StdioInput",
        &[
            program_input.clone(),
            StdioInput {
                command: "/opt/mcp/server".to_owned(),
                ..StdioInput::default()
            },
        ],
    );
    let program_patch = StdioPatch {
        command: Some("/usr/local/bin/files-mcp".to_owned()),
        args: Some(vec!["--write".to_owned()]),
        env: Some(BTreeMap::new()),
        cwd: Some(String::new()),
    };
    fixtures.types(
        "StdioPatch",
        &[program_patch.clone(), StdioPatch::default()],
    );
    let capabilities = CapabilitiesResponse {
        ai: true,
        stdio_servers: true,
        features: Features {
            memory: true,
            retrieval: true,
            rag: true,
            specialists: true,
            plugins: true,
        },
        embedding_service: Some("OpenAI".to_owned()),
        scan_service: Some("Ollama".to_owned()),
    };
    let off = Features {
        memory: false,
        retrieval: false,
        rag: false,
        specialists: false,
        plugins: false,
    };
    fixtures.types("Features", &[capabilities.features, off]);
    fixtures.types(
        "CapabilitiesResponse",
        &[
            capabilities.clone(),
            CapabilitiesResponse {
                ai: false,
                stdio_servers: false,
                features: off,
                embedding_service: None,
                scan_service: None,
            },
        ],
    );
    let waiting = EmbeddingResponse {
        service: "OpenAI".to_owned(),
        model: "openai/text-embedding-3-small".to_owned(),
        confirmed: false,
        files: 120,
        notes: 30,
        tokens: 1_500_000,
        cost: 0.03,
        error: None,
    };
    let failing = EmbeddingResponse {
        confirmed: true,
        error: Some("The provider rejected its API key.".to_owned()),
        ..waiting.clone()
    };
    fixtures.types("EmbeddingResponse", &[waiting.clone(), failing]);
    fixtures.bodies("embedding", &[DetailsResponse { data: waiting }]);
    fixtures.bodies("capabilities", &[DetailsResponse { data: capabilities }]);
    fixtures.types(
        "AuthMode",
        &[AuthMode::None, AuthMode::Headers, AuthMode::Oauth],
    );
    fixtures.types(
        "SignInState",
        &[
            SignInState::SignedIn,
            SignInState::Expired,
            SignInState::NeedsSignIn,
        ],
    );
    fixtures.types(
        "OAuthStatus",
        &[
            signed_in,
            OAuthStatus {
                state: SignInState::Expired,
                client_id: None,
                client_secret: KeyState::Unreadable,
                expires_at: Some(at(8)),
                redirect_uri: None,
            },
        ],
    );
    fixtures.types(
        "OAuthConfirmRequest",
        &[OAuthConfirmRequest {
            code: "BCDF-GHJK".to_owned(),
        }],
    );
    let client = OAuthClientInput {
        client_id: "copilot-client".to_owned(),
        client_secret: Some("secret-sample".to_owned()),
    };
    fixtures.types(
        "OAuthClientInput",
        &[
            client.clone(),
            OAuthClientInput {
                client_id: "public-client".to_owned(),
                client_secret: None,
            },
        ],
    );
    fixtures.types(
        "OAuthStartRequest",
        &[
            OAuthStartRequest {
                link_state: Some("bmF0aXZlLWFwcC1zdGF0ZS0x".to_owned()),
            },
            OAuthStartRequest::default(),
        ],
    );
    let start = OAuthStartResponse {
        authorization_url: "https://auth.example.com/authorize?response_type=code&client_id=copilot-client&code_challenge_method=S256".to_owned(),
        expires_at: at(9),
    };
    fixtures.types("OAuthStartResponse", std::slice::from_ref(&start));
    fixtures.bodies("oauthStart", &[DetailsResponse { data: start }]);
    let test = ToolTestResponse {
        server: tool_server(),
        changes: ToolChanges {
            added: vec!["forecast".to_owned()],
            removed: vec!["radar".to_owned()],
            changed: vec!["set_alert".to_owned()],
        },
    };
    fixtures.types(
        "ToolServerResponse",
        &[
            tool_server(),
            untested.clone(),
            oauth.clone(),
            stdio.clone(),
            device,
        ],
    );
    fixtures.types(
        "ToolChanges",
        &[test.changes.clone(), ToolChanges::default()],
    );
    fixtures.types("ToolTestResponse", std::slice::from_ref(&test));
    let credentials = Credentials {
        bearer: Some("token-sample".to_owned()),
        headers: BTreeMap::from([("X-Api-Key".to_owned(), "key-sample".to_owned())]),
    };
    fixtures.types(
        "Credentials",
        &[credentials.clone(), Credentials::default()],
    );
    fixtures.types(
        "CreateToolServerRequest",
        &[
            CreateToolServerRequest {
                name: "Weather".to_owned(),
                slug: Some("weather".to_owned()),
                transport: Some(Transport::Http),
                url: Some("https://mcp.example.com/weather".to_owned()),
                stdio: None,
                device: None,
                bearer: Some("token-sample".to_owned()),
                headers: BTreeMap::from([("X-Team".to_owned(), "blue".to_owned())]),
                approval: Some(ApprovalMode::Auto),
                auth_mode: Some(AuthMode::Headers),
                oauth_client: None,
            },
            CreateToolServerRequest {
                name: "Files".to_owned(),
                url: Some("https://mcp.example.com/files".to_owned()),
                ..CreateToolServerRequest::default()
            },
            CreateToolServerRequest {
                name: "Local files".to_owned(),
                transport: Some(Transport::Stdio),
                stdio: Some(program_input),
                ..CreateToolServerRequest::default()
            },
            CreateToolServerRequest {
                name: "My files".to_owned(),
                transport: Some(Transport::Device),
                device: Some("laptop".to_owned()),
                ..CreateToolServerRequest::default()
            },
            CreateToolServerRequest {
                name: "Docs".to_owned(),
                url: Some("https://mcp.example.com/docs".to_owned()),
                auth_mode: Some(AuthMode::Oauth),
                oauth_client: Some(client.clone()),
                ..CreateToolServerRequest::default()
            },
        ],
    );
    fixtures.types(
        "UpdateToolServerRequest",
        &[
            UpdateToolServerRequest {
                name: Some("Weather".to_owned()),
                url: Some("https://mcp.example.com/v2".to_owned()),
                stdio: None,
                device: None,
                credentials: Some(Some(credentials)),
                approval: Some(ApprovalMode::Ask),
                tool_modes: Some(BTreeMap::from([("forecast".to_owned(), ToolMode::Off)])),
                enabled: Some(false),
                auth_mode: Some(AuthMode::Headers),
                oauth_client: None,
            },
            UpdateToolServerRequest {
                credentials: Some(None),
                ..UpdateToolServerRequest::default()
            },
            UpdateToolServerRequest {
                auth_mode: Some(AuthMode::Oauth),
                oauth_client: Some(Some(client)),
                ..UpdateToolServerRequest::default()
            },
            UpdateToolServerRequest {
                auth_mode: Some(AuthMode::None),
                oauth_client: Some(None),
                ..UpdateToolServerRequest::default()
            },
            UpdateToolServerRequest {
                stdio: Some(program_patch),
                ..UpdateToolServerRequest::default()
            },
            UpdateToolServerRequest {
                device: Some("laptop".to_owned()),
                ..UpdateToolServerRequest::default()
            },
            UpdateToolServerRequest::default(),
        ],
    );
    fixtures.bodies(
        "toolServerList",
        &[ListResponse {
            items: vec![tool_server(), untested, oauth, stdio],
            total: 4,
        }],
    );
    fixtures.bodies(
        "toolServer",
        &[DetailsResponse {
            data: tool_server(),
        }],
    );
    fixtures.bodies("toolTest", &[DetailsResponse { data: test }]);
}

fn schedule() -> ScheduleResponse {
    ScheduleResponse {
        id: id(8),
        project_id: Some(id(4)),
        model_id: Some(id(2)),
        source_chat_id: Some(id(5)),
        name: "Morning news".to_owned(),
        cron: "0 7 * * 1-5".to_owned(),
        timezone: "Europe/Berlin".to_owned(),
        description: "At 07:00, Monday through Friday".to_owned(),
        prompt: "Summarize the news.".to_owned(),
        instructions: "Keep it short.".to_owned(),
        reasoning: Some(ReasoningLevel::Low),
        on_ask: OnAsk::Pause,
        on_missed: OnMissed::Skip,
        created_by: CreatedBy::Assistant,
        enabled: true,
        next_run_at: Some(at(30)),
        last_run_at: Some(at(9)),
        last_status: Some(RunStatus::Error),
        last_error: Some("The provider is overloaded.".to_owned()),
        consecutive_failures: 1,
        disabled_reason: None,
        review: None,
        created_at: at(9),
        updated_at: at(10),
    }
}

fn review() -> ScheduleReview {
    ScheduleReview {
        project_ids: vec![id(4)],
        chat_ids: vec![id(5)],
        tokens: 20_000,
    }
}

fn schedules(fixtures: &mut Fixtures) {
    fixtures.types("ScheduleReview", &[review()]);
    fixtures.types("OnAsk", &[OnAsk::Deny, OnAsk::Pause]);
    fixtures.types("OnMissed", &[OnMissed::Run, OnMissed::Skip]);
    fixtures.types("CreatedBy", &[CreatedBy::User, CreatedBy::Assistant]);
    fixtures.types(
        "RunStatus",
        &[
            RunStatus::Running,
            RunStatus::Ok,
            RunStatus::Error,
            RunStatus::AwaitingApproval,
            RunStatus::Missed,
        ],
    );
    let disabled = ScheduleResponse {
        project_id: None,
        model_id: None,
        source_chat_id: None,
        instructions: String::new(),
        reasoning: None,
        on_ask: OnAsk::Deny,
        on_missed: OnMissed::Run,
        created_by: CreatedBy::User,
        enabled: false,
        next_run_at: None,
        last_run_at: None,
        last_status: None,
        last_error: None,
        consecutive_failures: 0,
        disabled_reason: Some("The model was removed.".to_owned()),
        review: Some(review()),
        ..schedule()
    };
    let preview = SchedulePreviewResponse {
        description: "At 07:00, Monday through Friday".to_owned(),
        timezone: "Europe/Berlin".to_owned(),
        next_runs: vec![at(30), at(31), at(32)],
    };
    let run = ScheduleRunResponse { chat_id: id(9) };
    fixtures.types("ScheduleResponse", &[schedule(), disabled.clone()]);
    fixtures.types("SchedulePreviewResponse", std::slice::from_ref(&preview));
    fixtures.types("ScheduleRunResponse", &[run]);
    fixtures.types(
        "ScheduleListQuery",
        &[
            ScheduleListQuery {
                project_id: Some(id(4)),
            },
            ScheduleListQuery::default(),
        ],
    );
    fixtures.types(
        "SchedulePreviewRequest",
        &[SchedulePreviewRequest {
            cron: "0 7 * * 1-5".to_owned(),
            timezone: "Europe/Berlin".to_owned(),
        }],
    );
    fixtures.types(
        "CreateScheduleRequest",
        &[
            CreateScheduleRequest {
                name: "Morning news".to_owned(),
                cron: "0 7 * * 1-5".to_owned(),
                timezone: "Europe/Berlin".to_owned(),
                prompt: "Summarize the news.".to_owned(),
                project_id: Some(id(4)),
                model_id: Some(id(2)),
                instructions: Some("Keep it short.".to_owned()),
                reasoning: Some(ReasoningLevel::Medium),
                on_ask: Some(OnAsk::Pause),
                on_missed: Some(OnMissed::Skip),
                review: None,
            },
            CreateScheduleRequest {
                name: "Weekly review".to_owned(),
                cron: "0 9 * * 1".to_owned(),
                timezone: "UTC".to_owned(),
                prompt: String::new(),
                review: Some(review()),
                ..CreateScheduleRequest::default()
            },
        ],
    );
    fixtures.types(
        "UpdateScheduleRequest",
        &[
            UpdateScheduleRequest {
                name: Some("Evening news".to_owned()),
                cron: Some("0 19 * * *".to_owned()),
                timezone: Some("America/New_York".to_owned()),
                prompt: Some("Summarize the day.".to_owned()),
                instructions: Some(String::new()),
                model_id: Some(id(2)),
                reasoning: Some(Some(ReasoningLevel::High)),
                on_ask: Some(OnAsk::Deny),
                on_missed: Some(OnMissed::Run),
                review: Some(review()),
                enabled: Some(true),
            },
            UpdateScheduleRequest {
                reasoning: Some(None),
                ..UpdateScheduleRequest::default()
            },
            UpdateScheduleRequest::default(),
        ],
    );
    fixtures.bodies(
        "scheduleList",
        &[ListResponse {
            items: vec![schedule(), disabled],
            total: 2,
        }],
    );
    fixtures.bodies("schedule", &[DetailsResponse { data: schedule() }]);
    fixtures.bodies("schedulePreview", &[DetailsResponse { data: preview }]);
    fixtures.bodies("scheduleRun", &[DetailsResponse { data: run }]);
}

/// The details of an answer a LiteLLM proxy served, with every field set.
fn details() -> AnswerDetails {
    AnswerDetails {
        requested_model: Some("gpt-5".to_owned()),
        served_model: Some("gpt-5-2026-08-07".to_owned()),
        api_base: Some("https://llm.example.com".to_owned()),
        tags: Some(vec!["team:core".to_owned(), "restricted".to_owned()]),
        memories: vec![id(31)],
        sources: vec![AnswerSource {
            reference: "1a2b3c4d:14".to_owned(),
            file_id: id(3),
            name: "report.pdf".to_owned(),
            part: 14,
            page: Some(3),
            heading: None,
            scanned: true,
        }],
        first_token_ms: Some(420),
        total_ms: Some(2_310),
        cost: Some(0.004_15),
        cost_estimated: false,
        litellm: Some(LitellmRouting {
            call_id: Some("7f3a9c2e-1b4d-4e5f-8a6b-0c1d2e3f4a5b".to_owned()),
            model_id: Some("deployment-openai-eu".to_owned()),
            model_api_base: Some("https://api.openai.com".to_owned()),
            model_group: Some("gpt-5".to_owned()),
            routed_to: Some("GPT-5 (EU)".to_owned()),
            attempted_fallbacks: Some(1),
            attempted_retries: Some(2),
            fallback_reason: Some("rate limited".to_owned()),
            overhead_ms: Some(12.5),
            duration_ms: Some(2_250.75),
        }),
    }
}

fn usage() -> Usage {
    Usage {
        input_tokens: Some(1_200),
        output_tokens: Some(300),
        reasoning_tokens: Some(120),
        cache_read_tokens: Some(1_000),
        cache_write_tokens: Some(0),
    }
}

fn parts() -> Vec<MessagePartDto> {
    vec![
        MessagePartDto::Text {
            text: "Here is the forecast.".to_owned(),
        },
        MessagePartDto::File {
            file_id: id(3),
            name: "report.pdf".to_owned(),
            media_type: "application/pdf".to_owned(),
        },
        MessagePartDto::Audio {
            file_id: id(10),
            format: "wav".to_owned(),
            transcript: Some("What is the weather?".to_owned()),
            duration_ms: Some(2_500),
        },
        MessagePartDto::Audio {
            file_id: id(10),
            format: "wav".to_owned(),
            transcript: None,
            duration_ms: None,
        },
        MessagePartDto::Reasoning {
            text: "The user wants a forecast.".to_owned(),
        },
        MessagePartDto::ToolCall {
            call_id: id(11),
            server_id: Some(id(6)),
            tool_name: "forecast".to_owned(),
            arguments: json!({ "city": "Berlin" }),
            complete: true,
            approval: Approval::Denied,
            deny_reason: Some("Not now.".to_owned()),
        },
        MessagePartDto::ToolCall {
            call_id: id(12),
            server_id: None,
            tool_name: "schedule_prompt".to_owned(),
            arguments: json!({}),
            complete: false,
            approval: Approval::Pending,
            deny_reason: None,
        },
        MessagePartDto::ToolResult {
            call_id: id(11),
            status: ToolStatus::Ok,
            is_error: false,
            content: vec![
                ResultContent::Text {
                    text: "Sunny, 21 °C.".to_owned(),
                },
                ResultContent::Image { file_id: id(13) },
            ],
            truncated: true,
        },
    ]
}

fn message() -> MessageResponse {
    MessageResponse {
        id: id(14),
        chat_id: id(5),
        role: Role::Assistant,
        status: MessageStatus::Complete,
        finish_reason: Some(FinishReason::Stop),
        model_id: Some(id(2)),
        parts: parts(),
        usage: Some(usage()),
        details: Some(details()),
        error: None,
        created_at: at(11),
        updated_at: at(12),
    }
}

fn messages(fixtures: &mut Fixtures) {
    fixtures.types("Role", &[Role::User, Role::Assistant, Role::Tool]);
    fixtures.types(
        "MessageStatus",
        &[
            MessageStatus::Streaming,
            MessageStatus::Complete,
            MessageStatus::AwaitingApproval,
            MessageStatus::Cancelled,
            MessageStatus::Error,
            MessageStatus::Refused,
        ],
    );
    fixtures.types(
        "FinishReason",
        &[
            FinishReason::Stop,
            FinishReason::ToolCalls,
            FinishReason::Length,
            FinishReason::Refusal,
            FinishReason::Error,
            FinishReason::Other,
            FinishReason::ToolLimit,
        ],
    );
    fixtures.types(
        "ToolStatus",
        &[
            ToolStatus::Ok,
            ToolStatus::Error,
            ToolStatus::Denied,
            ToolStatus::Cancelled,
            ToolStatus::Timeout,
        ],
    );
    fixtures.types(
        "Approval",
        &[
            Approval::Auto,
            Approval::Pending,
            Approval::Approved,
            Approval::Denied,
        ],
    );
    fixtures.types("Usage", &[usage(), Usage::default()]);
    let direct = AnswerDetails {
        served_model: Some("gpt-5-2026-08-07".to_owned()),
        requested_model: Some("gpt-5".to_owned()),
        api_base: Some("https://api.openai.com".to_owned()),
        first_token_ms: Some(380),
        total_ms: Some(1_900),
        cost: Some(0.002_1),
        cost_estimated: true,
        ..AnswerDetails::default()
    };
    fixtures.types(
        "AnswerDetails",
        &[details(), direct, AnswerDetails::default()],
    );
    let section = AnswerSource {
        page: None,
        heading: Some("Care".to_owned()),
        scanned: false,
        ..details().sources[0].clone()
    };
    fixtures.types("AnswerSource", &[details().sources[0].clone(), section]);
    fixtures.types(
        "LitellmRouting",
        &[
            details().litellm.expect("set"),
            LitellmRouting {
                model_group: Some("gpt-5".to_owned()),
                ..LitellmRouting::default()
            },
        ],
    );
    fixtures.types(
        "ResultContent",
        &[
            ResultContent::Text {
                text: "Done.".to_owned(),
            },
            ResultContent::Image { file_id: id(13) },
            ResultContent::File {
                file_id: id(14),
                name: "notes.md".to_owned(),
            },
        ],
    );
    fixtures.types("MessagePartDto", &parts());
    let user = MessageResponse {
        id: id(15),
        role: Role::User,
        finish_reason: None,
        model_id: None,
        parts: vec![MessagePartDto::Text {
            text: "What is the weather?".to_owned(),
        }],
        usage: None,
        details: None,
        ..message()
    };
    let failed = MessageResponse {
        id: id(16),
        status: MessageStatus::Error,
        finish_reason: Some(FinishReason::Error),
        parts: Vec::new(),
        usage: None,
        details: Some(AnswerDetails {
            requested_model: Some("gpt-5".to_owned()),
            api_base: Some("https://llm.example.com".to_owned()),
            total_ms: Some(140),
            ..AnswerDetails::default()
        }),
        error: Some("The provider rejected its API key.".to_owned()),
        ..message()
    };
    fixtures.types("MessageResponse", &[message(), user.clone(), failed]);
    fixtures.bodies(
        "messageList",
        &[ListResponse {
            items: vec![user, message()],
            total: 2,
        }],
    );
}

fn chat() -> ChatResponse {
    ChatResponse {
        id: id(5),
        project_id: Some(id(4)),
        model_id: Some(id(2)),
        schedule_id: Some(id(8)),
        forked_from_id: Some(id(7)),
        caller_chat_id: Some(id(9)),
        title: "Weather in Berlin".to_owned(),
        instructions: "Use Celsius.".to_owned(),
        reasoning: Some(ReasoningLevel::Medium),
        builtin_tools: Some(vec![BuiltinTool::Schedules]),
        tool_overrides: vec![ToolOverride {
            server_id: id(6),
            enabled: false,
        }],
        approved_tools: vec![ApprovedTool {
            server_id: id(6),
            name: "forecast".to_owned(),
        }],
        tags: Some(vec!["restricted".to_owned()]),
        pinned: true,
        voice_replies: true,
        last_read_at: Some(at(13)),
        created_at: at(12),
        updated_at: at(13),
    }
}

fn summary() -> ChatSummaryResponse {
    ChatSummaryResponse {
        id: id(5),
        project_id: Some(id(4)),
        model_id: Some(id(2)),
        schedule_id: Some(id(8)),
        caller_chat_id: None,
        title: "Weather in Berlin".to_owned(),
        pinned: true,
        unread: true,
        awaiting_approval: false,
        created_at: at(12),
        updated_at: at(13),
    }
}

fn chats(fixtures: &mut Fixtures) {
    let bare = ChatResponse {
        project_id: None,
        model_id: None,
        schedule_id: None,
        forked_from_id: None,
        caller_chat_id: None,
        title: String::new(),
        instructions: String::new(),
        reasoning: None,
        builtin_tools: None,
        tool_overrides: Vec::new(),
        approved_tools: Vec::new(),
        tags: None,
        pinned: false,
        voice_replies: false,
        last_read_at: None,
        ..chat()
    };
    let untagged = ChatResponse {
        tags: Some(Vec::new()),
        ..chat()
    };
    let standalone = ChatSummaryResponse {
        id: id(17),
        project_id: None,
        model_id: None,
        schedule_id: None,
        caller_chat_id: Some(id(5)),
        pinned: false,
        unread: false,
        awaiting_approval: true,
        ..summary()
    };
    let hit = SearchHitResponse {
        chat_id: id(5),
        chat_title: "Weather in Berlin".to_owned(),
        message_id: Some(id(14)),
        snippet: "Sunny, 21 °C.".to_owned(),
    };
    let title_hit = SearchHitResponse {
        message_id: None,
        snippet: "Weather in Berlin".to_owned(),
        ..hit.clone()
    };
    fixtures.types(
        "ToolOverride",
        &[ToolOverride {
            server_id: id(6),
            enabled: true,
        }],
    );
    fixtures.types(
        "ApprovedTool",
        &[ApprovedTool {
            server_id: id(6),
            name: "forecast".to_owned(),
        }],
    );
    fixtures.types("ChatResponse", &[chat(), bare, untagged]);
    fixtures.types("ChatSummaryResponse", &[summary(), standalone.clone()]);
    fixtures.types("SearchHitResponse", &[hit.clone(), title_hit.clone()]);
    fixtures.types(
        "ChatListQuery",
        &[
            ChatListQuery {
                project_id: Some(id(4)),
                schedule_id: Some(id(8)),
                pinned: Some(false),
                scheduled: Some(true),
                delegated: Some(false),
                cursor: Some("MjAyNi0xMS0yNlQxMjowMDowMC4xMjM0NTZaXzAxOWFiZjZj".to_owned()),
                limit: Some(50),
            },
            ChatListQuery::default(),
        ],
    );
    fixtures.types(
        "StreamQuery",
        &[StreamQuery { after: Some(42) }, StreamQuery::default()],
    );
    fixtures.types(
        "SearchQuery",
        &[
            SearchQuery {
                q: "weather berl".to_owned(),
                limit: Some(20),
            },
            SearchQuery {
                q: "forecast".to_owned(),
                limit: None,
            },
        ],
    );
    requests(fixtures);
    fixtures.bodies(
        "chatPage",
        &[
            PageResponse {
                items: vec![summary(), standalone],
                next: Some("MjAyNi0xMS0yNlQxMjowMDowMC4xMjM0NTZaXzAxOWFiZjZj".to_owned()),
            },
            PageResponse {
                items: Vec::new(),
                next: None,
            },
        ],
    );
    fixtures.bodies("chat", &[DetailsResponse { data: chat() }]);
    fixtures.bodies(
        "searchList",
        &[ListResponse {
            items: vec![title_hit, hit],
            total: 2,
        }],
    );
}

/// The request bodies of the chat routes.
fn requests(fixtures: &mut Fixtures) {
    fixtures.types(
        "CreateChatRequest",
        &[
            CreateChatRequest {
                project_id: Some(id(4)),
                model_id: Some(id(2)),
                instructions: Some("Use Celsius.".to_owned()),
                reasoning: Some(ReasoningLevel::Off),
                builtin_tools: Some(Vec::new()),
                tool_overrides: Some(vec![ToolOverride {
                    server_id: id(6),
                    enabled: false,
                }]),
                voice_replies: Some(true),
                tags: Some(vec!["restricted".to_owned()]),
            },
            CreateChatRequest::default(),
        ],
    );
    let summary = HistorySummaryResponse {
        through_message_id: id(15),
        text: "The user plans a trip to Oslo in May.".to_owned(),
        model: "gpt-5.6-terra".to_owned(),
        tokens: 10,
        source_tokens: 52_000,
        input_tokens: Some(51_200),
        output_tokens: Some(14),
        duration_ms: 3_200,
        created_at: at(5),
    };
    fixtures.types(
        "HistorySummaryResponse",
        &[
            summary.clone(),
            HistorySummaryResponse {
                input_tokens: None,
                output_tokens: None,
                ..summary.clone()
            },
        ],
    );
    fixtures.bodies(
        "chatHistorySummary",
        &[
            DetailsResponse {
                data: Some(summary.clone()),
            },
            DetailsResponse { data: None },
        ],
    );
    fixtures.bodies("historySummary", &[DetailsResponse { data: summary }]);
    fixtures.types(
        "ForkChatRequest",
        &[
            ForkChatRequest {
                message_id: Some(id(15)),
            },
            ForkChatRequest::default(),
        ],
    );
    fixtures.types(
        "UpdateChatRequest",
        &[
            UpdateChatRequest {
                title: Some("Renamed".to_owned()),
                project_id: Some(Some(id(4))),
                model_id: Some(Some(id(2))),
                instructions: Some("Use Fahrenheit.".to_owned()),
                reasoning: Some(Some(ReasoningLevel::High)),
                builtin_tools: Some(Some(vec![BuiltinTool::Schedules])),
                tool_overrides: Some(Vec::new()),
                pinned: Some(true),
                voice_replies: Some(false),
                tags: Some(Some(vec!["team:core".to_owned(), "restricted".to_owned()])),
            },
            UpdateChatRequest {
                project_id: Some(None),
                model_id: Some(None),
                reasoning: Some(None),
                builtin_tools: Some(None),
                tags: Some(None),
                ..UpdateChatRequest::default()
            },
            UpdateChatRequest {
                tags: Some(Some(Vec::new())),
                ..UpdateChatRequest::default()
            },
            UpdateChatRequest::default(),
        ],
    );
    fixtures.types(
        "SendMessageRequest",
        &[
            SendMessageRequest {
                text: "And tomorrow?".to_owned(),
                file_ids: vec![id(3)],
                edit_from: Some(id(15)),
            },
            SendMessageRequest {
                text: "Hello!".to_owned(),
                ..SendMessageRequest::default()
            },
        ],
    );
    fixtures.types("Decision", &[Decision::Approve, Decision::Deny]);
    fixtures.types("DecisionScope", &[DecisionScope::Once, DecisionScope::Chat]);
    let decisions = vec![
        CallDecision {
            call_id: id(11),
            decision: Decision::Deny,
            scope: Some(DecisionScope::Once),
            reason: Some("Not now.".to_owned()),
        },
        CallDecision {
            call_id: id(12),
            decision: Decision::Approve,
            scope: None,
            reason: None,
        },
    ];
    fixtures.types("CallDecision", &decisions);
    fixtures.types("DecisionsRequest", &[DecisionsRequest { decisions }]);
}

fn events(fixtures: &mut Fixtures) {
    fixtures.types(
        "PartKind",
        &[
            PartKind::Text,
            PartKind::Reasoning,
            PartKind::ToolCall,
            PartKind::Audio,
            PartKind::Image,
        ],
    );
    let refusal = Refusal {
        category: Some("cyber".to_owned()),
        explanation: "The model declined to answer.".to_owned(),
    };
    fixtures.types(
        "Refusal",
        &[
            refusal.clone(),
            Refusal {
                category: None,
                explanation: "The model declined to answer.".to_owned(),
            },
        ],
    );
    fixtures.types("ChatStreamEvent", &stream(refusal));
    fixtures.types(
        "DeviceLinkQuery",
        &[DeviceLinkQuery {
            servers: format!("{},{}", id(24), id(25)),
        }],
    );
    fixtures.types(
        "DeviceEvent",
        &[
            DeviceEvent::Linked { link_id: id(30) },
            DeviceEvent::Open {
                session_id: id(31),
                server_id: id(24),
            },
            DeviceEvent::Message {
                session_id: id(31),
                data: r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#.to_owned(),
            },
            DeviceEvent::Close { session_id: id(31) },
        ],
    );
    fixtures.types(
        "DeviceReply",
        &[
            DeviceReply::Message {
                session_id: id(31),
                data: r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#.to_owned(),
            },
            DeviceReply::Closed {
                session_id: id(31),
                reason: DeviceStop::Exited,
            },
        ],
    );
    fixtures.types(
        "DeviceStop",
        &[
            DeviceStop::Unknown,
            DeviceStop::NotFound,
            DeviceStop::NotStarted,
            DeviceStop::Exited,
        ],
    );
    fixtures.types(
        "UserEvent",
        &[
            UserEvent::ChatUpdated { chat_id: id(5) },
            UserEvent::RunStarted { chat_id: id(5) },
            UserEvent::RunFinished {
                chat_id: id(5),
                status: MessageStatus::AwaitingApproval,
            },
            UserEvent::ApprovalPending {
                chat_id: id(5),
                message_id: id(14),
            },
            UserEvent::ScheduleUpdated { schedule_id: id(8) },
        ],
    );
}

/// A run with every event: a tool round that pauses, then a refusal, an error, and the end.
fn stream(refusal: Refusal) -> Vec<ChatStreamEvent> {
    let message_id = id(14);
    vec![
        ChatStreamEvent::MessageStarted {
            seq: 1,
            message_id,
            role: Role::Assistant,
            window_start_id: Some(id(15)),
            unavailable: vec!["Docs".to_owned()],
        },
        ChatStreamEvent::PartStarted {
            seq: 2,
            message_id,
            index: 0,
            kind: PartKind::Reasoning,
        },
        ChatStreamEvent::ReasoningDelta {
            seq: 3,
            message_id,
            index: 0,
            text: "The user wants a forecast.".to_owned(),
        },
        ChatStreamEvent::TextDelta {
            seq: 4,
            message_id,
            index: 1,
            text: "Checking.".to_owned(),
        },
        ChatStreamEvent::AudioDelta {
            seq: 5,
            message_id,
            data: "AAAA".to_owned(),
            format: "pcm16".to_owned(),
        },
        ChatStreamEvent::ToolRequested {
            seq: 6,
            message_id,
            call_id: id(11),
            server_id: Some(id(6)),
            tool_name: "forecast".to_owned(),
            title: "Forecast".to_owned(),
            arguments: json!({ "city": "Berlin", "days": 2 }),
            needs_approval: false,
        },
        ChatStreamEvent::ToolFinished {
            seq: 7,
            message_id,
            call_id: id(11),
            status: ToolStatus::Timeout,
            output: vec![ResultContent::Text {
                text: "The tool did not answer in time.".to_owned(),
            }],
            truncated: false,
        },
        ChatStreamEvent::ToolRequested {
            seq: 8,
            message_id,
            call_id: id(12),
            server_id: None,
            tool_name: "schedule_prompt".to_owned(),
            title: "Schedule a prompt".to_owned(),
            arguments: json!({ "name": "News" }),
            needs_approval: true,
        },
        ChatStreamEvent::MessageFinished {
            seq: 9,
            message_id,
            status: MessageStatus::AwaitingApproval,
            finish_reason: Some(FinishReason::ToolCalls),
            refusal: None,
            usage: Some(usage()),
            details: Some(Box::new(details())),
        },
        ChatStreamEvent::MessageFinished {
            seq: 10,
            message_id,
            status: MessageStatus::Refused,
            finish_reason: Some(FinishReason::Refusal),
            refusal: Some(refusal),
            usage: None,
            details: None,
        },
        ChatStreamEvent::MessageFinished {
            seq: 11,
            message_id,
            status: MessageStatus::Cancelled,
            finish_reason: None,
            refusal: None,
            usage: Some(Usage::default()),
            details: Some(Box::default()),
        },
        ChatStreamEvent::Error {
            seq: 12,
            message: "The provider rejected its API key.".to_owned(),
            code: "PROVIDER_AUTH".to_owned(),
        },
        ChatStreamEvent::Done { seq: 13 },
    ]
}

fn access(fixtures: &mut Fixtures) {
    fixtures.types("Audience", &[Audience::Everyone, Audience::Selected]);
    fixtures.types("Access", &[Access::Owner, Access::Admin]);
    fixtures.types(
        "CredentialMode",
        &[CredentialMode::PerUser, CredentialMode::Shared],
    );
    fixtures.types(
        "ToolServerSharing",
        &[ToolServerSharing {
            audience: Audience::Selected,
            credentials: CredentialMode::Shared,
        }],
    );
    let tool = SharedTool {
        name: "forecast".to_owned(),
        title: Some("Forecast".to_owned()),
        description: "The forecast for a city.".to_owned(),
        mode: ToolMode::Auto,
    };
    fixtures.types(
        "SharedTool",
        &[
            tool.clone(),
            SharedTool {
                title: None,
                mode: ToolMode::Ask,
                ..tool.clone()
            },
        ],
    );
    let server = SharedToolServerResponse {
        id: id(6),
        name: "Weather".to_owned(),
        slug: "weather".to_owned(),
        transport: Transport::Http,
        auth_mode: AuthMode::Headers,
        credentials: CredentialMode::PerUser,
        enabled: true,
        tools: vec![tool],
        own_credentials: Some(KeyState::Set),
        sign_in: None,
        sign_in_expires_at: None,
    };
    let signed_in = SharedToolServerResponse {
        id: id(9),
        auth_mode: AuthMode::Oauth,
        own_credentials: None,
        sign_in: Some(SignInState::SignedIn),
        sign_in_expires_at: Some(at(9)),
        tools: Vec::new(),
        ..server.clone()
    };
    fixtures.types(
        "SharedToolServerResponse",
        &[server.clone(), signed_in.clone()],
    );
    let grant = ModelGrant {
        user_id: id(20),
        model_ids: vec![id(2), id(3)],
    };
    fixtures.types("ModelGrant", std::slice::from_ref(&grant));
    let provider_access = ProviderAccessResponse {
        audience: Audience::Selected,
        grants: vec![grant.clone()],
    };
    fixtures.types(
        "ProviderAccessResponse",
        &[
            provider_access.clone(),
            ProviderAccessResponse {
                audience: Audience::Everyone,
                grants: Vec::new(),
            },
        ],
    );
    fixtures.types(
        "ProviderAccessRequest",
        &[
            ProviderAccessRequest {
                grants: vec![grant],
            },
            ProviderAccessRequest::default(),
        ],
    );
    let server_access = ToolServerAccessResponse {
        audience: Some(Audience::Selected),
        credentials: CredentialMode::PerUser,
        user_ids: vec![id(20)],
    };
    fixtures.types(
        "ToolServerAccessResponse",
        &[
            server_access.clone(),
            ToolServerAccessResponse {
                audience: None,
                credentials: CredentialMode::Shared,
                user_ids: Vec::new(),
            },
        ],
    );
    fixtures.types(
        "ToolServerAccessRequest",
        &[
            ToolServerAccessRequest {
                audience: Some(Audience::Everyone),
                credentials: CredentialMode::Shared,
                user_ids: Vec::new(),
            },
            ToolServerAccessRequest {
                audience: Some(Audience::Selected),
                credentials: CredentialMode::PerUser,
                user_ids: vec![id(20)],
            },
        ],
    );
    let user_access = UserAccessResponse {
        model_ids: vec![id(2)],
        tool_server_ids: vec![id(6)],
    };
    fixtures.types("UserAccessResponse", std::slice::from_ref(&user_access));
    fixtures.types(
        "UserAccessRequest",
        &[
            UserAccessRequest {
                model_ids: vec![id(2)],
                tool_server_ids: vec![id(6)],
            },
            UserAccessRequest::default(),
        ],
    );
    fixtures.bodies(
        "sharedToolServerList",
        &[ListResponse {
            items: vec![server.clone(), signed_in],
            total: 2,
        }],
    );
    fixtures.bodies("sharedToolServer", &[DetailsResponse { data: server }]);
    fixtures.bodies(
        "providerAccess",
        &[DetailsResponse {
            data: provider_access,
        }],
    );
    fixtures.bodies(
        "toolServerAccess",
        &[DetailsResponse {
            data: server_access,
        }],
    );
    fixtures.bodies("userAccess", &[DetailsResponse { data: user_access }]);
}
