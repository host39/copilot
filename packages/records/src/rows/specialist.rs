//! Specialists, with the names of their projects.

use chrono::{DateTime, Utc};
use copilot_core::{DomainError, DomainResult, ProjectId, Specialist, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::values::text;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct SpecialistRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub project_id: Uuid,
    pub user_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub tier: String,
    pub purpose: String,
    pub name: String,
}

impl TryFrom<SpecialistRow> for Specialist {
    type Error = DomainError;

    fn try_from(row: SpecialistRow) -> DomainResult<Self> {
        Ok(Self {
            project_id: ProjectId::new(row.project_id),
            user_id: UserId::new(row.user_id),
            name: row.name,
            tier: text(&row.tier, "database.specialists.tier.invalid")?,
            parent_id: row.parent_id.map(ProjectId::new),
            purpose: row.purpose,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

impl From<&Specialist> for SpecialistRow {
    fn from(specialist: &Specialist) -> Self {
        Self {
            created_at: specialist.created_at,
            updated_at: specialist.updated_at,
            project_id: specialist.project_id.uuid(),
            user_id: specialist.user_id.uuid(),
            parent_id: specialist.parent_id.map(ProjectId::uuid),
            tier: specialist.tier.as_str().to_owned(),
            purpose: specialist.purpose.clone(),
            name: specialist.name.clone(),
        }
    }
}
