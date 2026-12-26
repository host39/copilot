//! `SettingsRepository` on Postgres (`user_settings`).

use async_trait::async_trait;
use copilot_core::{DomainResult, SettingsRepository, UserId, UserSettings};
use copilot_records::rows::SettingsRow;

use crate::repositories::store::{PgStore, failed};

#[async_trait]
impl SettingsRepository for PgStore {
    async fn get(&self, user: UserId) -> DomainResult<Option<UserSettings>> {
        let row: Option<SettingsRow<Vec<u8>>> = sqlx::query_as(
            "SELECT created_at, updated_at, user_id, message_tokens, memories, \
             propose_memories, search, documents, specialists, plugins, statistics, instructions \
             FROM user_settings WHERE user_id = $1",
        )
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.settings.get.failed"))?;
        row.map(|row| {
            let field = self.content(user, "user_settings", user.uuid());
            Ok(UserSettings::from(SettingsRow {
                instructions: field.open("instructions", &row.instructions)?,
                created_at: row.created_at,
                updated_at: row.updated_at,
                user_id: row.user_id,
                message_tokens: row.message_tokens,
                memories: row.memories,
                propose_memories: row.propose_memories,
                search: row.search,
                documents: row.documents,
                specialists: row.specialists,
                plugins: row.plugins,
                statistics: row.statistics,
            }))
        })
        .transpose()
    }

    async fn save(&self, settings: &UserSettings) -> DomainResult<()> {
        let user = settings.user_id();
        let field = self.content(user, "user_settings", user.uuid());
        let switches = settings.switches();
        sqlx::query(
            "INSERT INTO user_settings (created_at, updated_at, user_id, message_tokens, \
             memories, propose_memories, search, documents, specialists, plugins, statistics, instructions) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) \
             ON CONFLICT (user_id) DO UPDATE \
             SET updated_at = EXCLUDED.updated_at, \
             message_tokens = EXCLUDED.message_tokens, memories = EXCLUDED.memories, \
             propose_memories = EXCLUDED.propose_memories, search = EXCLUDED.search, \
             documents = EXCLUDED.documents, \
             specialists = EXCLUDED.specialists, plugins = EXCLUDED.plugins, \
             statistics = EXCLUDED.statistics, \
             instructions = EXCLUDED.instructions",
        )
        .bind(settings.created_at())
        .bind(settings.updated_at())
        .bind(settings.user_id().uuid())
        .bind(i32::try_from(settings.message_tokens()).unwrap_or(i32::MAX))
        .bind(switches.memories)
        .bind(switches.propose_memories)
        .bind(switches.search)
        .bind(switches.documents)
        .bind(switches.specialists)
        .bind(switches.plugins)
        .bind(switches.statistics)
        .bind(field.seal("instructions", settings.instructions())?)
        .execute(self.pool())
        .await
        .map_err(failed("database.settings.save.failed"))?;
        Ok(())
    }
}
