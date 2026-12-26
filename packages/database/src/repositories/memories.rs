//! `MemoryRepository` on Postgres (`memories`, `chat_memories_off`).

use async_trait::async_trait;
use copilot_core::{
    ChatId, ChatMemory, DomainResult, Memory, MemoryId, MemoryQuery, MemoryRepository, PersonaId,
    UserId,
};
use copilot_records::rows::MemoryRow;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

const COLUMNS: &str = "m.created_at, m.updated_at, m.id, m.user_id, m.persona_id, m.chat_id, \
     m.accepted, m.enabled, m.source, m.content";

// Bound both the number of records and the ciphertext copied into each page.
const PAGE: i64 = 128;
const PAGE_BYTES: i64 = 2 * 1024 * 1024;

impl PgStore {
    fn open_memory(&self, row: MemoryRow<Vec<u8>>) -> DomainResult<Memory> {
        let field = self.content(UserId::new(row.user_id), "memories", row.id);
        row.try_map_content(|sealed| field.open("content", &sealed))?
            .try_into()
    }
}

// Matches PostgreSQL's simple per-character lowercasing on the default database locale.
fn lower(text: &str) -> String {
    text.chars()
        .filter_map(|ch| ch.to_lowercase().next())
        .collect()
}

#[derive(sqlx::FromRow)]
struct ChatMemoryRow {
    #[sqlx(flatten)]
    memory: MemoryRow<Vec<u8>>,
    on_here: bool,
}

#[async_trait]
impl MemoryRepository for PgStore {
    async fn list(&self, user: UserId, query: &MemoryQuery) -> DomainResult<Vec<Memory>> {
        let key = "database.memories.list.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;

        let filter = query.text.as_deref().map(lower);
        let mut before: Option<Uuid> = None;
        let mut results = Vec::new();
        loop {
            let rows: Vec<MemoryRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "WITH next AS (SELECT {COLUMNS} FROM memories m WHERE m.user_id = $1 \
                 AND (NOT $2 OR m.persona_id IS NOT DISTINCT FROM $3) \
                 AND ($4::boolean IS NULL OR m.accepted = $4) \
                 AND ($5::uuid IS NULL OR m.id < $5) ORDER BY m.id DESC LIMIT $6), \
                 sized AS (SELECT *, sum(octet_length(content)) OVER (ORDER BY id DESC) AS bytes, \
                   row_number() OVER (ORDER BY id DESC) AS place FROM next) \
                 SELECT * FROM sized WHERE place = 1 OR bytes <= $7 ORDER BY id DESC"
            )))
            .bind(user.uuid())
            .bind(query.persona.is_some())
            .bind(query.persona.flatten().map(PersonaId::uuid))
            .bind(query.accepted)
            .bind(before)
            .bind(PAGE)
            .bind(PAGE_BYTES)
            .fetch_all(&mut *tx)
            .await
            .map_err(failed(key))?;
            let Some(last) = rows.last() else {
                break;
            };
            before = Some(last.id);
            for row in rows {
                let memory = self.open_memory(row)?;
                if filter
                    .as_ref()
                    .is_none_or(|filter| lower(memory.content()).contains(filter))
                {
                    results.push(memory);
                }
            }
            tokio::task::yield_now().await;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(results)
    }

    async fn get(&self, user: UserId, id: MemoryId) -> DomainResult<Option<Memory>> {
        let row: Option<MemoryRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM memories m WHERE m.id = $1 AND m.user_id = $2"
        )))
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.memories.get.failed"))?;
        row.map(|row| self.open_memory(row)).transpose()
    }

    async fn insert(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        let key = "database.memories.insert.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        if others(&mut tx, memory, key).await? >= limit {
            return Ok(false);
        }
        let parts = memory.parts();
        sqlx::query(
            "INSERT INTO memories (created_at, updated_at, id, user_id, persona_id, chat_id, \
             accepted, enabled, source, content) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(parts.created_at)
        .bind(parts.updated_at)
        .bind(parts.id.uuid())
        .bind(parts.user_id.uuid())
        .bind(parts.persona_id.map(PersonaId::uuid))
        .bind(parts.chat_id.map(ChatId::uuid))
        .bind(parts.accepted)
        .bind(parts.enabled)
        .bind(parts.source.as_str())
        .bind(
            self.content(parts.user_id, "memories", parts.id.uuid())
                .seal("content", &parts.content)?,
        )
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
        .bind(
            self.content(parts.user_id, "memories", parts.id.uuid())
                .seal("content", &parts.content)?,
        )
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
        persona: PersonaId,
    ) -> DomainResult<Vec<ChatMemory>> {
        let rows: Vec<ChatMemoryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS}, NOT EXISTS (SELECT 1 FROM chat_memories_off o \
             WHERE o.chat_id = $2 AND o.memory_id = m.id) AS on_here \
             FROM memories m WHERE m.user_id = $1 AND m.accepted AND m.enabled \
             AND (m.persona_id IS NULL OR m.persona_id = $3) ORDER BY m.id"
        )))
        .bind(user.uuid())
        .bind(chat.uuid())
        .bind(persona.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.memories.of-chat.failed"))?;
        rows.into_iter()
            .map(|row| {
                Ok(ChatMemory {
                    enabled: row.on_here,
                    memory: self.open_memory(row.memory)?,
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
         AND persona_id IS NOT DISTINCT FROM $2 AND accepted = $3 AND id <> $4",
    )
    .bind(parts.user_id.uuid())
    .bind(parts.persona_id.map(PersonaId::uuid))
    .bind(parts.accepted)
    .bind(parts.id.uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(usize::try_from(count).unwrap_or(usize::MAX))
}
