//! Domain layer: entities, services, repository ports, and shared errors.
//!
//! Business domains live under `src/domains/<name>/` and are re-exported here. See
//! `docs/adr/001-domain-driven-design.md` for the layout and the rules.
//!
//! This crate must not depend on HTTP, database, crypto, logging, or identity implementations.
//! Callers arrive as an [`Actor`] that `apps/api` builds from rsauth's user.

// Only pinned (see Cargo.toml): `url` uses it.
use idna_adapter as _;

pub mod domains;
pub mod ports;
pub mod shared;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

// Domains
pub use crate::domains::access::{
    Access, AccessService, Audience, CredentialMode, GrantRepository, Owners, ProviderAccess,
    ServerAccess, UserGrants, admin_only,
};
pub use crate::domains::chat::{
    AnswerDetails, Approval, ApprovedTool, CallDecision, Chat, ChatCursor, ChatFork, ChatParts,
    ChatQuery, ChatRepositories, ChatRepository, ChatService, ChatSummary, ChatUpdate, ContextHash,
    DETAIL_MAX_CHARS, Decision, DecisionScope, FileCopy, FinishReason, Folded, HistorySummary,
    HistorySummaryRepository, INTERRUPTED, MODEL_UNAVAILABLE, Message, MessagePage, MessageParts,
    MessageRange, MessageRepository, MessageStatus, NewChat, Page, Part, PreparedTurn, Rendering,
    ReportOutcome, ReportPart, ResultContent, Role, Routing, RunMode, SKIPPED, ScheduledTurn,
    SearchHit, Served, SnapshotFile, SnapshotTool, Source, Threads, ToolCallPart, ToolResultPart,
    ToolStatus, TurnContext, TurnContextRepository, TurnInput, Usage, skipped_results,
};
pub use crate::domains::conversation::{
    ChatEngine, ChatRuns, Compaction, CompactionTrigger, ContextInputs, Delegation, Draft,
    Extension, ExtensionTurn, Extensions, Offer, TurnEvent, TurnOutcome,
};
#[cfg(feature = "rag")]
pub use crate::domains::document::{
    Document, DocumentReader, DocumentRepository, DocumentService, EmbeddingGateway,
    EmbeddingModel, EmbeddingStatus, EmbeddingTarget, EmbeddingWork, Embeddings, ModelTag,
    NewEmbedding, NewScans, ScanModel, ScanRepository, ScanWork, Scans, VectorRepository,
};
pub use crate::domains::encryption::{
    EncryptionService, Missing, Outcome, Page as RecordPage, Part as RecordPart, Phase,
    PlainRecord, RecordKind, Reference, SealedChange, SealedFile, SealedQuota, SealedRecord,
    SealedRepository, SealedState,
};
pub use crate::domains::file::{
    Capacity, CapacityLevel, DocumentPage, FileKind, FileLimits, FileOwner, FileRepository,
    FileService, FileUpdate, Measured, MediaType, OCTET_STREAM, ReadFailure, Reading, StoredFile,
    StoredFileParts, served_type,
};
#[cfg(feature = "memory")]
pub use crate::domains::memory::{
    ChatMemory, Memory, MemoryParts, MemoryQuery, MemoryRepository, MemoryService, MemorySource,
    MemoryUpdate, NewMemory,
};
pub use crate::domains::note::{
    Note, NoteChanges, NoteEntry, NoteQuery, NoteRepository, NoteService,
};
pub use crate::domains::persona::{
    NewPersona, Persona, PersonaKind, PersonaParts, PersonaRepository, PersonaService,
    PersonaUpdate, Role as PersonaRole,
};
#[cfg(feature = "plugins")]
pub use crate::domains::plugin::{
    Catalog, Listed, Module, ModuleSecret, NewSource, PersonaPlugin, Plugin, PluginChoice,
    PluginFetcher, PluginKind, PluginRepository, PluginReview, PluginService, PluginSource,
    Repository, SourceKind,
};
pub use crate::domains::provider::{
    ANTHROPIC_VERSION, Capabilities, Capability, CapabilityOverrides, Connections,
    DeploymentRepository, DeploymentService, Dialect, Lock, Locks, Model, ModelParts,
    ModelRepository, ModelRule, ModelService, ModelView, NewProvider, OfferedModel, OpenAiApi,
    Preset, Price, Provider, ProviderDetails, ProviderHeaders, ProviderKind, ProviderRepository,
    ProviderService, ProviderStatus, reasoning_off_with_tools,
};
pub use crate::domains::retention::{
    Cleaned, CoveredMessages, Leftovers, Removed, Retention, RetentionPreview, RetentionRepository,
    RetentionRules, RetentionService, StoredChat,
};
#[cfg(feature = "retrieval")]
pub use crate::domains::retrieval::{
    ChatAccess, ChatAccessMode, ChatFilter, ChatPassage, ChatScope, FilePassage, Hit,
    MeaningSearch, NoteSearch, Piece, ReadFrom, Reader, RetrievalRepository, RetrievalService,
};
pub use crate::domains::schedule::{
    CreatedBy, CronRule, Firing, MODEL_REMOVED, NewSchedule, OnAsk, OnMissed, REVIEW_INSTRUCTIONS,
    REVIEW_PROMPT, RUN_DELETED, RUN_FAILED, RUN_INTERRUPTED, RUN_TIMED_OUT, Review, RunOutcome,
    RunRecord, RunStatus, START_FAILED, Schedule, ScheduleParts, SchedulePreview, SchedulePrompt,
    ScheduleQuery, ScheduleRepository, ScheduleService, ScheduleTool, ScheduleUpdate, ToolOrigin,
    cancel_target,
};
pub use crate::domains::settings::{
    SettingsRepository, SettingsService, SettingsUpdate, Switches, UserSettings,
};
#[cfg(feature = "specialists")]
pub use crate::domains::specialist::SpecialistService;
pub use crate::domains::statistics::{
    AnswerGroup, AnswerTotals, FullChat, PastAnswers, PastCalls, PastUsage, READ_STATISTICS,
    Statistics, StatisticsLine, StatisticsRepository, StatisticsService, ToolCalls,
};
pub use crate::domains::tool::{
    ALIAS_MAX_CHARS, ApprovalMode, AuthMode, CLIENT_ID_REQUIRED, CLIENT_ISSUER_CHANGED,
    CLIENT_NAME, Callback, ClientChange, ClientConfig, ClientInput, CredentialChange,
    DEVICE_OFFLINE, DeviceLinks, EffectiveTool, EffectiveTools, Held, KeyState, LinkState,
    Location, NewToolServer, Pending, SIGN_IN_UNAVAILABLE, SLUG_MAX_CHARS, STDIO_DISABLED,
    ServerOverride, Session, SignIn, SignInConfig, SignInFlow, SignInOutcome, SignInRepository,
    SignInResult, SignInStart, SignInState, Slug, StdioCommand, StdioEnv, StdioInput, StdioPolicy,
    StdioUpdate, ToolAlias, ToolCache, ToolChanges, ToolHeaders, ToolMode, ToolSelection,
    ToolServer, ToolServerDetails, ToolServerParts, ToolServerRepository, ToolServerUpdate,
    ToolService, ToolSpec, ToolTest, Transport, UnavailableServer, issuer_tag, offered, offline,
};
// Ports (interfaces implemented by adapters in other crates)
pub use crate::ports::accounts::Accounts;
pub use crate::ports::clock::{Clock, SystemClock};
pub use crate::ports::llm_gateway::{
    AudioOut, Deployment, ImageOut, LlmEvent, LlmGateway, LlmMessage, LlmPart, LlmRequest,
    ModelTarget, PartKind, ProviderTarget, Refusal, RemoteModel, ReportedCapabilities,
};
pub use crate::ports::logger::LogLevel;
pub use crate::ports::secret_cipher::{SECRET_UNREADABLE, SealContext, SecretCipher, unreadable};
pub use crate::ports::tool_auth::{
    AccessTokens, AuthServer, ClientAuth, Discovery, Grant, OAUTH_BLOCKED, OAUTH_DISCOVERY,
    OAUTH_FAILED, OAUTH_REGISTRATION, OAUTH_REJECTED, OAuthClient, Registration, SIGN_IN_REQUIRED,
    TokenRequest, TokenSet, TokenSource, ToolAuth,
};
pub use crate::ports::tool_host::{
    RemoteTool, SpawnCheck, SpawnGate, StdioLaunch, TOOL_TIMEOUT, TOOL_UNKNOWN, Target,
    ToolContent, ToolEndpoint, ToolHost, ToolListing, ToolOutput, ToolSession,
};
pub use crate::ports::turn_sink::TurnSink;
pub use crate::ports::worker::{InlineWorker, Job, Worker, offload};
// Shared types
pub use crate::shared::actor::Actor;
pub use crate::shared::base_url::BaseUrl;
pub use crate::shared::builtin_tool::BuiltinTool;
pub use crate::shared::caps::{CapError, cap_events, read_capped};
pub use crate::shared::constants::{DEFAULT_PAGE_SIZE, SIGN_IN_FLOW_SECS};
pub use crate::shared::errors::{BoxError, Context, DomainError, DomainResult};
pub use crate::shared::ids::{
    CallId, ChatId, FileId, MemoryId, MessageId, ModelId, NoteId, PersonaId, PluginId,
    PluginSourceId, ProviderId, ScheduleId, ToolServerId, UserId,
};
pub use crate::shared::net::{
    AddressClass, Blocked, NetworkScope, Outbound, PrivateNetwork, classify, is_allowed,
    is_allowed_plaintext,
};
pub use crate::shared::reasoning::ReasoningLevel;
pub use crate::shared::secret::Secret;
pub use crate::shared::tags::{TAGS_HEADER, Tags};
pub use crate::shared::types::Environment;
