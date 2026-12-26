// Zod schemas for the API contracts. The Rust structs in `packages/contracts/src/` are the source
// of truth: `make contracts` regenerates the types in `ts/generated/`, and each schema below must
// satisfy its generated type, so drift fails `make check`.
//
// Identity DTOs come from rsauth. `@rsauth/contracts` is pinned to the same commit as the
// `rsauth` crate (bump both together) and re-exported here, so `apps/web` imports only
// `@copilot/contracts`. Names defined in this file take precedence over the re-export: the shared
// envelopes, `errorResponseSchema`, and `REQUEST_ID_HEADER` match rsauth's (see
// `test/auth.test.ts`).
//
// Response schemas mirror what the server sends (every field, `null` for a missing value).
// Request schemas accept what the server accepts; the server stays the authority on rules and
// answers `400 VALIDATION_ERROR` with the failing `field`.

export * from "@rsauth/contracts";

import type { Access } from "@contracts/generated/Access";
import type { AnswerDetails } from "@contracts/generated/AnswerDetails";
import type { AnswerSource } from "@contracts/generated/AnswerSource";
import type { AnswerTotals } from "@contracts/generated/AnswerTotals";
import type { AppEncryption } from "@contracts/generated/AppEncryption";
import type { AppEncryptionState } from "@contracts/generated/AppEncryptionState";
import type { Approval } from "@contracts/generated/Approval";
import type { ApprovalMode } from "@contracts/generated/ApprovalMode";
import type { ApprovedTool } from "@contracts/generated/ApprovedTool";
import type { AppStatus } from "@contracts/generated/AppStatus";
import type { Audience } from "@contracts/generated/Audience";
import type { AuthMode } from "@contracts/generated/AuthMode";
import type { BackgroundModels } from "@contracts/generated/BackgroundModels";
import type { BackgroundModelsResponse } from "@contracts/generated/BackgroundModelsResponse";
import type { BuiltinTool } from "@contracts/generated/BuiltinTool";
import type { CallDecision } from "@contracts/generated/CallDecision";
import type { Capabilities } from "@contracts/generated/Capabilities";
import type { CapabilitiesResponse } from "@contracts/generated/CapabilitiesResponse";
import type { Capability } from "@contracts/generated/Capability";
import type { Capacity } from "@contracts/generated/Capacity";
import type { CapacityLevel } from "@contracts/generated/CapacityLevel";
import type { ChatAccess } from "@contracts/generated/ChatAccess";
import type { ChatAccessMode } from "@contracts/generated/ChatAccessMode";
import type { ChatListQuery } from "@contracts/generated/ChatListQuery";
import type { ChatMemoryRequest } from "@contracts/generated/ChatMemoryRequest";
import type { ChatMemoryResponse } from "@contracts/generated/ChatMemoryResponse";
import type { ChatResponse } from "@contracts/generated/ChatResponse";
import type { ChatStreamEvent } from "@contracts/generated/ChatStreamEvent";
import type { ChatSummaryResponse } from "@contracts/generated/ChatSummaryResponse";
import type { ConnectionRequest } from "@contracts/generated/ConnectionRequest";
import type { ConnectionResponse } from "@contracts/generated/ConnectionResponse";
import type { ConnectRequest } from "@contracts/generated/ConnectRequest";
import type { CreateChatRequest } from "@contracts/generated/CreateChatRequest";
import type { CreatedBy } from "@contracts/generated/CreatedBy";
import type { CreateMemoryRequest } from "@contracts/generated/CreateMemoryRequest";
import type { CreatePersonaRequest } from "@contracts/generated/CreatePersonaRequest";
import type { CreateScheduleRequest } from "@contracts/generated/CreateScheduleRequest";
import type { CreateToolServerRequest } from "@contracts/generated/CreateToolServerRequest";
import type { CredentialMode } from "@contracts/generated/CredentialMode";
import type { Credentials } from "@contracts/generated/Credentials";
import type { Decision } from "@contracts/generated/Decision";
import type { DecisionScope } from "@contracts/generated/DecisionScope";
import type { DecisionsRequest } from "@contracts/generated/DecisionsRequest";
import type { DeviceEvent } from "@contracts/generated/DeviceEvent";
import type { DeviceLinkQuery } from "@contracts/generated/DeviceLinkQuery";
import type { DeviceReply } from "@contracts/generated/DeviceReply";
import type { DeviceStatus } from "@contracts/generated/DeviceStatus";
import type { DeviceStop } from "@contracts/generated/DeviceStop";
import type { DocumentFailure } from "@contracts/generated/DocumentFailure";
import type { DocumentReading } from "@contracts/generated/DocumentReading";
import type { EmbeddingResponse } from "@contracts/generated/EmbeddingResponse";
import type { EncryptionPhase } from "@contracts/generated/EncryptionPhase";
import type { EncryptionStatus } from "@contracts/generated/EncryptionStatus";
import type { ErrorResponse } from "@contracts/generated/ErrorResponse";
import type { Features } from "@contracts/generated/Features";
import type { FileResponse } from "@contracts/generated/FileResponse";
import type { FinishReason } from "@contracts/generated/FinishReason";
import type { ForkChatRequest } from "@contracts/generated/ForkChatRequest";
import type { FullChat } from "@contracts/generated/FullChat";
import type { HealthResponse } from "@contracts/generated/HealthResponse";
import type { HistorySummaryResponse } from "@contracts/generated/HistorySummaryResponse";
import type { InstallPluginRequest } from "@contracts/generated/InstallPluginRequest";
import type { KeyState } from "@contracts/generated/KeyState";
import type { LitellmRouting } from "@contracts/generated/LitellmRouting";
import type { MemoryLevel } from "@contracts/generated/MemoryLevel";
import type { MemoryListQuery } from "@contracts/generated/MemoryListQuery";
import type { MemoryResponse } from "@contracts/generated/MemoryResponse";
import type { MemorySource } from "@contracts/generated/MemorySource";
import type { MessageListQuery } from "@contracts/generated/MessageListQuery";
import type { MessageListResponse } from "@contracts/generated/MessageListResponse";
import type { MessagePartDto } from "@contracts/generated/MessagePartDto";
import type { MessageResponse } from "@contracts/generated/MessageResponse";
import type { MessageStatus } from "@contracts/generated/MessageStatus";
import type { ModelChoice } from "@contracts/generated/ModelChoice";
import type { ModelGrant } from "@contracts/generated/ModelGrant";
import type { ModelResponse } from "@contracts/generated/ModelResponse";
import type { MoveFileRequest } from "@contracts/generated/MoveFileRequest";
import type { NewKeyRequest } from "@contracts/generated/NewKeyRequest";
import type { NewPluginSourceRequest } from "@contracts/generated/NewPluginSourceRequest";
import type { NoteListQuery } from "@contracts/generated/NoteListQuery";
import type { NoteResponse } from "@contracts/generated/NoteResponse";
import type { OAuthClientInput } from "@contracts/generated/OAuthClientInput";
import type { OAuthConfirmRequest } from "@contracts/generated/OAuthConfirmRequest";
import type { OAuthStartRequest } from "@contracts/generated/OAuthStartRequest";
import type { OAuthStartResponse } from "@contracts/generated/OAuthStartResponse";
import type { OAuthStatus } from "@contracts/generated/OAuthStatus";
import type { OnAsk } from "@contracts/generated/OnAsk";
import type { OnMissed } from "@contracts/generated/OnMissed";
import type { PartKind } from "@contracts/generated/PartKind";
import type { PassageResponse } from "@contracts/generated/PassageResponse";
import type { PersonaDetailsResponse } from "@contracts/generated/PersonaDetailsResponse";
import type { PersonaKind } from "@contracts/generated/PersonaKind";
import type { PersonaPluginRequest } from "@contracts/generated/PersonaPluginRequest";
import type { PersonaPluginResponse } from "@contracts/generated/PersonaPluginResponse";
import type { PersonaResponse } from "@contracts/generated/PersonaResponse";
import type { PluginCatalog } from "@contracts/generated/PluginCatalog";
import type { PluginListing } from "@contracts/generated/PluginListing";
import type { PluginModule } from "@contracts/generated/PluginModule";
import type { PluginRef } from "@contracts/generated/PluginRef";
import type { PluginResponse } from "@contracts/generated/PluginResponse";
import type { PluginReviewResponse } from "@contracts/generated/PluginReviewResponse";
import type { PluginSecret } from "@contracts/generated/PluginSecret";
import type { PluginSourceKind } from "@contracts/generated/PluginSourceKind";
import type { PluginSourceResponse } from "@contracts/generated/PluginSourceResponse";
import type { PluginSummary } from "@contracts/generated/PluginSummary";
import type { PluginType } from "@contracts/generated/PluginType";
import type { Preset } from "@contracts/generated/Preset";
import type { ProviderAccessRequest } from "@contracts/generated/ProviderAccessRequest";
import type { ProviderAccessResponse } from "@contracts/generated/ProviderAccessResponse";
import type { ProviderApi } from "@contracts/generated/ProviderApi";
import type { ProviderKind } from "@contracts/generated/ProviderKind";
import type { ProviderModel } from "@contracts/generated/ProviderModel";
import type { ProviderResponse } from "@contracts/generated/ProviderResponse";
import type { ProviderStatus } from "@contracts/generated/ProviderStatus";
import type { ReadyResponse } from "@contracts/generated/ReadyResponse";
import type { ReasoningLevel } from "@contracts/generated/ReasoningLevel";
import type { RecoveryKeyResponse } from "@contracts/generated/RecoveryKeyResponse";
import type { Refusal } from "@contracts/generated/Refusal";
import type { ReportOutcome } from "@contracts/generated/ReportOutcome";
import type { ResultContent } from "@contracts/generated/ResultContent";
import type { RetentionPreviewResponse } from "@contracts/generated/RetentionPreviewResponse";
import type { RetentionResponse } from "@contracts/generated/RetentionResponse";
import type { RetentionRules } from "@contracts/generated/RetentionRules";
import type { RetentionRun } from "@contracts/generated/RetentionRun";
import type { ReviewPluginRequest } from "@contracts/generated/ReviewPluginRequest";
import type { ReviewToolServerRequest } from "@contracts/generated/ReviewToolServerRequest";
import type { Role } from "@contracts/generated/Role";
import type { RunStatus } from "@contracts/generated/RunStatus";
import type { ScannedPages } from "@contracts/generated/ScannedPages";
import type { ScheduleListQuery } from "@contracts/generated/ScheduleListQuery";
import type { SchedulePreviewRequest } from "@contracts/generated/SchedulePreviewRequest";
import type { SchedulePreviewResponse } from "@contracts/generated/SchedulePreviewResponse";
import type { ScheduleResponse } from "@contracts/generated/ScheduleResponse";
import type { ScheduleReview } from "@contracts/generated/ScheduleReview";
import type { ScheduleRunResponse } from "@contracts/generated/ScheduleRunResponse";
import type { SearchHitResponse } from "@contracts/generated/SearchHitResponse";
import type { SearchModelChoice } from "@contracts/generated/SearchModelChoice";
import type { SearchQuery } from "@contracts/generated/SearchQuery";
import type { SendMessageRequest } from "@contracts/generated/SendMessageRequest";
import type { ServerTool } from "@contracts/generated/ServerTool";
import type { SettingsResponse } from "@contracts/generated/SettingsResponse";
import type { SharedTool } from "@contracts/generated/SharedTool";
import type { SharedToolServerResponse } from "@contracts/generated/SharedToolServerResponse";
import type { SignInState } from "@contracts/generated/SignInState";
import type { StatisticsLine } from "@contracts/generated/StatisticsLine";
import type { StatisticsQuery } from "@contracts/generated/StatisticsQuery";
import type { StatisticsResponse } from "@contracts/generated/StatisticsResponse";
import type { StdioInput } from "@contracts/generated/StdioInput";
import type { StdioPatch } from "@contracts/generated/StdioPatch";
import type { StdioProgram } from "@contracts/generated/StdioProgram";
import type { StreamQuery } from "@contracts/generated/StreamQuery";
import type { ToolCallTotals } from "@contracts/generated/ToolCallTotals";
import type { ToolChanges } from "@contracts/generated/ToolChanges";
import type { ToolMode } from "@contracts/generated/ToolMode";
import type { ToolOverride } from "@contracts/generated/ToolOverride";
import type { ToolServerAccessRequest } from "@contracts/generated/ToolServerAccessRequest";
import type { ToolServerAccessResponse } from "@contracts/generated/ToolServerAccessResponse";
import type { ToolServerResponse } from "@contracts/generated/ToolServerResponse";
import type { ToolServerSharing } from "@contracts/generated/ToolServerSharing";
import type { ToolStatus } from "@contracts/generated/ToolStatus";
import type { ToolTestResponse } from "@contracts/generated/ToolTestResponse";
import type { Transport } from "@contracts/generated/Transport";
import type { UnlockRequest } from "@contracts/generated/UnlockRequest";
import type { UnlockWay } from "@contracts/generated/UnlockWay";
import type { UnlockWayKind } from "@contracts/generated/UnlockWayKind";
import type { UpdateChatRequest } from "@contracts/generated/UpdateChatRequest";
import type { UpdateFileRequest } from "@contracts/generated/UpdateFileRequest";
import type { UpdateMemoryRequest } from "@contracts/generated/UpdateMemoryRequest";
import type { UpdateNoteRequest } from "@contracts/generated/UpdateNoteRequest";
import type { UpdatePersonaRequest } from "@contracts/generated/UpdatePersonaRequest";
import type { UpdatePluginRequest } from "@contracts/generated/UpdatePluginRequest";
import type { UpdatePluginSourceRequest } from "@contracts/generated/UpdatePluginSourceRequest";
import type { UpdateScheduleRequest } from "@contracts/generated/UpdateScheduleRequest";
import type { UpdateSettingsRequest } from "@contracts/generated/UpdateSettingsRequest";
import type { UpdateToolServerRequest } from "@contracts/generated/UpdateToolServerRequest";
import type { UpgradePluginRequest } from "@contracts/generated/UpgradePluginRequest";
import type { Usage } from "@contracts/generated/Usage";
import type { UserAccessRequest } from "@contracts/generated/UserAccessRequest";
import type { UserAccessResponse } from "@contracts/generated/UserAccessResponse";
import type { UserEvent } from "@contracts/generated/UserEvent";
import { z } from "zod";

