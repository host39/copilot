//! Personas and the tool servers they enable.

use async_trait::async_trait;
use chrono::DateTime;
use copilot_core::{DomainResult, Persona, PersonaId, PersonaRepository, RecordKind, UserId};
use copilot_records::rows::PersonaRow;
use rusqlite::params;

use crate::store::Store;
use crate::store::db::{Db, fields, list, time};
use crate::store::error::StoreResult;

const PERSONA: &str = "SELECT p.*, (SELECT json_group_array(s.tool_server_id \
     ORDER BY s.tool_server_id) FROM persona_tool_servers s WHERE s.persona_id = p.id) \
     AS \"tool_server_ids [json]\" FROM personas p";

/// Adds the persona's tool servers, except those that are gone.
fn insert_servers(db: &Db<'_>, row: &PersonaRow) -> StoreResult<()> {
    db.execute(
        "INSERT INTO persona_tool_servers (persona_id, tool_server_id) \
         SELECT ?1, id FROM tool_servers WHERE id IN (SELECT value FROM json_each(?2))",
        [row.id.to_string(), list(&row.tool_server_ids)],
    )?;
    Ok(())
}

fn insert(db: &Db<'_>, row: &PersonaRow) -> StoreResult<()> {
    db.insert("personas", &fields(row)?)?;
    insert_servers(db, row)
}

#[async_trait]
impl PersonaRepository for Store {
    async fn list(&self, _user: UserId) -> DomainResult<Vec<Persona>> {
        let rows: Vec<PersonaRow> = self
            .read("device.personas.list.failed", |db| {
                let sql = format!("{PERSONA} ORDER BY p.updated_at DESC, p.id DESC");
                db.all(&sql, [])
            })
            .await?;
        rows.into_iter().map(Persona::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: PersonaId) -> DomainResult<Option<Persona>> {
        let row: Option<PersonaRow> = self
            .read("device.personas.get.failed", move |db| {
                db.one(&format!("{PERSONA} WHERE p.id = ?1"), [id.to_string()])
            })
            .await?;
        row.map(Persona::try_from).transpose()
    }

    async fn insert(&self, persona: &Persona) -> DomainResult<()> {
        let row = PersonaRow::from(persona);
        self.write("device.personas.insert.failed", move |db| insert(db, &row))
            .await
    }

    async fn insert_first(&self, persona: &Persona) -> DomainResult<()> {
        let row = PersonaRow::from(persona);
        self.write("device.personas.insert-first.failed", move |db| {
            db.insert_new("personas", &fields(&row)?)?;
            // Older than any change, so what another device made of it wins.
            let kind = RecordKind::Persona.number();
            db.execute(
                "UPDATE records SET changed_at = ?1 WHERE kind = ?2 AND id = ?3 AND version = 0",
                params![time(DateTime::UNIX_EPOCH), kind, row.id.to_string()],
            )?;
            Ok(())
        })
        .await
    }

    async fn update(&self, persona: &Persona) -> DomainResult<()> {
        let row = PersonaRow::from(persona);
        self.write("device.personas.update.failed", move |db| {
            let columns = [
                "updated_at",
                "default_model_id",
                "parent_id",
                "pinned",
                "privileged",
                "kind",
                "name",
                "icon",
                "purpose",
                "instructions",
                "reasoning",
                "builtin_tools",
            ];
            if db.update("personas", "id", &fields(&row)?, &columns)? {
                let sql = "DELETE FROM persona_tool_servers WHERE persona_id = ?1";
                db.execute(sql, [row.id.to_string()])?;
                insert_servers(db, &row)?;
            }
            Ok(())
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: PersonaId) -> DomainResult<bool> {
        self.write("device.personas.delete.failed", move |db| {
            let sql = "DELETE FROM personas WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }
}
