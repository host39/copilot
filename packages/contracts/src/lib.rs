//! Transport contracts: request and response DTOs shared by the API and the web app.
//!
//! - The API serializes these types and documents them in OpenAPI (`utoipa::ToSchema`).
//! - `cargo test -p copilot-contracts` exports TypeScript bindings to `ts/generated/`, which the
//!   Zod schemas in `ts/index.ts` must satisfy. Run `make contracts` after changing a type.
//! - Identity DTOs are rsauth's: its router adds them to the OpenAPI document, and
//!   `ts/index.ts` re-exports `@rsauth/contracts`, so this crate never depends on rsauth.
//!
//! Wire rules:
//!
//! - JSON fields are camelCase; ids are UUID strings and timestamps RFC 3339 strings.
//! - Enum values are spelled as the spec writes them: statuses, reasons, and modes in
//!   snake_case (`awaiting_approval`, `tool_limit`), part kinds and capability names in
//!   camelCase, like the fields they name (`toolCall`, `audioIn`).
//! - Responses send every field; a missing value is `null`. Request fields with a default may
//!   be left out.
//! - `PATCH` bodies change only the fields they carry; `null` clears a nullable field.
//! - Secrets (API keys, bearer tokens, header values) only go in. Responses say whether one is
//!   stored ([`KeyState`]), and `Debug` on requests prints `***`.
//!
//! This crate must not depend on core, database, adapter, rsauth, or HTTP framework crates.

pub mod access;
pub mod app;
pub mod chat;
pub mod device;
pub mod embedding;
pub mod encryption;
pub mod envelopes;
pub mod error;
pub mod events;
pub mod file;
pub mod health;
pub mod memory;
pub mod message;
pub mod model;
pub mod note;
mod patch;
pub mod plugin;
pub mod project;
pub mod provider;
pub mod retention;
pub mod schedule;
pub mod settings;
pub mod shared;
pub mod specialist;
pub mod statistics;
pub mod tool;

pub use crate::access::{
    Access, Audience, CredentialMode, ModelGrant, ProviderAccessRequest, ProviderAccessResponse,
    SharedTool, SharedToolServerResponse, ToolServerAccessRequest, ToolServerAccessResponse,
    ToolServerSharing, UserAccessRequest, UserAccessResponse,
};
pub use crate::app::{
    AppEncryption, AppEncryptionState, AppStatus, BackgroundModels, BackgroundModelsResponse,
    ConnectRequest, ConnectionRequest, ConnectionResponse, ModelChoice, NewKeyRequest,
    RecoveryKeyResponse, SearchModelChoice, UnlockRequest, UnlockWay, UnlockWayKind,
};
pub use crate::chat::{
    ApprovedTool, CallDecision, ChatAccess, ChatAccessMode, ChatListQuery, ChatResponse,
    ChatSummaryResponse, CreateChatRequest, Decision, DecisionScope, DecisionsRequest,
    ForkChatRequest, HistorySummaryResponse, SearchHitResponse, SearchQuery, SendMessageRequest,
    StreamQuery, ToolOverride, UpdateChatRequest,
};
pub use crate::device::{DeviceEvent, DeviceLinkQuery, DeviceReply, DeviceStatus, DeviceStop};
pub use crate::embedding::EmbeddingResponse;
pub use crate::encryption::{
    EncryptionPhase, EncryptionStatus, OpenRecordsRequest, OpenRequest, PlainQuery, PlainRecord,
    SealedChange, SealedQuery, SealedRecord, WriteSealedRequest, WrittenSealed,
};
pub use crate::envelopes::{DetailsResponse, ListResponse, PageResponse};
pub use crate::error::ErrorResponse;
pub use crate::events::{ChatStreamEvent, PartKind, Refusal, UserEvent};
pub use crate::file::{
    Capacity, CapacityLevel, DocumentFailure, DocumentReading, FileResponse, MoveFileRequest,
    PassageResponse, ScannedPages, UPLOAD_FIELD, UpdateFileRequest, UploadFileForm,
};
pub use crate::health::{HealthResponse, ReadyResponse};
pub use crate::memory::{
    ChatMemoryRequest, ChatMemoryResponse, CreateMemoryRequest, MemoryLevel, MemoryListQuery,
    MemoryResponse, MemorySource, UpdateMemoryRequest,
};
pub use crate::message::{
    AnswerDetails, AnswerSource, Approval, FinishReason, LitellmRouting, MessagePartDto,
    MessageResponse, MessageStatus, ResultContent, Role, ToolStatus, Usage,
};
pub use crate::model::{Capabilities, Capability, ModelResponse};
pub use crate::note::{NoteListQuery, NoteResponse, UpdateNoteRequest};
pub use crate::plugin::{
    InstallPluginRequest, NewPluginSourceRequest, PluginCatalog, PluginListing, PluginModule,
    PluginRef, PluginResponse, PluginReviewResponse, PluginSecret, PluginSourceKind,
    PluginSourceResponse, PluginSummary, PluginType, ProjectPluginRequest, ProjectPluginResponse,
    ReviewPluginRequest, UpdatePluginRequest, UpdatePluginSourceRequest, UpgradePluginRequest,
};
pub use crate::project::{
    CreateProjectRequest, ProjectDetailsResponse, ProjectListQuery, ProjectResponse,
    UpdateProjectRequest,
};
pub use crate::provider::{
    Preset, ProviderApi, ProviderKind, ProviderModel, ProviderResponse, ProviderStatus,
};
pub use crate::retention::{
    RetentionPreviewResponse, RetentionResponse, RetentionRules, RetentionRun,
};
pub use crate::schedule::{
    CreateScheduleRequest, CreatedBy, OnAsk, OnMissed, RunStatus, ScheduleListQuery,
    SchedulePreviewRequest, SchedulePreviewResponse, ScheduleResponse, ScheduleReview,
    ScheduleRunResponse, UpdateScheduleRequest,
};
pub use crate::settings::{SettingsResponse, UpdateSettingsRequest};
pub use crate::shared::{BuiltinTool, KeyState, ReasoningLevel};
pub use crate::specialist::{SpecialistRequest, SpecialistResponse, SpecialistTier};
pub use crate::statistics::{
    AnswerTotals, FullChat, StatisticsLine, StatisticsQuery, StatisticsResponse, ToolCallTotals,
};
pub use crate::tool::{
    ApprovalMode, AuthMode, CapabilitiesResponse, CreateToolServerRequest, Credentials, Features,
    OAuthClientInput, OAuthConfirmRequest, OAuthStartRequest, OAuthStartResponse, OAuthStatus,
    ServerTool, SignInState, StdioInput, StdioPatch, StdioProgram, ToolChanges, ToolMode,
    ToolServerResponse, ToolTestResponse, Transport, UpdateToolServerRequest,
};
