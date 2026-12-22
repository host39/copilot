//! The models of connections.

use chrono::{DateTime, Utc};
use copilot_core::{
    Capabilities, DomainError, DomainResult, Model, ModelId, ModelParts, ProviderId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::CapabilitiesRecord;
use crate::values::{invalid, record, uint};

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ModelRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub context_window: Option<i32>,
    pub max_output_tokens: Option<i32>,
    pub id: Uuid,
    pub provider_id: Uuid,
    pub available: bool,
    pub remote_id: String,
    pub display_name: String,
    pub capabilities: Value,
}

impl TryFrom<ModelRow> for Model {
    type Error = DomainError;

    fn try_from(row: ModelRow) -> DomainResult<Self> {
        let key = "database.models.capabilities.invalid";
        let capabilities: CapabilitiesRecord = record(row.capabilities, key)?;
        Ok(Self::restore(ModelParts {
            id: ModelId::new(row.id),
            provider_id: ProviderId::new(row.provider_id),
            remote_id: row.remote_id,
            display_name: row.display_name,
            available: row.available,
            context_window: uint(row.context_window),
            max_output_tokens: uint(row.max_output_tokens),
            capabilities: Capabilities::try_from(capabilities).map_err(invalid(key))?,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}