export type { Access } from "@contracts/generated/Access";
export type { AnswerDetails } from "@contracts/generated/AnswerDetails";
export type { AnswerSource } from "@contracts/generated/AnswerSource";
export type { AnswerTotals } from "@contracts/generated/AnswerTotals";
export type { AppEncryption } from "@contracts/generated/AppEncryption";
export type { AppEncryptionState } from "@contracts/generated/AppEncryptionState";
export type { Approval } from "@contracts/generated/Approval";
export type { ApprovalMode } from "@contracts/generated/ApprovalMode";
export type { ApprovedTool } from "@contracts/generated/ApprovedTool";
export type { AppStatus } from "@contracts/generated/AppStatus";
export type { Audience } from "@contracts/generated/Audience";
export type { AuthMode } from "@contracts/generated/AuthMode";
export type { BackgroundModels } from "@contracts/generated/BackgroundModels";
export type { BackgroundModelsResponse } from "@contracts/generated/BackgroundModelsResponse";
export type { BuiltinTool } from "@contracts/generated/BuiltinTool";
export type { CallDecision } from "@contracts/generated/CallDecision";
export type { Capabilities } from "@contracts/generated/Capabilities";
export type { CapabilitiesResponse } from "@contracts/generated/CapabilitiesResponse";
export type { Capability } from "@contracts/generated/Capability";
export type { Capacity } from "@contracts/generated/Capacity";
export type { CapacityLevel } from "@contracts/generated/CapacityLevel";
export type { ChatAccess } from "@contracts/generated/ChatAccess";
export type { ChatAccessMode } from "@contracts/generated/ChatAccessMode";
export type { ChatListQuery } from "@contracts/generated/ChatListQuery";
export type { ChatMemoryResponse } from "@contracts/generated/ChatMemoryResponse";
export type { ChatResponse } from "@contracts/generated/ChatResponse";
export type { ChatStreamEvent } from "@contracts/generated/ChatStreamEvent";
export type { ChatSummaryResponse } from "@contracts/generated/ChatSummaryResponse";
export type { ConnectionRequest } from "@contracts/generated/ConnectionRequest";
export type { ConnectionResponse } from "@contracts/generated/ConnectionResponse";
export type { ConnectRequest } from "@contracts/generated/ConnectRequest";
export type { CreateChatRequest } from "@contracts/generated/CreateChatRequest";
export type { CreatedBy } from "@contracts/generated/CreatedBy";
export type { CreateMemoryRequest } from "@contracts/generated/CreateMemoryRequest";
export type { CreatePersonaRequest } from "@contracts/generated/CreatePersonaRequest";
export type { CreateScheduleRequest } from "@contracts/generated/CreateScheduleRequest";
export type { CreateToolServerRequest } from "@contracts/generated/CreateToolServerRequest";
export type { CredentialMode } from "@contracts/generated/CredentialMode";
export type { Credentials } from "@contracts/generated/Credentials";
export type { Decision } from "@contracts/generated/Decision";
export type { DecisionScope } from "@contracts/generated/DecisionScope";
export type { DecisionsRequest } from "@contracts/generated/DecisionsRequest";
export type { DetailsResponse } from "@contracts/generated/DetailsResponse";
export type { DeviceEvent } from "@contracts/generated/DeviceEvent";
export type { DeviceLinkQuery } from "@contracts/generated/DeviceLinkQuery";
export type { DeviceReply } from "@contracts/generated/DeviceReply";
export type { DeviceStatus } from "@contracts/generated/DeviceStatus";
export type { DeviceStop } from "@contracts/generated/DeviceStop";
export type { DocumentFailure } from "@contracts/generated/DocumentFailure";
export type { DocumentReading } from "@contracts/generated/DocumentReading";
export type { EmbeddingResponse } from "@contracts/generated/EmbeddingResponse";
export type { EncryptionPhase } from "@contracts/generated/EncryptionPhase";
export type { EncryptionStatus } from "@contracts/generated/EncryptionStatus";
export type { ErrorResponse } from "@contracts/generated/ErrorResponse";
export type { Features } from "@contracts/generated/Features";
export type { FileResponse } from "@contracts/generated/FileResponse";
export type { FinishReason } from "@contracts/generated/FinishReason";
export type { ForkChatRequest } from "@contracts/generated/ForkChatRequest";
export type { FullChat } from "@contracts/generated/FullChat";
export type { HealthResponse } from "@contracts/generated/HealthResponse";
export type { HistorySummaryResponse } from "@contracts/generated/HistorySummaryResponse";
export type { InstallPluginRequest } from "@contracts/generated/InstallPluginRequest";
export type { KeyState } from "@contracts/generated/KeyState";
export type { ListResponse } from "@contracts/generated/ListResponse";
export type { LitellmRouting } from "@contracts/generated/LitellmRouting";
export type { MemoryListQuery } from "@contracts/generated/MemoryListQuery";
export type { MemoryResponse } from "@contracts/generated/MemoryResponse";
export type { MemorySource } from "@contracts/generated/MemorySource";
export type { MessageListQuery } from "@contracts/generated/MessageListQuery";
export type { MessageListResponse } from "@contracts/generated/MessageListResponse";
export type { MessagePartDto } from "@contracts/generated/MessagePartDto";
export type { MessageResponse } from "@contracts/generated/MessageResponse";
export type { MessageStatus } from "@contracts/generated/MessageStatus";
export type { ModelChoice } from "@contracts/generated/ModelChoice";
export type { ModelGrant } from "@contracts/generated/ModelGrant";
export type { ModelResponse } from "@contracts/generated/ModelResponse";
export type { MoveFileRequest } from "@contracts/generated/MoveFileRequest";
export type { NewKeyRequest } from "@contracts/generated/NewKeyRequest";
export type { NewPluginSourceRequest } from "@contracts/generated/NewPluginSourceRequest";
export type { NoteListQuery } from "@contracts/generated/NoteListQuery";
export type { NoteResponse } from "@contracts/generated/NoteResponse";
export type { OAuthClientInput } from "@contracts/generated/OAuthClientInput";
export type { OAuthConfirmRequest } from "@contracts/generated/OAuthConfirmRequest";
export type { OAuthStartRequest } from "@contracts/generated/OAuthStartRequest";
export type { OAuthStartResponse } from "@contracts/generated/OAuthStartResponse";
export type { OAuthStatus } from "@contracts/generated/OAuthStatus";
export type { OnAsk } from "@contracts/generated/OnAsk";
export type { OnMissed } from "@contracts/generated/OnMissed";
export type { PageResponse } from "@contracts/generated/PageResponse";
export type { PartKind } from "@contracts/generated/PartKind";
export type { PassageResponse } from "@contracts/generated/PassageResponse";
export type { PersonaDetailsResponse } from "@contracts/generated/PersonaDetailsResponse";
export type { PersonaKind } from "@contracts/generated/PersonaKind";
export type { PersonaPluginResponse } from "@contracts/generated/PersonaPluginResponse";
export type { PersonaResponse } from "@contracts/generated/PersonaResponse";
export type { PluginCatalog } from "@contracts/generated/PluginCatalog";
export type { PluginListing } from "@contracts/generated/PluginListing";
export type { PluginModule } from "@contracts/generated/PluginModule";
export type { PluginRef } from "@contracts/generated/PluginRef";
export type { PluginResponse } from "@contracts/generated/PluginResponse";
export type { PluginReviewResponse } from "@contracts/generated/PluginReviewResponse";
export type { PluginSecret } from "@contracts/generated/PluginSecret";
export type { PluginSourceKind } from "@contracts/generated/PluginSourceKind";
export type { PluginSourceResponse } from "@contracts/generated/PluginSourceResponse";
export type { PluginSummary } from "@contracts/generated/PluginSummary";
export type { PluginType } from "@contracts/generated/PluginType";
export type { Preset } from "@contracts/generated/Preset";
export type { ProviderAccessRequest } from "@contracts/generated/ProviderAccessRequest";
export type { ProviderAccessResponse } from "@contracts/generated/ProviderAccessResponse";
export type { ProviderApi } from "@contracts/generated/ProviderApi";
export type { ProviderKind } from "@contracts/generated/ProviderKind";
export type { ProviderModel } from "@contracts/generated/ProviderModel";
export type { ProviderResponse } from "@contracts/generated/ProviderResponse";
export type { ProviderStatus } from "@contracts/generated/ProviderStatus";
export type { ReadyResponse } from "@contracts/generated/ReadyResponse";
export type { ReasoningLevel } from "@contracts/generated/ReasoningLevel";
export type { RecoveryKeyResponse } from "@contracts/generated/RecoveryKeyResponse";
export type { Refusal } from "@contracts/generated/Refusal";
export type { ReportOutcome } from "@contracts/generated/ReportOutcome";
export type { ResultContent } from "@contracts/generated/ResultContent";
export type { RetentionPreviewResponse } from "@contracts/generated/RetentionPreviewResponse";
export type { RetentionResponse } from "@contracts/generated/RetentionResponse";
export type { RetentionRules } from "@contracts/generated/RetentionRules";
export type { RetentionRun } from "@contracts/generated/RetentionRun";
export type { ReviewPluginRequest } from "@contracts/generated/ReviewPluginRequest";
export type { ReviewToolServerRequest } from "@contracts/generated/ReviewToolServerRequest";
export type { Role } from "@contracts/generated/Role";
export type { RunStatus } from "@contracts/generated/RunStatus";
export type { ScannedPages } from "@contracts/generated/ScannedPages";
export type { ScheduleListQuery } from "@contracts/generated/ScheduleListQuery";
export type { SchedulePreviewRequest } from "@contracts/generated/SchedulePreviewRequest";
export type { SchedulePreviewResponse } from "@contracts/generated/SchedulePreviewResponse";
export type { ScheduleResponse } from "@contracts/generated/ScheduleResponse";
export type { ScheduleReview } from "@contracts/generated/ScheduleReview";
export type { ScheduleRunResponse } from "@contracts/generated/ScheduleRunResponse";
export type { SearchHitResponse } from "@contracts/generated/SearchHitResponse";
export type { SearchModelChoice } from "@contracts/generated/SearchModelChoice";
export type { SearchQuery } from "@contracts/generated/SearchQuery";
export type { SendMessageRequest } from "@contracts/generated/SendMessageRequest";
export type { ServerTool } from "@contracts/generated/ServerTool";
export type { SettingsResponse } from "@contracts/generated/SettingsResponse";
export type { SharedTool } from "@contracts/generated/SharedTool";
export type { SharedToolServerResponse } from "@contracts/generated/SharedToolServerResponse";
export type { SignInState } from "@contracts/generated/SignInState";
export type { StatisticsLine } from "@contracts/generated/StatisticsLine";
export type { StatisticsQuery } from "@contracts/generated/StatisticsQuery";
export type { StatisticsResponse } from "@contracts/generated/StatisticsResponse";
export type { StdioInput } from "@contracts/generated/StdioInput";
export type { StdioPatch } from "@contracts/generated/StdioPatch";
export type { StdioProgram } from "@contracts/generated/StdioProgram";
export type { StreamQuery } from "@contracts/generated/StreamQuery";
export type { ToolCallTotals } from "@contracts/generated/ToolCallTotals";
export type { ToolChanges } from "@contracts/generated/ToolChanges";
export type { ToolMode } from "@contracts/generated/ToolMode";
export type { ToolOverride } from "@contracts/generated/ToolOverride";
export type { ToolServerAccessRequest } from "@contracts/generated/ToolServerAccessRequest";
export type { ToolServerAccessResponse } from "@contracts/generated/ToolServerAccessResponse";
export type { ToolServerResponse } from "@contracts/generated/ToolServerResponse";
export type { ToolServerSharing } from "@contracts/generated/ToolServerSharing";
export type { ToolStatus } from "@contracts/generated/ToolStatus";
export type { ToolTestResponse } from "@contracts/generated/ToolTestResponse";
export type { Transport } from "@contracts/generated/Transport";
export type { UnlockRequest } from "@contracts/generated/UnlockRequest";
export type { UnlockWay } from "@contracts/generated/UnlockWay";
export type { UnlockWayKind } from "@contracts/generated/UnlockWayKind";
export type { UpdateChatRequest } from "@contracts/generated/UpdateChatRequest";
export type { UpdateFileRequest } from "@contracts/generated/UpdateFileRequest";
export type { UpdateMemoryRequest } from "@contracts/generated/UpdateMemoryRequest";
export type { UpdateNoteRequest } from "@contracts/generated/UpdateNoteRequest";
export type { UpdatePersonaRequest } from "@contracts/generated/UpdatePersonaRequest";
export type { UpdateScheduleRequest } from "@contracts/generated/UpdateScheduleRequest";
export type { UpdateSettingsRequest } from "@contracts/generated/UpdateSettingsRequest";
export type { UpdateToolServerRequest } from "@contracts/generated/UpdateToolServerRequest";
export type { Usage } from "@contracts/generated/Usage";
export type { UserAccessRequest } from "@contracts/generated/UserAccessRequest";
export type { UserAccessResponse } from "@contracts/generated/UserAccessResponse";
export type { UserEvent } from "@contracts/generated/UserEvent";

