//! The person's own connections to AI providers.

use copilot_core::DomainResult;
use serde::Deserialize;
use uuid::Uuid;

use crate::connections::Definition;
use crate::store::Store;
use crate::store::db::{fields, time};

#[derive(Deserialize)]
struct ConnectionRow {
    id: Uuid,
    definition: Definition,
}

impl Store {
    /// In the order they were added.
    pub async fn connections(&self) -> DomainResult<Vec<(Uuid, Definition)>> {
        let rows: Vec<ConnectionRow> = self
            .read("device.connections.list.failed", |db| {
                let sql = "SELECT id, definition FROM connections ORDER BY created_at, id";
                db.all(sql, [])
            })
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.id, row.definition))
            .collect())
    }

    pub async fn save_connection(&self, id: Uuid, definition: Definition) -> DomainResult<()> {
        let now = time(self.clock.now());
        self.write("device.connections.save.failed", move |db| {
            let row = fields(serde_json::json!({
                "created_at": now,
                "updated_at": now,
                "id": id,
                "definition": definition,
            }))?;
            db.upsert("connections", "id", &row, &["updated_at", "definition"])
        })
        .await
    }

    /// Writes these definitions, of connections that are there.
    pub async fn change_connections(&self, changed: Vec<(Uuid, Definition)>) -> DomainResult<()> {
        let now = time(self.clock.now());
        self.write("device.connections.change.failed", move |db| {
            for (id, definition) in changed {
                let row = fields(serde_json::json!({
                    "updated_at": now,
                    "id": id,
                    "definition": definition,
                }))?;
                db.update("connections", "id", &row, &["updated_at", "definition"])?;
            }
            Ok(())
        })
        .await
    }

    /// `false` when it is not there.
    pub async fn delete_connection(&self, id: Uuid) -> DomainResult<bool> {
        self.write("device.connections.delete.failed", move |db| {
            let sql = "DELETE FROM connections WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }
}
