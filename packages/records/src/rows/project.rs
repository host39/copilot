//! Projects.

use chrono::{DateTime, Utc};
use copilot_core::{
    BuiltinTool, DomainError, DomainResult, ModelId, Project, ProjectId, ProjectParts,
    ReasoningLevel, ToolServerId, UserId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::text;

/// A project with the ids of the tool servers it enables.
#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ProjectRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub default_model_id: Option<Uuid>,
    pub pinned: bool,
    pub name: String,
    pub icon: String,
    pub instructions: String,
    pub reasoning: Option<String>,
    pub builtin_tools: Vec<String>,
    pub tool_server_ids: Vec<Uuid>,
}

impl TryFrom<ProjectRow> for Project {
    type Error = DomainError;

    fn try_from(row: ProjectRow) -> DomainResult<Self> {
        let builtin_tools = row
            .builtin_tools
            .iter()
            .map(|tool| text::<BuiltinTool>(tool, "database.projects.builtin-tools.invalid"))
            .collect::<DomainResult<Vec<_>>>()?;
        let reasoning = row
            .reasoning
            .as_deref()
            .map(|level| text::<ReasoningLevel>(level, "database.projects.reasoning.invalid"))
            .transpose()?;
        Ok(Self::restore(ProjectParts {
            id: ProjectId::new(row.id),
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
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

impl From<&Project> for ProjectRow {
    fn from(project: &Project) -> Self {
        let tools = project.builtin_tools().iter();
        let servers = project.tool_server_ids().iter();
        Self {
            created_at: project.created_at(),
            updated_at: project.updated_at(),
            id: project.id().uuid(),
            user_id: project.user_id().uuid(),
            default_model_id: project.default_model_id().map(ModelId::uuid),
            pinned: project.pinned(),
            name: project.name().to_owned(),
            icon: project.icon().to_owned(),
            instructions: project.instructions().to_owned(),
            reasoning: project.reasoning().map(|level| level.as_str().to_owned()),
            builtin_tools: tools.map(|tool| tool.as_str().to_owned()).collect(),
            tool_server_ids: servers.map(|id| id.uuid()).collect(),
        }
    }
}