export const REQUEST_ID_HEADER = "X-Request-Id";

/** The multipart field of `POST /personas/{id}/files` and `POST /chats/{id}/files`. */
export const UPLOAD_FIELD = "file";

// Envelopes and health

export const healthResponseSchema = z.object({
  status: z.string(),
}) satisfies z.ZodType<HealthResponse>;

export const readyResponseSchema = z.object({
  status: z.string(),
  database: z.string(),
}) satisfies z.ZodType<ReadyResponse>;

export const errorResponseSchema = z.object({
  error: z.string(),
  code: z.string().optional(),
  field: z.string().optional(),
  details: z.record(z.string(), z.json()).optional(),
  requestId: z.string().optional(),
}) satisfies z.ZodType<ErrorResponse>;

/** `{ items, total }` list envelope around `item`. */
export function listResponseSchema<T extends z.ZodType>(item: T) {
  return z.object({
    items: z.array(item),
    total: z.number().int().nonnegative(),
  });
}

/** `{ data }` details envelope around `data`. Pass `schema.nullable()` when absence is valid. */
export function detailsResponseSchema<T extends z.ZodType>(data: T) {
  return z.object({ data });
}

/**
 * `{ items, next }` cursor page around `item`. Pass `next` back as `cursor` for the following
 * page; it is `null` on the last page.
 */
export function pageResponseSchema<T extends z.ZodType>(item: T) {
  return z.object({
    items: z.array(item),
    next: z.string().nullable(),
  });
}

// Shared values

const id = z.uuid();
const timestamp = z.iso.datetime({ offset: true });
const count = z.number().int().nonnegative();
/** LiteLLM tags as the server stores them; the server checks the rules (`tags` field). */
const tags = z.array(z.string());

export const reasoningLevelSchema = z.enum([
  "off",
  "low",
  "medium",
  "high",
]) satisfies z.ZodType<ReasoningLevel>;

export const builtinToolSchema = z.enum(["schedules", "files"]) satisfies z.ZodType<BuiltinTool>;

export const keyStateSchema = z.enum([
  "missing",
  "set",
  "unreadable",
]) satisfies z.ZodType<KeyState>;

// Settings

export const settingsResponseSchema = z.object({
  instructions: z.string(),
  messageTokens: z.number(),
  memories: z.boolean(),
  proposeMemories: z.boolean(),
  search: z.boolean(),
  documents: z.boolean(),
  specialists: z.boolean(),
  plugins: z.boolean(),
  statistics: z.boolean(),
}) satisfies z.ZodType<SettingsResponse>;

