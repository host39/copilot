//! Personas.

use chrono::{DateTime, Utc};
use copilot_core::{
    BuiltinTool, DomainError, DomainResult, ModelId, Persona, PersonaId, PersonaKind, PersonaParts,
    PersonaRole, ReasoningLevel, ToolServerId, UserId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::text;

/// A persona with the ids of the tool servers it enables.
#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct PersonaRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub default_model_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub pinned: bool,
    pub privileged: bool,
    pub kind: String,
    pub name: String,
    pub icon: String,
    pub purpose: String,
    pub instructions: String,
    pub reasoning: Option<String>,
    pub builtin_tools: Vec<String>,
    pub tool_server_ids: Vec<Uuid>,
}

impl TryFrom<PersonaRow> for Persona {
    type Error = DomainError;

    fn try_from(row: PersonaRow) -> DomainResult<Self> {
        let builtin_tools = row
            .builtin_tools
            .iter()
            .map(|tool| text::<BuiltinTool>(tool, "database.personas.builtin-tools.invalid"))
            .collect::<DomainResult<Vec<_>>>()?;
        let reasoning = row
            .reasoning
            .as_deref()
            .map(|level| text::<ReasoningLevel>(level, "database.personas.reasoning.invalid"))
            .transpose()?;
        Ok(Self::restore(PersonaParts {
            id: PersonaId::new(row.id),
            user_id: UserId::new(row.user_id),
            name: row.name,
            icon: row.icon,
            instructions: row.instructions,
            default_model_id: row.default_model_id.map(ModelId::new),
            reasoning,
            builtin_tools,
            tool_server_ids: row
                .tool_server_ids
                .into_iter()
                .map(ToolServerId::new)
                .collect(),
            pinned: row.pinned,
            role: PersonaRole {
                kind: text::<PersonaKind>(&row.kind, "database.personas.kind.invalid")?,
                privileged: row.privileged,
                parent_id: row.parent_id.map(PersonaId::new),
                purpose: row.purpose,
            },
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

impl From<&Persona> for PersonaRow {
    fn from(persona: &Persona) -> Self {
        let tools = persona.builtin_tools().iter();
        let role = persona.role();
        let servers = persona.tool_server_ids().iter();
        Self {
            created_at: persona.created_at(),
            updated_at: persona.updated_at(),
            id: persona.id().uuid(),
            user_id: persona.user_id().uuid(),
            default_model_id: persona.default_model_id().map(ModelId::uuid),
            parent_id: role.parent_id.map(PersonaId::uuid),
            pinned: persona.pinned(),
            privileged: role.privileged,
            kind: role.kind.as_str().to_owned(),
            name: persona.name().to_owned(),
            icon: persona.icon().to_owned(),
            purpose: role.purpose.clone(),
            instructions: persona.instructions().to_owned(),
            reasoning: persona.reasoning().map(|level| level.as_str().to_owned()),
            builtin_tools: tools.map(|tool| tool.as_str().to_owned()).collect(),
            tool_server_ids: servers.map(|id| id.uuid()).collect(),
        }
    }
}
