//! Chats, messages and the contexts of turns.

use chrono::{DateTime, Utc};
use copilot_core::{
    AnswerDetails, ApprovedTool, BuiltinTool, Chat, ChatId, ChatParts, ContextHash, DomainError,
    DomainResult, MemoryId, Message, MessageId, MessageParts, ModelId, Part, PersonaId, ProviderId,
    ReasoningLevel, ScheduleId, ServerOverride, SnapshotFile, SnapshotTool, Tags, ToolServerId,
    TurnContext, Usage, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::values::{invalid, json, record, text};
use crate::{
    DetailsRecord, PartRecord, ProviderStateRecord, SnapshotFileRecord, SnapshotToolRecord,
    UsageRecord,
};

/// A chat with its tool overrides and approvals, each as parallel arrays.
#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ChatRow<T = String, Labels = Vec<String>> {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_read_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub persona_id: Uuid,
    pub model_id: Option<Uuid>,
    pub schedule_id: Option<Uuid>,
    pub forked_from_id: Option<Uuid>,
    pub caller_chat_id: Option<Uuid>,
    pub pinned: bool,
    pub voice_replies: bool,
    pub title: T,
    pub instructions: T,
    pub reasoning: Option<String>,
    pub builtin_tools: Option<Vec<String>>,
    pub tags: Option<Labels>,
    pub override_ids: Vec<Uuid>,
    pub override_enabled: Vec<bool>,
    pub approval_ids: Vec<Uuid>,
    pub approval_names: Vec<String>,
}

impl TryFrom<ChatRow> for Chat {
    type Error = DomainError;