export const updateSettingsRequestSchema = z.object({
  instructions: z.string().optional(),
  messageTokens: z.int().min(10_000).max(1_000_000).optional(),
  memories: z.boolean().optional(),
  proposeMemories: z.boolean().optional(),
  search: z.boolean().optional(),
  documents: z.boolean().optional(),
  specialists: z.boolean().optional(),
  plugins: z.boolean().optional(),
  statistics: z.boolean().optional(),
}) satisfies z.ZodType<UpdateSettingsRequest>;

// Retention

const retentionDays = z
  .int("Enter 30 to 3650 days.")
  .min(30, "Enter 30 to 3650 days.")
  .max(3650, "Enter 30 to 3650 days.");

export const retentionRulesSchema = z.object({
  messageDays: retentionDays.nullable(),
  limitMb: z
    .int("Enter 10 to 1000000 MB.")
    .min(10, "Enter 10 to 1000000 MB.")
    .max(1_000_000, "Enter 10 to 1000000 MB.")
    .nullable(),
}) satisfies z.ZodType<RetentionRules>;

export const retentionRunSchema = z.object({
  at: timestamp,
  chats: z.number().int(),
  messages: z.number().int(),
}) satisfies z.ZodType<RetentionRun>;

export const retentionResponseSchema = z.object({
  rules: retentionRulesSchema,
  startsAt: timestamp.nullable(),
  lastRun: retentionRunSchema.nullable(),
}) satisfies z.ZodType<RetentionResponse>;

export const retentionPreviewResponseSchema = z.object({
  chats: z.number().int(),
  messages: z.number().int(),
  usedBytes: z.number().int(),
}) satisfies z.ZodType<RetentionPreviewResponse>;

// Usage numbers

export const statisticsQuerySchema = z.object({
  days: z.number().int().min(1).max(365),
}) satisfies z.ZodType<StatisticsQuery>;

export const answerTotalsSchema = z.object({
  answers: z.number().int(),
  failed: z.number().int(),
  averageMs: z.number().int().nullable(),
  slowestMs: z.number().int(),
  inputTokens: z.number().int(),
  outputTokens: z.number().int(),
  cost: z.number(),
}) satisfies z.ZodType<AnswerTotals>;

export const statisticsLineSchema = z.object({
  name: z.string().nullable(),
  totals: answerTotalsSchema,
}) satisfies z.ZodType<StatisticsLine>;

export const toolCallTotalsSchema = z.object({
  name: z.string(),
  calls: z.number().int(),
  failed: z.number().int(),
}) satisfies z.ZodType<ToolCallTotals>;

export const fullChatSchema = z.object({
  id,
  title: z.string(),
  tokens: z.number().int(),
  contextWindow: z.number().int(),
}) satisfies z.ZodType<FullChat>;

export const statisticsResponseSchema = z.object({
  all: answerTotalsSchema,
  models: z.array(statisticsLineSchema),
  personas: z.array(statisticsLineSchema),
  specialists: z.array(statisticsLineSchema),
  tools: z.array(toolCallTotalsSchema),
  fullChats: z.array(fullChatSchema),
}) satisfies z.ZodType<StatisticsResponse>;

// End-to-end encryption

export const encryptionPhaseSchema = z.enum([
  "sealing",
  "sealed",
  "opening",
  "opened",
]) satisfies z.ZodType<EncryptionPhase>;

export const encryptionStatusSchema = z.object({
  kid: z.string().nullable(),
  phase: encryptionPhaseSchema.nullable(),
  version: z.number().int().nonnegative(),
}) satisfies z.ZodType<EncryptionStatus>;

// Memories

export const memorySourceSchema = z.enum(["user", "model"]) satisfies z.ZodType<MemorySource>;

export const memoryLevelSchema = z.enum(["user"]) satisfies z.ZodType<MemoryLevel>;

