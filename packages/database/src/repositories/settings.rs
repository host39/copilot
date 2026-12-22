//! `SettingsRepository` on Postgres (`user_settings`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{DomainResult, SettingsRepository, Switches, UserId, UserSettings};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

#[derive(sqlx::FromRow)]
struct SettingsRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    user_id: Uuid,
    summarize_chats: bool,
    memories: bool,
    propose_memories: bool,
    search: bool,
    documents: bool,
    specialists: bool,
    plugins: bool,
    instructions: String,
}

#[async_trait]
impl SettingsRepository for PgStore {
    async fn get(&self, user: UserId) -> DomainResult<Option<UserSettings>> {
        let row: Option<SettingsRow> = sqlx::query_as(
            "SELECT created_at, updated_at, user_id, summarize_chats, memories, \
             propose_memories, search, documents, specialists, plugins, instructions \
             FROM user_settings WHERE user_id = $1",
        )
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.settings.get.failed"))?;
        Ok(row.map(|row| {
            UserSettings::restore(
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
                },
                row.created_at,
                row.updated_at,
            )
        }))
    }

    async fn save(&self, settings: &UserSettings) -> DomainResult<()> {
        let switches = settings.switches();
        sqlx::query(
            "INSERT INTO user_settings (created_at, updated_at, user_id, summarize_chats, \
             memories, propose_memories, search, documents, specialists, plugins, instructions) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             ON CONFLICT (user_id) DO UPDATE \
             SET updated_at = EXCLUDED.updated_at, \
             summarize_chats = EXCLUDED.summarize_chats, memories = EXCLUDED.memories, \
             propose_memories = EXCLUDED.propose_memories, search = EXCLUDED.search, \
             documents = EXCLUDED.documents, \
             specialists = EXCLUDED.specialists, plugins = EXCLUDED.plugins, \
             instructions = EXCLUDED.instructions",
        )
        .bind(settings.created_at())
        .bind(settings.updated_at())
        .bind(settings.user_id().uuid())
        .bind(switches.summarize_chats)
        .bind(switches.memories)
        .bind(switches.propose_memories)
        .bind(switches.search)
        .bind(switches.documents)
        .bind(switches.specialists)
        .bind(switches.plugins)
        .bind(settings.instructions())
        .execute(self.pool())
        .await
        .map_err(failed("database.settings.save.failed"))?;
        Ok(())
    }
}