    fn try_from(row: ChatRow) -> DomainResult<Self> {
        let builtin_tools = row
            .builtin_tools
            .map(|tools| {
                tools
                    .iter()
                    .map(|tool| text::<BuiltinTool>(tool, "database.chats.builtin-tools.invalid"))
                    .collect::<DomainResult<Vec<_>>>()
            })
            .transpose()?;
        Ok(Self::restore(ChatParts {
            id: ChatId::new(row.id),
            user_id: UserId::new(row.user_id),
            persona_id: PersonaId::new(row.persona_id),
            model_id: row.model_id.map(ModelId::new),
            schedule_id: row.schedule_id.map(ScheduleId::new),
            forked_from_id: row.forked_from_id.map(ChatId::new),
            caller_chat_id: row.caller_chat_id.map(ChatId::new),
            title: row.title,
            instructions: row.instructions,
            reasoning: reasoning(row.reasoning.as_deref(), "database.chats.reasoning.invalid")?,
            builtin_tools,
            approved_tools: row
                .approval_ids
                .into_iter()
                .zip(row.approval_names)
                .map(|(server, name)| ApprovedTool {
                    server_id: ToolServerId::new(server),
                    name,
                })
                .collect(),
            tool_overrides: row
                .override_ids
                .into_iter()
                .zip(row.override_enabled)
                .map(|(server, enabled)| ServerOverride {
                    server_id: ToolServerId::new(server),
                    enabled,
                })
                .collect(),
            tags: row.tags.map(Tags::restore),
            pinned: row.pinned,
            voice_replies: row.voice_replies,
            last_read_at: row.last_read_at,
            closed_at: row.closed_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

fn reasoning(value: Option<&str>, key: &'static str) -> DomainResult<Option<ReasoningLevel>> {
    value.map(|level| text(level, key)).transpose()
}

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct MessageRow<J = Value, T = String> {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub chat_id: Uuid,
    pub model_id: Option<Uuid>,
    pub provider_id: Option<Uuid>,
    pub role: String,
    pub status: String,
    pub finish_reason: Option<String>,
    #[serde(with = "crate::bytea::option")]
    pub context_hash: Option<Vec<u8>>,
    pub parts: J,
    pub provider_state: Option<J>,
    pub usage: Option<Value>,
    pub details: Option<J>,
    pub error: Option<T>,
}

impl TryFrom<MessageRow> for Message {
    type Error = DomainError;

    fn try_from(row: MessageRow) -> DomainResult<Self> {
        let parts: Vec<PartRecord> = record(row.parts, "database.messages.parts.invalid")?;
        let parts = parts
            .into_iter()
            .map(Part::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(invalid("database.messages.parts.invalid"))?;
        let provider_state = row
            .provider_state
            .map(|value| {
                record::<ProviderStateRecord>(value, "database.messages.provider-state.invalid")?
                    .content()
                    .map_err(invalid("database.messages.provider-state.invalid"))
            })
            .transpose()?;
        let usage = row
            .usage
            .map(|value| {
                Usage::try_from(record::<UsageRecord>(
                    value,
                    "database.messages.usage.invalid",
                )?)
                .map_err(invalid("database.messages.usage.invalid"))
            })
            .transpose()?;
        let details = row
            .details
            .map(|value| {
                AnswerDetails::try_from(record::<DetailsRecord>(
                    value,
                    "database.messages.details.invalid",
                )?)
                .map_err(invalid("database.messages.details.invalid"))
            })
            .transpose()?;
        let context_hash = row
            .context_hash
            .map(|bytes| {
                ContextHash::restore(&bytes).ok_or_else(|| DomainError::Internal {
                    key: "database.messages.context-hash.invalid".to_owned(),
                    source: None,
                })
            })
            .transpose()?;
        Ok(Self::restore(MessageParts {
            id: MessageId::new(row.id),
            user_id: UserId::new(row.user_id),
            chat_id: ChatId::new(row.chat_id),
            role: text(&row.role, "database.messages.role.invalid")?,
            status: text(&row.status, "database.messages.status.invalid")?,
            finish_reason: row
                .finish_reason
                .map(|reason| text(&reason, "database.messages.finish-reason.invalid"))
                .transpose()?,
            model_id: row.model_id.map(ModelId::new),
            provider_id: row.provider_id.map(ProviderId::new),
            context_hash,
            parts,
            provider_state,
            usage,
            details,
            error: row.error,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ContextRow<T = String, J = Value> {
    pub window_start_id: Option<Uuid>,
    pub reasoning: Option<String>,
    #[serde(with = "crate::bytea")]
    pub hash: Vec<u8>,
    pub memories: Vec<Uuid>,
    pub system: T,
    pub summary: Option<T>,
    pub tools: J,
    pub files: J,
}

impl TryFrom<ContextRow> for TurnContext {
    type Error = DomainError;

    fn try_from(row: ContextRow) -> DomainResult<Self> {
        let tools: Vec<SnapshotToolRecord> =
            record(row.tools, "database.turn-contexts.tools.invalid")?;
        let files: Vec<SnapshotFileRecord> =
            record(row.files, "database.turn-contexts.files.invalid")?;
        Ok(Self {
            hash: ContextHash::restore(&row.hash).ok_or_else(|| DomainError::Internal {
                key: "database.turn-contexts.hash.invalid".to_owned(),
                source: None,
            })?,
            system: row.system,
            memories: row.memories.into_iter().map(MemoryId::new).collect(),
            summary: row.summary,
            tools: tools
                .into_iter()
                .map(SnapshotTool::try_from)
                .collect::<Result<_, _>>()
                .map_err(invalid("database.turn-contexts.tools.invalid"))?,
            files: files
                .into_iter()
                .map(SnapshotFile::try_from)
                .collect::<Result<_, _>>()
                .map_err(invalid("database.turn-contexts.files.invalid"))?,
            window_start_id: row.window_start_id.map(MessageId::new),
            reasoning: reasoning(
                row.reasoning.as_deref(),
                "database.turn-contexts.reasoning.invalid",
            )?,
        })
    }
}

impl From<&Chat> for ChatRow {
    fn from(chat: &Chat) -> Self {
        let (overrides, approved) = (chat.tool_overrides(), chat.approved_tools());
        Self {
            created_at: chat.created_at(),
            updated_at: chat.updated_at(),
            last_read_at: chat.last_read_at(),
            closed_at: chat.closed_at(),
            id: chat.id().uuid(),
            user_id: chat.user_id().uuid(),
            persona_id: chat.persona_id().uuid(),
            model_id: chat.model_id().map(ModelId::uuid),
            schedule_id: chat.schedule_id().map(ScheduleId::uuid),
            forked_from_id: chat.forked_from_id().map(ChatId::uuid),
            caller_chat_id: chat.caller_chat_id().map(ChatId::uuid),
            pinned: chat.pinned(),
            voice_replies: chat.voice_replies(),
            title: chat.title().to_owned(),
            instructions: chat.instructions().to_owned(),
            reasoning: chat.reasoning().map(|level| level.as_str().to_owned()),
            builtin_tools: chat
                .builtin_tools()
                .map(|tools| tools.iter().map(|tool| tool.as_str().to_owned()).collect()),
            tags: chat.tags().map(|tags| tags.as_slice().to_vec()),
            override_ids: overrides.iter().map(|row| row.server_id.uuid()).collect(),
            override_enabled: overrides.iter().map(|row| row.enabled).collect(),
            approval_ids: approved.iter().map(|tool| tool.server_id.uuid()).collect(),
            approval_names: approved.iter().map(|tool| tool.name.clone()).collect(),
        }
    }
}

impl From<&Message> for MessageRow {
    fn from(message: &Message) -> Self {
        let parts: Vec<PartRecord> = message.parts().iter().map(PartRecord::from).collect();
        let state = message.provider_state().map(|content| {
            ProviderStateRecord::new(content.clone(), message.provider_id(), message.model_id())
        });
        Self {
            created_at: message.created_at(),
            updated_at: message.updated_at(),
            id: message.id().uuid(),
            user_id: message.user_id().uuid(),
            chat_id: message.chat_id().uuid(),
            model_id: message.model_id().map(ModelId::uuid),
            provider_id: message.provider_id().map(ProviderId::uuid),
            role: message.role().as_str().to_owned(),
            status: message.status().as_str().to_owned(),
            finish_reason: message.finish_reason().map(|item| item.as_str().to_owned()),
            context_hash: message.context_hash().map(|hash| hash.as_bytes().to_vec()),
            parts: json(parts),
            provider_state: state.map(json),
            usage: message.usage().copied().map(UsageRecord::from).map(json),
            details: message.details().map(DetailsRecord::from).map(json),
            error: message.error().map(ToOwned::to_owned),
        }
    }
}

impl From<&TurnContext> for ContextRow {
    fn from(context: &TurnContext) -> Self {
        let tools: Vec<_> = context.tools.iter().map(SnapshotToolRecord::from).collect();
        let files: Vec<_> = context.files.iter().map(SnapshotFileRecord::from).collect();
        Self {
            window_start_id: context.window_start_id.map(MessageId::uuid),
            reasoning: context.reasoning.map(|level| level.as_str().to_owned()),
            hash: context.hash.as_bytes().to_vec(),
            memories: context.memories.iter().map(|id| id.uuid()).collect(),
            system: context.system.clone(),
            summary: context.summary.clone(),
            tools: json(tools),
            files: json(files),
        }
    }
}