export const memoryResponseSchema = z.object({
  id,
  personaId: id.nullable(),
  chatId: id.nullable(),
  content: z.string(),
  source: memorySourceSchema,
  accepted: z.boolean(),
  enabled: z.boolean(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<MemoryResponse>;

export const memoryListQuerySchema = z.object({
  level: memoryLevelSchema.optional(),
  personaId: id.optional(),
  accepted: z.boolean().optional(),
  q: z.string().optional(),
}) satisfies z.ZodType<MemoryListQuery>;

export const createMemoryRequestSchema = z.object({
  content: z.string(),
  personaId: id.optional(),
}) satisfies z.ZodType<CreateMemoryRequest>;

export const updateMemoryRequestSchema = z.object({
  content: z.string().optional(),
  enabled: z.boolean().optional(),
  accept: z.boolean().optional(),
}) satisfies z.ZodType<UpdateMemoryRequest>;

export const chatMemoryResponseSchema = z.object({
  memory: memoryResponseSchema,
  enabled: z.boolean(),
}) satisfies z.ZodType<ChatMemoryResponse>;

export const chatMemoryRequestSchema = z.object({
  enabled: z.boolean(),
}) satisfies z.ZodType<ChatMemoryRequest>;

// Notes

export const noteResponseSchema = z.object({
  id,
  chatId: id,
  chatTitle: z.string(),
  personaId: id,
  chatEnded: z.boolean(),
  startsAt: timestamp,
  endsAt: timestamp,
  content: z.string(),
  createdAt: timestamp,
  correctedAt: timestamp.nullable(),
}) satisfies z.ZodType<NoteResponse>;

export const noteListQuerySchema = z.object({
  personaId: id.optional(),
  chatId: id.optional(),
  q: z.string().optional(),
  cursor: z.string().optional(),
}) satisfies z.ZodType<NoteListQuery>;

export const updateNoteRequestSchema = z.object({
  content: z.string(),
}) satisfies z.ZodType<UpdateNoteRequest>;

// Sharing

export const audienceSchema = z.enum(["everyone", "selected"]) satisfies z.ZodType<Audience>;

export const accessSchema = z.enum(["owner", "admin"]) satisfies z.ZodType<Access>;

export const credentialModeSchema = z.enum([
  "per_user",
  "shared",
]) satisfies z.ZodType<CredentialMode>;

export const toolServerSharingSchema = z.object({
  audience: audienceSchema,
  credentials: credentialModeSchema,
}) satisfies z.ZodType<ToolServerSharing>;

// Providers

export const providerKindSchema = z.enum(["openai", "anthropic"]) satisfies z.ZodType<ProviderKind>;

export const providerApiSchema = z.enum([
  "chat_completions",
  "responses",
]) satisfies z.ZodType<ProviderApi>;

export const presetSchema = z.enum([
  "openai",
  "anthropic",
  "gemini",
  "openrouter",
  "ollama",
  "custom",
]) satisfies z.ZodType<Preset>;

export const providerStatusSchema = z.object({
  checkedAt: timestamp,
  error: z.string().nullable(),
}) satisfies z.ZodType<ProviderStatus>;

export const providerModelSchema = z.object({
  id,
  remoteId: z.string(),
  displayName: z.string(),
  available: z.boolean(),
}) satisfies z.ZodType<ProviderModel>;

export const providerResponseSchema = z.object({
  id,
  key: z.string(),
  name: z.string(),
  kind: providerKindSchema,
  preset: presetSchema,
  api: providerApiSchema.nullable(),
  baseUrl: z.string(),
  hasApiKey: z.boolean(),
  headerNames: z.array(z.string()),
  tags,
  audience: audienceSchema,
  status: providerStatusSchema.nullable(),
  models: z.array(providerModelSchema),
}) satisfies z.ZodType<ProviderResponse>;

// What the Linux and Android apps answer themselves

export const appStatusSchema = z.object({
  server: z.string().nullable(),
}) satisfies z.ZodType<AppStatus>;

export const connectRequestSchema = z.object({
  server: z.string(),
}) satisfies z.ZodType<ConnectRequest>;

export const appEncryptionStateSchema = z.enum([
  "off",
  "locked",
  "unproven",
  "loading",
  "turning_on",
  "turning_off",
  "on",
]) satisfies z.ZodType<AppEncryptionState>;

export const unlockWayKindSchema = z.enum([
  "password",
  "passphrase",
  "recovery_key",
]) satisfies z.ZodType<UnlockWayKind>;

export const unlockWaySchema = z.object({
  id: z.string(),
  kind: unlockWayKindSchema,
  label: z.string(),
  stale: z.boolean(),
}) satisfies z.ZodType<UnlockWay>;

export const appEncryptionSchema = z.object({
  state: appEncryptionStateSchema,
  elsewhere: z.boolean(),
  problem: z.string().nullable(),
  unsent: count,
  remembered: z.boolean(),
  ways: z.array(unlockWaySchema),
}) satisfies z.ZodType<AppEncryption>;

export const recoveryKeyResponseSchema = z.object({
  recoveryKey: z.string(),
}) satisfies z.ZodType<RecoveryKeyResponse>;

export const newKeyRequestSchema = z.object({
  recoveryKey: z.string(),
  exportKey: z.string().optional(),
  passphrase: z.string().optional(),
}) satisfies z.ZodType<NewKeyRequest>;

export const unlockRequestSchema = z.object({
  kind: unlockWayKindSchema,
  secret: z.string(),
}) satisfies z.ZodType<UnlockRequest>;

export const connectionRequestSchema = z.object({
  name: z.string(),
  preset: presetSchema,
  kind: providerKindSchema.optional(),
  api: providerApiSchema.optional(),
  baseUrl: z.string().optional(),
  apiKey: z.string().nullable().optional(),
  headers: z.record(z.string(), z.string().nullable()),
  models: z.array(z.string()),
}) satisfies z.ZodType<ConnectionRequest>;

export const connectionResponseSchema = z.object({
  provider: providerResponseSchema,
  models: z.array(z.string()),
}) satisfies z.ZodType<ConnectionResponse>;

export const modelChoiceSchema = z.object({
  connectionId: z.string(),
  model: z.string(),
}) satisfies z.ZodType<ModelChoice>;

export const searchModelChoiceSchema = z.object({
  ...modelChoiceSchema.shape,
  queryPrefix: z.string(),
  documentPrefix: z.string(),
}) satisfies z.ZodType<SearchModelChoice>;

export const backgroundModelsSchema = z.object({
  search: searchModelChoiceSchema.nullable(),
  scans: modelChoiceSchema.nullable(),
}) satisfies z.ZodType<BackgroundModels>;

export const backgroundModelsResponseSchema = z.object({
  models: backgroundModelsSchema,
  files: count,
  error: z.string().nullable(),
}) satisfies z.ZodType<BackgroundModelsResponse>;

// Models

export const capabilitySchema = z.enum([
  "vision",
  "pdf",
  "tools",
  "audioIn",
  "audioOut",
  "imageOut",
  "imageOnly",
  "reasoning",
]) satisfies z.ZodType<Capability>;

export const capabilitiesSchema = z.object({
  vision: z.boolean(),
  pdf: z.boolean(),
  tools: z.boolean(),
  audioIn: z.boolean(),
  audioOut: z.boolean(),
  imageOut: z.boolean(),
  imageOnly: z.boolean(),
  reasoning: z.boolean(),
  reasoningLevels: z.array(reasoningLevelSchema),
  defaultReasoning: reasoningLevelSchema.nullable(),
}) satisfies z.ZodType<Capabilities>;

export const modelResponseSchema = z.object({
  id,
  providerId: id,
  providerName: z.string(),
  kind: providerKindSchema,
  preset: presetSchema,
  remoteId: z.string(),
  displayName: z.string(),
  contextWindow: count.nullable(),
  maxOutputTokens: count.nullable(),
  capabilities: capabilitiesSchema,
  reasoningOffWithTools: z.boolean(),
  isDefault: z.boolean(),
}) satisfies z.ZodType<ModelResponse>;

// Files

export const documentFailureSchema = z.enum([
  "damaged",
  "encrypted",
  "too_large",
  "too_complex",
]) satisfies z.ZodType<DocumentFailure>;

export const scannedPagesSchema = z.object({
  pages: count,
  waiting: z.boolean(),
  cost: z.number().nullable(),
}) satisfies z.ZodType<ScannedPages>;

export const documentReadingSchema = z.discriminatedUnion("state", [
  z.object({ state: z.literal("reading") }),
  z.object({
    state: z.literal("ready"),
    blankPages: count,
    scans: scannedPagesSchema.nullable(),
  }),
  z.object({ state: z.literal("failed"), reason: documentFailureSchema }),
]) satisfies z.ZodType<DocumentReading>;

export const fileResponseSchema = z.object({
  id,
  personaId: id.nullable(),
  chatId: id.nullable(),
  name: z.string(),
  mediaType: z.string(),
  sizeBytes: count,
  tokenEstimate: count,
  pageCount: count.nullable(),
  document: documentReadingSchema.nullable(),
  included: z.boolean(),
  createdAt: timestamp,
}) satisfies z.ZodType<FileResponse>;

export const passageResponseSchema = z.object({
  fileId: id,
  name: z.string(),
  part: count,
  page: count.nullable(),
  heading: z.string().nullable(),
  text: z.string(),
}) satisfies z.ZodType<PassageResponse>;

export const updateFileRequestSchema = z.object({
  name: z.string().optional(),
  included: z.boolean().optional(),
}) satisfies z.ZodType<UpdateFileRequest>;

export const moveFileRequestSchema = z.object({
  personaId: id,
}) satisfies z.ZodType<MoveFileRequest>;

export const capacityLevelSchema = z.enum([
  "unknown",
  "fits",
  "warn",
  "over",
]) satisfies z.ZodType<CapacityLevel>;

export const capacitySchema = z.object({
  used: count,
  window: count.nullable(),
  level: capacityLevelSchema,
}) satisfies z.ZodType<Capacity>;

// Personas

export const personaKindSchema = z.enum(["assistant", "agent"]) satisfies z.ZodType<PersonaKind>;

export const personaResponseSchema = z.object({
  id,
  name: z.string(),
  icon: z.string(),
  instructions: z.string(),
  defaultModelId: id.nullable(),
  reasoning: reasoningLevelSchema.nullable(),
  builtinTools: z.array(builtinToolSchema),
  toolServerIds: z.array(id),
  pinned: z.boolean(),
  kind: personaKindSchema,
  privileged: z.boolean(),
  parentId: id.nullable(),
  purpose: z.string(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<PersonaResponse>;

export const personaDetailsResponseSchema = personaResponseSchema.extend({
  capacity: capacitySchema,
}) satisfies z.ZodType<PersonaDetailsResponse>;

export const createPersonaRequestSchema = z.object({
  name: z.string(),
  icon: z.string().optional(),
  instructions: z.string().optional(),
  defaultModelId: id.optional(),
  reasoning: reasoningLevelSchema.optional(),
  builtinTools: z.array(builtinToolSchema).optional(),
  toolServerIds: z.array(id).optional(),
  pinned: z.boolean().optional(),
  kind: personaKindSchema.optional(),
  privileged: z.boolean().optional(),
  parentId: id.optional(),
  purpose: z.string().optional(),
}) satisfies z.ZodType<CreatePersonaRequest>;

export const updatePersonaRequestSchema = z.object({
  name: z.string().optional(),
  icon: z.string().optional(),
  instructions: z.string().optional(),
  defaultModelId: id.nullable().optional(),
  reasoning: reasoningLevelSchema.nullable().optional(),
  builtinTools: z.array(builtinToolSchema).optional(),
  toolServerIds: z.array(id).optional(),
  pinned: z.boolean().optional(),
  kind: personaKindSchema.optional(),
  privileged: z.boolean().optional(),
  parentId: id.nullable().optional(),
  purpose: z.string().optional(),
}) satisfies z.ZodType<UpdatePersonaRequest>;

// Tool servers

export const approvalModeSchema = z.enum(["ask", "auto"]) satisfies z.ZodType<ApprovalMode>;

export const toolModeSchema = z.enum(["off", "ask", "auto"]) satisfies z.ZodType<ToolMode>;

export const serverToolSchema = z.object({
  name: z.string(),
  title: z.string().nullable(),
  description: z.string(),
  inputSchema: z.json(),
  readOnly: z.boolean(),
}) satisfies z.ZodType<ServerTool>;

export const authModeSchema = z.enum(["none", "headers", "oauth"]) satisfies z.ZodType<AuthMode>;

export const transportSchema = z.enum([
  "http",
  "stdio",
  "device",
  "plugin",
]) satisfies z.ZodType<Transport>;

export const stdioProgramSchema = z.object({
  command: z.string(),
  args: z.array(z.string()),
  envNames: z.array(z.string()),
  env: keyStateSchema,
  cwd: z.string(),
}) satisfies z.ZodType<StdioProgram>;

export const stdioInputSchema = z.object({
  command: z.string(),
  args: z.array(z.string()).default([]),
  env: z.record(z.string(), z.string()).default({}),
  cwd: z.string().optional(),
}) satisfies z.ZodType<StdioInput>;

export const stdioPatchSchema = z.object({
  command: z.string().optional(),
  args: z.array(z.string()).optional(),
  env: z.record(z.string(), z.string()).optional(),
  cwd: z.string().optional(),
}) satisfies z.ZodType<StdioPatch>;

// Plugins

export const pluginTypeSchema = z.enum([
  "skill",
  "rule",
  "workflow",
  "mcp",
  "wasm",
]) satisfies z.ZodType<PluginType>;

export const pluginSourceKindSchema = z.enum([
  "marketplace",
  "repository",
]) satisfies z.ZodType<PluginSourceKind>;

export const pluginRefSchema = z.object({
  url: z.string(),
  ref: z.string().optional(),
}) satisfies z.ZodType<PluginRef>;

/** What a `wasm` plugin runs on the user's devices, and what it may do there. */
export const pluginSecretSchema = z.object({
  name: z.string(),
  label: z.string(),
  optional: z.boolean(),
}) satisfies z.ZodType<PluginSecret>;

export const pluginModuleSchema = z.object({
  sha256: z.string(),
  size: z.number(),
  hosts: z.array(z.string()),
  address: z.string().nullable(),
  secrets: z.array(pluginSecretSchema),
  tools: z.array(serverToolSchema),
}) satisfies z.ZodType<PluginModule>;

export const pluginListingSchema = z.object({
  key: z.string(),
  type: pluginTypeSchema,
  name: z.string(),
  description: z.string(),
  version: z.string().nullable(),
  location: z.string(),
  module: pluginModuleSchema.nullable(),
}) satisfies z.ZodType<PluginListing>;

export const pluginCatalogSchema = z.object({
  repository: pluginRefSchema,
  name: z.string(),
  plugins: z.array(pluginListingSchema),
  errors: z.array(z.string()),
}) satisfies z.ZodType<PluginCatalog>;

export const pluginSourceResponseSchema = z.object({
  id,
  kind: pluginSourceKindSchema,
  link: pluginRefSchema,
  name: z.string(),
  catalogs: z.array(pluginCatalogSchema),
  error: z.string().nullable(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<PluginSourceResponse>;

export const newPluginSourceRequestSchema = z.object({
  kind: pluginSourceKindSchema,
  link: pluginRefSchema,
  name: z.string().optional(),
}) satisfies z.ZodType<NewPluginSourceRequest>;

export const updatePluginSourceRequestSchema = z.object({
  name: z.string(),
}) satisfies z.ZodType<UpdatePluginSourceRequest>;

export const reviewPluginRequestSchema = z.object({
  sourceId: id,
  repository: pluginRefSchema,
  key: z.string(),
}) satisfies z.ZodType<ReviewPluginRequest>;

export const pluginReviewResponseSchema = z.object({
  repository: pluginRefSchema,
  plugin: pluginListingSchema,
  content: z.string(),
  digest: z.string(),
}) satisfies z.ZodType<PluginReviewResponse>;

export const installPluginRequestSchema = reviewPluginRequestSchema.extend({
  digest: z.string(),
}) satisfies z.ZodType<InstallPluginRequest>;

export const upgradePluginRequestSchema = z.object({
  digest: z.string(),
}) satisfies z.ZodType<UpgradePluginRequest>;

export const pluginSummarySchema = z.object({
  id,
  repository: pluginRefSchema,
  plugin: pluginListingSchema,
  toolServerId: id.nullable(),
  enabled: z.boolean(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<PluginSummary>;

export const pluginResponseSchema = z.object({
  plugin: pluginSummarySchema,
  content: z.string(),
  digest: z.string(),
}) satisfies z.ZodType<PluginResponse>;

export const updatePluginRequestSchema = z.object({
  enabled: z.boolean(),
}) satisfies z.ZodType<UpdatePluginRequest>;

export const personaPluginResponseSchema = z.object({
  plugin: pluginSummarySchema,
  choice: z.boolean().nullable(),
  enabled: z.boolean(),
}) satisfies z.ZodType<PersonaPluginResponse>;

export const personaPluginRequestSchema = z.object({
  choice: z.boolean().nullable(),
}) satisfies z.ZodType<PersonaPluginRequest>;

export const featuresSchema = z.object({
  memory: z.boolean(),
  retrieval: z.boolean(),
  rag: z.boolean(),
  specialists: z.boolean(),
  plugins: z.boolean(),
}) satisfies z.ZodType<Features>;

export const capabilitiesResponseSchema = z.object({
  ai: z.boolean(),
  stdioServers: z.boolean(),
  features: featuresSchema,
  embeddingService: z.string().nullable(),
  scanService: z.string().nullable(),
}) satisfies z.ZodType<CapabilitiesResponse>;

export const embeddingResponseSchema = z.object({
  service: z.string(),
  model: z.string(),
  confirmed: z.boolean(),
  files: count,
  notes: count,
  tokens: count,
  cost: z.number(),
  error: z.string().nullable(),
}) satisfies z.ZodType<EmbeddingResponse>;

export const signInStateSchema = z.enum([
  "signed_in",
  "expired",
  "needs_sign_in",
]) satisfies z.ZodType<SignInState>;

export const oauthStatusSchema = z.object({
  state: signInStateSchema,
  clientId: z.string().nullable(),
  clientSecret: keyStateSchema,
  expiresAt: timestamp.nullable(),
  redirectUri: z.string().nullable(),
}) satisfies z.ZodType<OAuthStatus>;

export const oauthConfirmRequestSchema = z.object({
  code: z.string(),
}) satisfies z.ZodType<OAuthConfirmRequest>;

export const oauthClientInputSchema = z.object({
  clientId: z.string(),
  clientSecret: z.string().optional(),
}) satisfies z.ZodType<OAuthClientInput>;

export const oauthStartRequestSchema = z.object({
  linkState: z.string().optional(),
}) satisfies z.ZodType<OAuthStartRequest>;

export const oauthStartResponseSchema = z.object({
  authorizationUrl: z.string(),
  expiresAt: timestamp,
}) satisfies z.ZodType<OAuthStartResponse>;

/** Where a `device` or a `plugin` tool server runs, and whether Copilot is open there now. */
export const deviceStatusSchema = z.object({
  name: z.string().nullable(),
  online: z.boolean(),
}) satisfies z.ZodType<DeviceStatus>;

export const deviceLinkQuerySchema = z.object({
  servers: z.string(),
}) satisfies z.ZodType<DeviceLinkQuery>;

/** One event of `GET /devices/link`. */
export const deviceEventSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("linked"), linkId: id }),
  z.object({ type: z.literal("open"), sessionId: id, serverId: id }),
  z.object({ type: z.literal("message"), sessionId: id, data: z.string() }),
  z.object({ type: z.literal("close"), sessionId: id }),
]) satisfies z.ZodType<DeviceEvent>;

export const deviceStopSchema = z.enum([
  "unknown",
  "not_found",
  "not_started",
  "exited",
]) satisfies z.ZodType<DeviceStop>;

/** `POST /devices/links/{id}/replies` */
export const deviceReplySchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("message"), sessionId: id, data: z.string() }),
  z.object({ type: z.literal("closed"), sessionId: id, reason: deviceStopSchema }),
]) satisfies z.ZodType<DeviceReply>;

export const reviewToolServerRequestSchema = z.object({
  reviewToken: z.string().min(1),
}) satisfies z.ZodType<ReviewToolServerRequest>;

export const toolServerResponseSchema = z.object({
  id,
  name: z.string(),
  slug: z.string(),
  transport: transportSchema,
  url: z.string().nullable(),
  stdio: stdioProgramSchema.nullable(),
  device: deviceStatusSchema.nullable(),
  approval: approvalModeSchema,
  toolModes: z.record(z.string(), toolModeSchema),
  enabled: z.boolean(),
  credentials: keyStateSchema,
  authMode: authModeSchema,
  oauth: oauthStatusSchema.nullable(),
  protocolVersion: z.string().nullable(),
  tools: z.array(serverToolSchema).nullable(),
  toolsFetchedAt: timestamp.nullable(),
  reviewRequired: z.boolean(),
  reviewToken: z.string().min(1),
  shared: toolServerSharingSchema.nullable(),
  access: accessSchema,
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<ToolServerResponse>;

export const createToolServerRequestSchema = z.object({
  name: z.string(),
  slug: z.string().optional(),
  transport: transportSchema.optional(),
  url: z.string().optional(),
  stdio: stdioInputSchema.optional(),
  device: z.string().optional(),
  bearer: z.string().optional(),
  headers: z.record(z.string(), z.string()).default({}),
  approval: approvalModeSchema.optional(),
  authMode: authModeSchema.optional(),
  oauthClient: oauthClientInputSchema.optional(),
}) satisfies z.ZodType<CreateToolServerRequest>;

export const credentialsSchema = z.object({
  bearer: z.string().optional(),
  headers: z.record(z.string(), z.string()).default({}),
}) satisfies z.ZodType<Credentials>;

export const updateToolServerRequestSchema = z.object({
  name: z.string().optional(),
  url: z.string().optional(),
  stdio: stdioPatchSchema.optional(),
  device: z.string().optional(),
  credentials: credentialsSchema.nullable().optional(),
  approval: approvalModeSchema.optional(),
  toolModes: z.record(z.string(), toolModeSchema).optional(),
  enabled: z.boolean().optional(),
  authMode: authModeSchema.optional(),
  oauthClient: oauthClientInputSchema.nullable().optional(),
}) satisfies z.ZodType<UpdateToolServerRequest>;

export const toolChangesSchema = z.object({
  added: z.array(z.string()),
  removed: z.array(z.string()),
  changed: z.array(z.string()),
}) satisfies z.ZodType<ToolChanges>;

export const toolTestResponseSchema = z.object({
  server: toolServerResponseSchema,
  changes: toolChangesSchema,
}) satisfies z.ZodType<ToolTestResponse>;

// Shared with the caller, and who may use what

export const sharedToolSchema = z.object({
  name: z.string(),
  title: z.string().nullable(),
  description: z.string(),
  mode: toolModeSchema,
}) satisfies z.ZodType<SharedTool>;

export const sharedToolServerResponseSchema = z.object({
  id,
  name: z.string(),
  slug: z.string(),
  transport: transportSchema,
  authMode: authModeSchema,
  credentials: credentialModeSchema,
  enabled: z.boolean(),
  tools: z.array(sharedToolSchema),
  ownCredentials: keyStateSchema.nullable(),
  signIn: signInStateSchema.nullable(),
  signInExpiresAt: timestamp.nullable(),
}) satisfies z.ZodType<SharedToolServerResponse>;

export const modelGrantSchema = z.object({
  userId: id,
  modelIds: z.array(id),
}) satisfies z.ZodType<ModelGrant>;

export const providerAccessResponseSchema = z.object({
  audience: audienceSchema,
  grants: z.array(modelGrantSchema),
}) satisfies z.ZodType<ProviderAccessResponse>;

export const providerAccessRequestSchema = z.object({
  grants: z.array(modelGrantSchema),
}) satisfies z.ZodType<ProviderAccessRequest>;

export const toolServerAccessResponseSchema = z.object({
  audience: audienceSchema.nullable(),
  credentials: credentialModeSchema,
  userIds: z.array(id),
}) satisfies z.ZodType<ToolServerAccessResponse>;

export const toolServerAccessRequestSchema = z.object({
  audience: audienceSchema.nullable(),
  credentials: credentialModeSchema,
  userIds: z.array(id).default([]),
}) satisfies z.ZodType<ToolServerAccessRequest>;

export const userAccessResponseSchema = z.object({
  modelIds: z.array(id),
  toolServerIds: z.array(id),
}) satisfies z.ZodType<UserAccessResponse>;

export const userAccessRequestSchema = z.object({
  modelIds: z.array(id).default([]),
  toolServerIds: z.array(id).default([]),
}) satisfies z.ZodType<UserAccessRequest>;

// Schedules

export const onAskSchema = z.enum(["deny", "pause"]) satisfies z.ZodType<OnAsk>;

export const onMissedSchema = z.enum(["run", "skip"]) satisfies z.ZodType<OnMissed>;

export const createdBySchema = z.enum(["user", "assistant"]) satisfies z.ZodType<CreatedBy>;

export const runStatusSchema = z.enum([
  "running",
  "ok",
  "error",
  "awaiting_approval",
  "missed",
]) satisfies z.ZodType<RunStatus>;

export const scheduleReviewSchema = z.object({
  personaIds: z.array(id),
  chatIds: z.array(id),
  tokens: count,
}) satisfies z.ZodType<ScheduleReview>;

export const scheduleResponseSchema = z.object({
  id,
  personaId: id,
  modelId: id.nullable(),
  sourceChatId: id.nullable(),
  name: z.string(),
  cron: z.string(),
  timezone: z.string(),
  description: z.string(),
  prompt: z.string(),
  reasoning: reasoningLevelSchema.nullable(),
  onAsk: onAskSchema,
  onMissed: onMissedSchema,
  createdBy: createdBySchema,
  enabled: z.boolean(),
  nextRunAt: timestamp.nullable(),
  lastRunAt: timestamp.nullable(),
  lastStatus: runStatusSchema.nullable(),
  lastError: z.string().nullable(),
  consecutiveFailures: count,
  disabledReason: z.string().nullable(),
  review: scheduleReviewSchema.nullable(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<ScheduleResponse>;

export const scheduleListQuerySchema = z.object({
  personaId: id.optional(),
}) satisfies z.ZodType<ScheduleListQuery>;

export const createScheduleRequestSchema = z.object({
  name: z.string(),
  cron: z.string(),
  timezone: z.string(),
  prompt: z.string(),
  personaId: id.optional(),
  modelId: id.optional(),
  reasoning: reasoningLevelSchema.optional(),
  onAsk: onAskSchema.optional(),
  onMissed: onMissedSchema.optional(),
  review: scheduleReviewSchema.optional(),
}) satisfies z.ZodType<CreateScheduleRequest>;

export const updateScheduleRequestSchema = z.object({
  name: z.string().optional(),
  cron: z.string().optional(),
  timezone: z.string().optional(),
  prompt: z.string().optional(),
  modelId: id.optional(),
  reasoning: reasoningLevelSchema.nullable().optional(),
  onAsk: onAskSchema.optional(),
  onMissed: onMissedSchema.optional(),
  review: scheduleReviewSchema.optional(),
  enabled: z.boolean().optional(),
}) satisfies z.ZodType<UpdateScheduleRequest>;

export const schedulePreviewRequestSchema = z.object({
  cron: z.string(),
  timezone: z.string(),
}) satisfies z.ZodType<SchedulePreviewRequest>;

export const schedulePreviewResponseSchema = z.object({
  description: z.string(),
  timezone: z.string(),
  nextRuns: z.array(timestamp),
}) satisfies z.ZodType<SchedulePreviewResponse>;

export const scheduleRunResponseSchema = z.object({
  chatId: id,
}) satisfies z.ZodType<ScheduleRunResponse>;

// Messages

export const roleSchema = z.enum(["user", "assistant", "tool"]) satisfies z.ZodType<Role>;

export const messageStatusSchema = z.enum([
  "streaming",
  "complete",
  "awaiting_approval",
  "cancelled",
  "error",
  "refused",
]) satisfies z.ZodType<MessageStatus>;

export const finishReasonSchema = z.enum([
  "stop",
  "tool_calls",
  "length",
  "refusal",
  "error",
  "other",
  "tool_limit",
]) satisfies z.ZodType<FinishReason>;

export const toolStatusSchema = z.enum([
  "ok",
  "error",
  "denied",
  "cancelled",
  "timeout",
]) satisfies z.ZodType<ToolStatus>;

export const approvalSchema = z.enum([
  "auto",
  "pending",
  "approved",
  "denied",
]) satisfies z.ZodType<Approval>;

export const usageSchema = z.object({
  inputTokens: count.nullable(),
  outputTokens: count.nullable(),
  reasoningTokens: count.nullable(),
  cacheReadTokens: count.nullable(),
  cacheWriteTokens: count.nullable(),
}) satisfies z.ZodType<Usage>;

export const litellmRoutingSchema = z.object({
  callId: z.string().nullable(),
  modelId: z.string().nullable(),
  modelApiBase: z.string().nullable(),
  modelGroup: z.string().nullable(),
  routedTo: z.string().nullable(),
  attemptedFallbacks: count.nullable(),
  attemptedRetries: count.nullable(),
  fallbackReason: z.string().nullable(),
  overheadMs: z.number().nullable(),
  durationMs: z.number().nullable(),
}) satisfies z.ZodType<LitellmRouting>;

export const answerSourceSchema = z.object({
  reference: z.string(),
  fileId: id,
  name: z.string(),
  part: count,
  page: count.nullable(),
  heading: z.string().nullable(),
  scanned: z.boolean(),
}) satisfies z.ZodType<AnswerSource>;

export const answerDetailsSchema = z.object({
  requestedModel: z.string().nullable(),
  servedModel: z.string().nullable(),
  apiBase: z.string().nullable(),
  tags: tags.nullable(),
  memories: z.array(id),
  sources: z.array(answerSourceSchema),
  firstTokenMs: count.nullable(),
  totalMs: count.nullable(),
  cost: z.number().nullable(),
  costEstimated: z.boolean(),
  litellm: litellmRoutingSchema.nullable(),
}) satisfies z.ZodType<AnswerDetails>;

export const resultContentSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("text"), text: z.string() }),
  z.object({ type: z.literal("image"), fileId: id }),
  z.object({ type: z.literal("file"), fileId: id, name: z.string() }),
]) satisfies z.ZodType<ResultContent>;

export const reportOutcomeSchema = z.enum([
  "done",
  "awaiting_approval",
  "failed",
]) satisfies z.ZodType<ReportOutcome>;

export const messagePartSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("text"), text: z.string() }),
  z.object({ type: z.literal("file"), fileId: id, name: z.string(), mediaType: z.string() }),
  z.object({
    type: z.literal("audio"),
    fileId: id,
    format: z.string(),
    transcript: z.string().nullable(),
    durationMs: count.nullable(),
  }),
  z.object({ type: z.literal("reasoning"), text: z.string() }),
  z.object({
    type: z.literal("toolCall"),
    callId: id,
    serverId: id.nullable(),
    toolName: z.string(),
    arguments: z.json(),
    complete: z.boolean(),
    approval: approvalSchema,
    denyReason: z.string().nullable(),
  }),
  z.object({
    type: z.literal("toolResult"),
    callId: id,
    status: toolStatusSchema,
    isError: z.boolean(),
    content: z.array(resultContentSchema),
    truncated: z.boolean(),
  }),
  z.object({
    type: z.literal("report"),
    title: z.string(),
    chatId: id,
    outcome: reportOutcomeSchema,
  }),
]) satisfies z.ZodType<MessagePartDto>;

export const messageResponseSchema = z.object({
  id,
  chatId: id,
  role: roleSchema,
  status: messageStatusSchema,
  finishReason: finishReasonSchema.nullable(),
  modelId: id.nullable(),
  parts: z.array(messagePartSchema),
  usage: usageSchema.nullable(),
  details: answerDetailsSchema.nullable(),
  error: z.string().nullable(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<MessageResponse>;

// Chats and search

export const toolOverrideSchema = z.object({
  serverId: id,
  enabled: z.boolean(),
}) satisfies z.ZodType<ToolOverride>;

export const approvedToolSchema = z.object({
  serverId: id,
  name: z.string(),
}) satisfies z.ZodType<ApprovedTool>;

export const chatResponseSchema = z.object({
  id,
  personaId: id,
  modelId: id.nullable(),
  scheduleId: id.nullable(),
  forkedFromId: id.nullable(),
  callerChatId: id.nullable(),
  title: z.string(),
  instructions: z.string(),
  reasoning: reasoningLevelSchema.nullable(),
  builtinTools: z.array(builtinToolSchema).nullable(),
  toolOverrides: z.array(toolOverrideSchema),
  approvedTools: z.array(approvedToolSchema),
  tags: tags.nullable(),
  pinned: z.boolean(),
  voiceReplies: z.boolean(),
  lastReadAt: timestamp.nullable(),
  closedAt: timestamp.nullable(),
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<ChatResponse>;

export const chatSummaryResponseSchema = z.object({
  id,
  personaId: id,
  modelId: id.nullable(),
  scheduleId: id.nullable(),
  callerChatId: id.nullable(),
  title: z.string(),
  pinned: z.boolean(),
  unread: z.boolean(),
  awaitingApproval: z.boolean(),
  closedAt: timestamp.nullable(),
  notes: count,
  createdAt: timestamp,
  updatedAt: timestamp,
}) satisfies z.ZodType<ChatSummaryResponse>;

export const chatAccessModeSchema = z.enum([
  "none",
  "selected",
  "persona",
  "account",
]) satisfies z.ZodType<ChatAccessMode>;

export const chatAccessSchema = z.object({
  mode: chatAccessModeSchema,
  chatIds: z.array(id),
}) satisfies z.ZodType<ChatAccess>;

export const messageListQuerySchema = z.object({
  before: id.optional(),
  from: id.optional(),
}) satisfies z.ZodType<MessageListQuery>;

export const messageListResponseSchema = z.object({
  items: z.array(messageResponseSchema),
  earlier: z.boolean(),
}) satisfies z.ZodType<MessageListResponse>;

export const chatListQuerySchema = z.object({
  personaId: id.optional(),
  scheduleId: id.optional(),
  pinned: z.boolean().optional(),
  scheduled: z.boolean().optional(),
  delegated: z.boolean().optional(),
  main: z.boolean().optional(),
  closed: z.boolean().optional(),
  cursor: z.string().optional(),
  limit: count.optional(),
}) satisfies z.ZodType<ChatListQuery>;

export const createChatRequestSchema = z.object({
  personaId: id.optional(),
  modelId: id.optional(),
  instructions: z.string().optional(),
  reasoning: reasoningLevelSchema.optional(),
  builtinTools: z.array(builtinToolSchema).optional(),
  toolOverrides: z.array(toolOverrideSchema).optional(),
  voiceReplies: z.boolean().optional(),
  tags: tags.optional(),
}) satisfies z.ZodType<CreateChatRequest>;

export const forkChatRequestSchema = z.object({
  messageId: id.optional(),
}) satisfies z.ZodType<ForkChatRequest>;

export const historySummaryResponseSchema = z.object({
  throughMessageId: z.string(),
  text: z.string(),
  model: z.string(),
  tokens: z.number(),
  sourceTokens: z.number(),
  inputTokens: z.number().nullable(),
  outputTokens: z.number().nullable(),
  durationMs: z.number(),
  createdAt: z.string(),
}) satisfies z.ZodType<HistorySummaryResponse>;

export const updateChatRequestSchema = z.object({
  title: z.string().optional(),
  modelId: id.nullable().optional(),
  instructions: z.string().optional(),
  reasoning: reasoningLevelSchema.nullable().optional(),
  builtinTools: z.array(builtinToolSchema).nullable().optional(),
  toolOverrides: z.array(toolOverrideSchema).optional(),
  pinned: z.boolean().optional(),
  voiceReplies: z.boolean().optional(),
  tags: tags.nullable().optional(),
}) satisfies z.ZodType<UpdateChatRequest>;

export const sendMessageRequestSchema = z.object({
  text: z.string(),
  fileIds: z.array(id).default([]),
  editFrom: id.optional(),
}) satisfies z.ZodType<SendMessageRequest>;

export const decisionSchema = z.enum(["approve", "deny"]) satisfies z.ZodType<Decision>;

export const decisionScopeSchema = z.enum(["once", "chat"]) satisfies z.ZodType<DecisionScope>;

export const callDecisionSchema = z.object({
  callId: id,
  decision: decisionSchema,
  scope: decisionScopeSchema.optional(),
  reason: z.string().optional(),
}) satisfies z.ZodType<CallDecision>;

export const decisionsRequestSchema = z.object({
  decisions: z.array(callDecisionSchema),
}) satisfies z.ZodType<DecisionsRequest>;

export const streamQuerySchema = z.object({
  after: count.optional(),
}) satisfies z.ZodType<StreamQuery>;

export const searchQuerySchema = z.object({
  q: z.string(),
  limit: count.optional(),
}) satisfies z.ZodType<SearchQuery>;

export const searchHitResponseSchema = z.object({
  chatId: id,
  chatTitle: z.string(),
  messageId: id.nullable(),
  snippet: z.string(),
}) satisfies z.ZodType<SearchHitResponse>;

// Stream events: the data of each server-sent event.

export const partKindSchema = z.enum([
  "text",
  "reasoning",
  "toolCall",
  "audio",
  "image",
]) satisfies z.ZodType<PartKind>;

export const refusalSchema = z.object({
  category: z.string().nullable(),
  explanation: z.string(),
}) satisfies z.ZodType<Refusal>;

const seq = count;

/** Every event of a chat run (`POST /chats/{id}/messages` and the other streaming routes). */
export const chatStreamEventSchema = z.discriminatedUnion("type", [
  z.object({
    type: z.literal("message.started"),
    seq,
    messageId: id,
    role: roleSchema,
    windowStartId: id.nullable(),
    unavailable: z.array(z.string()).optional(),
  }),
  z.object({
    type: z.literal("part.started"),
    seq,
    messageId: id,
    index: count,
    kind: partKindSchema,
  }),
  z.object({
    type: z.literal("text.delta"),
    seq,
    messageId: id,
    index: count,
    text: z.string(),
  }),
  z.object({
    type: z.literal("reasoning.delta"),
    seq,
    messageId: id,
    index: count,
    text: z.string(),
  }),
  z.object({
    type: z.literal("audio.delta"),
    seq,
    messageId: id,
    data: z.string(),
    format: z.string(),
  }),
  z.object({
    type: z.literal("tool.requested"),
    seq,
    messageId: id,
    callId: id,
    serverId: id.nullable(),
    toolName: z.string(),
    title: z.string(),
    arguments: z.json(),
    needsApproval: z.boolean(),
  }),
  z.object({
    type: z.literal("tool.finished"),
    seq,
    messageId: id,
    callId: id,
    status: toolStatusSchema,
    output: z.array(resultContentSchema),
    truncated: z.boolean(),
  }),
  z.object({
    type: z.literal("message.finished"),
    seq,
    messageId: id,
    status: messageStatusSchema,
    finishReason: finishReasonSchema.nullable(),
    refusal: refusalSchema.nullable(),
    usage: usageSchema.nullable(),
    details: answerDetailsSchema.nullable(),
  }),
  z.object({ type: z.literal("error"), seq, message: z.string(), code: z.string() }),
  z.object({ type: z.literal("done"), seq }),
]) satisfies z.ZodType<ChatStreamEvent>;

/** Every event of the caller's `GET /events` stream. */
export const userEventSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("chat.updated"), chatId: id }),
  z.object({ type: z.literal("run.started"), chatId: id }),
  z.object({ type: z.literal("run.finished"), chatId: id, status: messageStatusSchema }),
  z.object({ type: z.literal("approval.pending"), chatId: id, messageId: id }),
  z.object({ type: z.literal("schedule.updated"), scheduleId: id }),
]) satisfies z.ZodType<UserEvent>;

// Route bodies: the envelope of each success response.

/** `GET` and `PATCH /settings` */
export const settingsBodySchema = detailsResponseSchema(settingsResponseSchema);

export const retentionBodySchema = detailsResponseSchema(retentionResponseSchema);
export const statisticsBodySchema = detailsResponseSchema(statisticsResponseSchema);
export const retentionPreviewBodySchema = detailsResponseSchema(retentionPreviewResponseSchema);
/** `GET /chats/{id}/summary`, `POST /chats/{id}/compact` */
export const encryptionBodySchema = detailsResponseSchema(encryptionStatusSchema);
export const appBodySchema = detailsResponseSchema(appStatusSchema);
export const appEncryptionBodySchema = detailsResponseSchema(appEncryptionSchema);
export const backgroundModelsBodySchema = detailsResponseSchema(backgroundModelsResponseSchema);
export const connectionListBodySchema = listResponseSchema(connectionResponseSchema);
export const recoveryKeyBodySchema = detailsResponseSchema(recoveryKeyResponseSchema);

export const memoryListBodySchema = listResponseSchema(memoryResponseSchema);

export const memoryBodySchema = detailsResponseSchema(memoryResponseSchema);

export const chatMemoryListBodySchema = listResponseSchema(chatMemoryResponseSchema);

export const notePageBodySchema = pageResponseSchema(noteResponseSchema);

export const noteBodySchema = detailsResponseSchema(noteResponseSchema);

export const chatAccessBodySchema = detailsResponseSchema(chatAccessSchema);

export const pluginSourceBodySchema = detailsResponseSchema(pluginSourceResponseSchema);

export const pluginSourceListBodySchema = listResponseSchema(pluginSourceResponseSchema);

export const pluginReviewBodySchema = detailsResponseSchema(pluginReviewResponseSchema);

export const pluginSummaryBodySchema = detailsResponseSchema(pluginSummarySchema);

export const pluginBodySchema = detailsResponseSchema(pluginResponseSchema);

export const pluginListBodySchema = listResponseSchema(pluginSummarySchema);

export const personaPluginListBodySchema = listResponseSchema(personaPluginResponseSchema);

export const historySummaryBodySchema = detailsResponseSchema(historySummaryResponseSchema);

export const chatHistorySummaryBodySchema = detailsResponseSchema(
  historySummaryResponseSchema.nullable()
);
/** `GET /providers` */
export const providerListBodySchema = listResponseSchema(providerResponseSchema);
/** `GET /models` */
export const modelListBodySchema = listResponseSchema(modelResponseSchema);
/** `GET /personas/{id}/files` */
export const fileListBodySchema = listResponseSchema(fileResponseSchema);
/** `POST /personas/{id}/files`, `POST /chats/{id}/files`, `PATCH /files/{id}`, `POST /files/{id}/move` */
export const fileBodySchema = detailsResponseSchema(fileResponseSchema);
export const passageBodySchema = detailsResponseSchema(passageResponseSchema);
/** `GET /chats` */
export const chatPageBodySchema = pageResponseSchema(chatSummaryResponseSchema);
/** `POST /chats`, `GET` and `PATCH /chats/{id}` */
export const chatBodySchema = detailsResponseSchema(chatResponseSchema);
/** `GET /chats/{id}/messages` */
export const messageListBodySchema = messageListResponseSchema;
/** `GET /search` */
export const searchListBodySchema = listResponseSchema(searchHitResponseSchema);
/** `GET /personas` */
export const personaListBodySchema = listResponseSchema(personaResponseSchema);
/** `POST /personas`, `PATCH /personas/{id}`, `POST /chats/{id}/save-as-persona` and `/save-instructions` */
export const personaBodySchema = detailsResponseSchema(personaResponseSchema);
/** `GET /personas/{id}` */
export const personaDetailsBodySchema = detailsResponseSchema(personaDetailsResponseSchema);
/** `GET /tool-servers` */
export const toolServerListBodySchema = listResponseSchema(toolServerResponseSchema);
/** `GET`, `PATCH /tool-servers/{id}`, `POST /tool-servers`, `POST /tool-servers/{id}/review` */
export const toolServerBodySchema = detailsResponseSchema(toolServerResponseSchema);
/** `POST /tool-servers/{id}/test` */
export const toolTestBodySchema = detailsResponseSchema(toolTestResponseSchema);
/** `POST /tool-servers/{id}/oauth/start` */
export const oauthStartBodySchema = detailsResponseSchema(oauthStartResponseSchema);
/** `GET /capabilities` */
export const capabilitiesBodySchema = detailsResponseSchema(capabilitiesResponseSchema);
export const embeddingBodySchema = detailsResponseSchema(embeddingResponseSchema);

export const sharedToolServerListBodySchema = listResponseSchema(sharedToolServerResponseSchema);

export const sharedToolServerBodySchema = detailsResponseSchema(sharedToolServerResponseSchema);

export const providerAccessBodySchema = detailsResponseSchema(providerAccessResponseSchema);

export const toolServerAccessBodySchema = detailsResponseSchema(toolServerAccessResponseSchema);

export const userAccessBodySchema = detailsResponseSchema(userAccessResponseSchema);

export const scheduleListBodySchema = listResponseSchema(scheduleResponseSchema);
/** `GET`, `PATCH /schedules/{id}`, `POST /schedules` */
export const scheduleBodySchema = detailsResponseSchema(scheduleResponseSchema);
/** `POST /schedules/preview` */
export const schedulePreviewBodySchema = detailsResponseSchema(schedulePreviewResponseSchema);
/** `POST /schedules/{id}/run` */
export const scheduleRunBodySchema = detailsResponseSchema(scheduleRunResponseSchema);
