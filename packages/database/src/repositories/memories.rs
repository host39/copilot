//! `MemoryRepository` on Postgres (`memories`, `chat_memories_off`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, ChatMemory, DomainError, DomainResult, Memory, MemoryId, MemoryParts, MemoryQuery,
    MemoryRepository, ProjectId, UserId,
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed, text};

const COLUMNS: &str = "m.created_at, m.updated_at, m.id, m.user_id, m.project_id, m.chat_id, \
     m.accepted, m.enabled, m.source, m.content";

#[derive(sqlx::FromRow)]
struct MemoryRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    id: Uuid,
    user_id: Uuid,
    project_id: Option<Uuid>,
    chat_id: Option<Uuid>,
    accepted: bool,
    enabled: bool,
    source: String,
    content: String,
}

#[derive(sqlx::FromRow)]
struct ChatMemoryRow {
    #[sqlx(flatten)]
    memory: MemoryRow,
    on_here: bool,
}

impl TryFrom<MemoryRow> for Memory {
    type Error = DomainError;

    fn try_from(row: MemoryRow) -> DomainResult<Self> {
        Ok(Self::restore(MemoryParts {
            id: MemoryId::new(row.id),
            user_id: UserId::new(row.user_id),
            project_id: row.project_id.map(ProjectId::new),
            chat_id: row.chat_id.map(ChatId::new),
            content: row.content,
            source: text(&row.source, "database.memories.source.invalid")?,
            accepted: row.accepted,
            enabled: row.enabled,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

#[async_trait]
impl MemoryRepository for PgStore {
    async fn list(&self, user: UserId, query: &MemoryQuery) -> DomainResult<Vec<Memory>> {
        let rows: Vec<MemoryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM memories m WHERE m.user_id = $1 \
             AND (NOT $2 OR m.project_id IS NOT DISTINCT FROM $3) \
             AND ($4::boolean IS NULL OR m.accepted = $4) \
             AND ($5::text IS NULL OR strpos(lower(m.content), lower($5)) > 0) \
             ORDER BY m.id DESC"
        )))
        .bind(user.uuid())
        .bind(query.project.is_some())
        .bind(query.project.flatten().map(ProjectId::uuid))
        .bind(query.accepted)
        .bind(&query.text)
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.memories.list.failed"))?;
        rows.into_iter().map(Memory::try_from).collect()
    }

    async fn get(&self, user: UserId, id: MemoryId) -> DomainResult<Option<Memory>> {
        let row: Option<MemoryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM memories m WHERE m.id = $1 AND m.user_id = $2"
        )))
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.memories.get.failed"))?;
        row.map(Memory::try_from).transpose()
    }

    async fn insert(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        let key = "database.memories.insert.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        if others(&mut tx, memory, key).await? >= limit {
            return Ok(false);
        }
        let parts = memory.parts();
        sqlx::query(
            "INSERT INTO memories (created_at, updated_at, id, user_id, project_id, chat_id, \
             accepted, enabled, source, content) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(parts.created_at)
        .bind(parts.updated_at)
        .bind(parts.id.uuid())
        .bind(parts.user_id.uuid())
        .bind(parts.project_id.map(ProjectId::uuid))
        .bind(parts.chat_id.map(ChatId::uuid))
        .bind(parts.accepted)
        .bind(parts.enabled)
        .bind(parts.source.as_str())
        .bind(&parts.content)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn update(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        let key = "database.memories.update.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        if others(&mut tx, memory, key).await? >= limit {
            return Ok(false);
        }
        let parts = memory.parts();
        sqlx::query(
            "UPDATE memories SET updated_at = $3, accepted = $4, enabled = $5, content = $6 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(parts.id.uuid())
        .bind(parts.user_id.uuid())
        .bind(parts.updated_at)
        .bind(parts.accepted)
        .bind(parts.enabled)
        .bind(&parts.content)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn delete(&self, user: UserId, id: MemoryId) -> DomainResult<bool> {
        let done = sqlx::query("DELETE FROM memories WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.memories.delete.failed"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn of_chat(
        &self,
        user: UserId,
        chat: ChatId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ChatMemory>> {
        let rows: Vec<ChatMemoryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS}, NOT EXISTS (SELECT 1 FROM chat_memories_off o \
             WHERE o.chat_id = $2 AND o.memory_id = m.id) AS on_here \
             FROM memories m WHERE m.user_id = $1 AND m.accepted AND m.enabled \
             AND (m.project_id IS NULL OR m.project_id = $3) ORDER BY m.id"
        )))
        .bind(user.uuid())
        .bind(chat.uuid())
        .bind(project.map(ProjectId::uuid))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.memories.of-chat.failed"))?;
        rows.into_iter()
            .map(|row| {
                Ok(ChatMemory {
                    enabled: row.on_here,
                    memory: row.memory.try_into()?,
                })
            })
            .collect()
    }

    async fn set_for_chat(
        &self,
        user: UserId,
        chat: ChatId,
        memory: MemoryId,
        enabled: bool,
    ) -> DomainResult<()> {
        let statement = if enabled {
            "DELETE FROM chat_memories_off WHERE chat_id = $1 AND memory_id = $2 AND user_id = $3"
        } else {
            "INSERT INTO chat_memories_off (chat_id, memory_id, user_id) VALUES ($1, $2, $3) \
             ON CONFLICT DO NOTHING"
        };
        sqlx::query(statement)
            .bind(chat.uuid())
            .bind(memory.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.memories.set-for-chat.failed"))?;
        Ok(())
    }
}

/// How many other memories of its level and state the user has. Holds a lock on the user's
/// memories until the transaction ends, so two writes at once cannot both take the last place.
async fn others(
    tx: &mut Transaction<'_, Postgres>,
    memory: &Memory,
    key: &'static str,
) -> DomainResult<usize> {
    let parts = memory.parts();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('copilot.memories.' || $1, 0))")
        .bind(parts.user_id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(failed(key))?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memories WHERE user_id = $1 \
         AND project_id IS NOT DISTINCT FROM $2 AND accepted = $3 AND id <> $4",
    )
    .bind(parts.user_id.uuid())
    .bind(parts.project_id.map(ProjectId::uuid))
    .bind(parts.accepted)
    .bind(parts.id.uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(usize::try_from(count).unwrap_or(usize::MAX))
}
