//! `PersonaRepository` on Postgres (`personas`, `persona_tool_servers`). A persona and its tool
//! server rows are written in one transaction; the composite foreign keys keep every row the
//! persona owner's.

use async_trait::async_trait;
use copilot_core::{
    DomainResult, ModelId, Persona, PersonaId, PersonaRepository, ReasoningLevel, UserId,
};
use copilot_records::rows::PersonaRow;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

const PERSONA_COLUMNS: &str = "p.created_at, p.updated_at, p.id, p.user_id, \
     p.default_model_id, p.parent_id, p.pinned, p.privileged, p.kind, p.name, p.icon, \
     p.purpose, p.instructions, p.reasoning, p.builtin_tools, \
     ARRAY(SELECT s.tool_server_id FROM persona_tool_servers s WHERE s.persona_id = p.id \
       ORDER BY s.tool_server_id) AS tool_server_ids";

/// The persona's built-in tools as stored (`text[]`).
fn builtin_tools(persona: &Persona) -> Vec<&'static str> {
    persona
        .builtin_tools()
        .iter()
        .map(|tool| tool.as_str())
        .collect()
}

/// Inserts `persona`'s row, inside `tx`; `conflict` is what happens when its id is taken.
async fn insert_row(
    tx: &mut Transaction<'_, Postgres>,
    persona: &Persona,
    conflict: &'static str,
    key: &'static str,
) -> DomainResult<()> {
    let role = persona.role();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO personas (created_at, updated_at, id, user_id, default_model_id, parent_id, \
         pinned, privileged, kind, name, icon, purpose, instructions, reasoning, builtin_tools) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15){conflict}"
    )))
    .bind(persona.created_at())
    .bind(persona.updated_at())
    .bind(persona.id().uuid())
    .bind(persona.user_id().uuid())
    .bind(persona.default_model_id().map(ModelId::uuid))
    .bind(role.parent_id.map(PersonaId::uuid))
    .bind(persona.pinned())
    .bind(role.privileged)
    .bind(role.kind.as_str())
    .bind(persona.name())
    .bind(persona.icon())
    .bind(&role.purpose)
    .bind(persona.instructions())
    .bind(persona.reasoning().map(ReasoningLevel::as_str))
    .bind(builtin_tools(persona))
    .execute(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(())
}

/// Adds `persona`'s tool server rows, inside `tx`.
async fn insert_servers(
    tx: &mut Transaction<'_, Postgres>,
    persona: &Persona,
    key: &'static str,
) -> DomainResult<()> {
    let servers: Vec<Uuid> = persona
        .tool_server_ids()
        .iter()
        .map(|id| id.uuid())
        .collect();
    if servers.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO persona_tool_servers (persona_id, tool_server_id, user_id) \
         SELECT $1, server, $2 FROM UNNEST($3::uuid[]) AS server",
    )
    .bind(persona.id().uuid())
    .bind(persona.user_id().uuid())
    .bind(&servers)
    .execute(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(())
}

#[async_trait]
impl PersonaRepository for PgStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Persona>> {
        let sql = format!(
            "SELECT {PERSONA_COLUMNS} FROM personas p \
             WHERE p.user_id = $1 ORDER BY p.updated_at DESC, p.id DESC"
        );
        let rows: Vec<PersonaRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.personas.list.failed"))?;
        rows.into_iter().map(Persona::try_from).collect()
    }

    async fn get(&self, user: UserId, id: PersonaId) -> DomainResult<Option<Persona>> {
        let sql =
            format!("SELECT {PERSONA_COLUMNS} FROM personas p WHERE p.id = $1 AND p.user_id = $2");
        let row: Option<PersonaRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.personas.get.failed"))?;
        row.map(Persona::try_from).transpose()
    }

    async fn insert(&self, persona: &Persona) -> DomainResult<()> {
        let key = "database.personas.insert.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert_row(&mut tx, persona, "", key).await?;
        insert_servers(&mut tx, persona, key).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn insert_first(&self, persona: &Persona) -> DomainResult<()> {
        let key = "database.personas.insert-first.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert_row(&mut tx, persona, " ON CONFLICT DO NOTHING", key).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn update(&self, persona: &Persona) -> DomainResult<()> {
        let key = "database.personas.update.failed";
        let role = persona.role();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let updated = sqlx::query(
            "UPDATE personas SET updated_at = $3, default_model_id = $4, pinned = $5, name = $6, \
             icon = $7, instructions = $8, reasoning = $9, builtin_tools = $10, \
             parent_id = $11, privileged = $12, kind = $13, purpose = $14 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(persona.id().uuid())
        .bind(persona.user_id().uuid())
        .bind(persona.updated_at())
        .bind(persona.default_model_id().map(ModelId::uuid))
        .bind(persona.pinned())
        .bind(persona.name())
        .bind(persona.icon())
        .bind(persona.instructions())
        .bind(persona.reasoning().map(ReasoningLevel::as_str))
        .bind(builtin_tools(persona))
        .bind(role.parent_id.map(PersonaId::uuid))
        .bind(role.privileged)
        .bind(role.kind.as_str())
        .bind(&role.purpose)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if updated == 0 {
            // Another user's persona, or one deleted meanwhile: nothing to replace.
            return Ok(());
        }
        sqlx::query("UPDATE chats SET title = $3 WHERE id = $1 AND user_id = $2")
            .bind(persona.id().uuid())
            .bind(persona.user_id().uuid())
            .bind(persona.name())
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        sqlx::query("DELETE FROM persona_tool_servers WHERE persona_id = $1 AND user_id = $2")
            .bind(persona.id().uuid())
            .bind(persona.user_id().uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        insert_servers(&mut tx, persona, key).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn delete(&self, user: UserId, id: PersonaId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM personas WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.personas.delete.failed"))?
            .rows_affected();
        Ok(deleted > 0)
    }
}
