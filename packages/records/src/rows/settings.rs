//! A person's settings.

use chrono::{DateTime, Utc};
use copilot_core::shared::constants::MESSAGE_TOKENS;
use copilot_core::{Switches, UserId, UserSettings};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct SettingsRow<T = String> {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub user_id: Uuid,
    pub message_tokens: i32,
    pub memories: bool,
    pub propose_memories: bool,
    pub search: bool,
    pub documents: bool,
    pub specialists: bool,
    pub plugins: bool,
    pub statistics: bool,
    pub instructions: T,
}

impl From<SettingsRow> for UserSettings {
    fn from(row: SettingsRow) -> Self {
        Self::restore(
            UserId::new(row.user_id),
            row.instructions,
            u32::try_from(row.message_tokens).unwrap_or(MESSAGE_TOKENS),
            Switches {
                memories: row.memories,
                propose_memories: row.propose_memories,
                search: row.search,
                documents: row.documents,
                specialists: row.specialists,
                plugins: row.plugins,
                statistics: row.statistics,
            },
            row.created_at,
            row.updated_at,
        )
    }
}

impl From<&UserSettings> for SettingsRow {
    fn from(settings: &UserSettings) -> Self {
        let switches = settings.switches();
        Self {
            created_at: settings.created_at(),
            updated_at: settings.updated_at(),
            user_id: settings.user_id().uuid(),
            message_tokens: i32::try_from(settings.message_tokens()).unwrap_or(i32::MAX),
            memories: switches.memories,
            propose_memories: switches.propose_memories,
            search: switches.search,
            documents: switches.documents,
            specialists: switches.specialists,
            plugins: switches.plugins,
            statistics: switches.statistics,
            instructions: settings.instructions().to_owned(),
        }
    }
}
