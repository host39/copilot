//! A person's settings.

use chrono::{DateTime, Utc};
use copilot_core::{Switches, UserId, UserSettings};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct SettingsRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub user_id: Uuid,
    pub summarize_chats: bool,
    pub memories: bool,
    pub propose_memories: bool,
    pub search: bool,
    pub documents: bool,
    pub specialists: bool,
    pub plugins: bool,
    pub statistics: bool,
    pub instructions: String,
}

impl From<SettingsRow> for UserSettings {
    fn from(row: SettingsRow) -> Self {
        Self::restore(
            UserId::new(row.user_id),
            row.instructions,
            Switches {
                summarize_chats: row.summarize_chats,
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
            summarize_chats: switches.summarize_chats,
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
