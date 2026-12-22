//! Memories, and the chats they are off for.

use async_trait::async_trait;
use copilot_core::{
    ChatId, ChatMemory, DomainResult, Memory, MemoryId, MemoryQuery, MemoryRepository, ProjectId,
    UserId,
};
use copilot_records::rows::MemoryRow;
use rusqlite::params;
use serde::Deserialize;

use crate::store::Store;
use crate::store::db::{Db, fields};
use crate::store::error::StoreResult;

#[derive(Deserialize)]
struct ChatMemoryRow {
    #[serde(flatten)]
    memory: MemoryRow,
    on_here: bool,
}

#[async_trait]
impl MemoryRepository for Store {
    async fn list(&self, _user: UserId, query: &MemoryQuery) -> DomainResult<Vec<Memory>> {
        let project = query.project.flatten().map(|id| id.to_string());
        let (at_level, accepted) = (query.project.is_some(), query.accepted);
        let mut rows: Vec<MemoryRow> = self
            .read("device.memories.list.failed", move |db| {
                db.all(
                    "SELECT * FROM memories WHERE (NOT ?1 OR project_id IS ?2) \
                     AND (?3 IS NULL OR accepted = ?3) ORDER BY id DESC",
                    params![at_level, project, accepted],
                )
            })
            .await?;
        if let Some(text) = &query.text {
            // SQLite folds the case of ASCII only.
            let text = text.to_lowercase();
            rows.retain(|row| row.content.to_lowercase().contains(&text));
        }
        rows.into_iter().map(Memory::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: MemoryId) -> DomainResult<Option<Memory>> {
        let row: Option<MemoryRow> = self
            .read("device.memories.get.failed", move |db| {
                db.one("SELECT * FROM memories WHERE id = ?1", [id.to_string()])
            })
            .await?;
        row.map(Memory::try_from).transpose()
    }

    async fn insert(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        let row = MemoryRow::from(memory);
        self.write("device.memories.insert.failed", move |db| {
            let has_room = others(db, &row)? < limit;
            if has_room {
                db.insert("memories", &fields(row)?)?;
            }
            Ok(has_room)
        })
        .await
    }

    async fn update(&self, memory: &Memory, limit: usize) -> DomainResult<bool> {
        let row = MemoryRow::from(memory);
        self.write("device.memories.update.failed", move |db| {
            let has_room = others(db, &row)? < limit;
            if has_room {
                let columns = ["updated_at", "accepted", "enabled", "content"];
                db.update("memories", "id", &fields(row)?, &columns)?;
            }
            Ok(has_room)
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: MemoryId) -> DomainResult<bool> {
        self.write("device.memories.delete.failed", move |db| {
            let sql = "DELETE FROM memories WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn of_chat(
        &self,
        _user: UserId,
        chat: ChatId,
        project: Option<ProjectId>,
    ) -> DomainResult<Vec<ChatMemory>> {
        let rows: Vec<ChatMemoryRow> = self
            .read("device.memories.of-chat.failed", move |db| {
                db.all(
                    "SELECT m.*, NOT EXISTS (SELECT 1 FROM chat_memories_off o \
                     WHERE o.chat_id = ?1 AND o.memory_id = m.id) AS \"on_here [boolean]\" \
                     FROM memories m WHERE m.accepted AND m.enabled \
                     AND (m.project_id IS NULL OR m.project_id = ?2) ORDER BY m.id",
                    params![chat.to_string(), project.map(|id| id.to_string())],
                )
            })
            .await?;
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
        _user: UserId,
        chat: ChatId,
        memory: MemoryId,
        enabled: bool,
    ) -> DomainResult<()> {
        let statement = if enabled {
            "DELETE FROM chat_memories_off WHERE chat_id = ?1 AND memory_id = ?2"
        } else {
            "INSERT INTO chat_memories_off (chat_id, memory_id) VALUES (?1, ?2) \
             ON CONFLICT DO NOTHING"
        };
        self.write("device.memories.set-for-chat.failed", move |db| {
            db.execute(statement, [chat.to_string(), memory.to_string()])?;
            Ok(())
        })
        .await
    }
}

/// How many other memories there are of its level and state.
fn others(db: &Db<'_>, row: &MemoryRow) -> StoreResult<usize> {
    let sql = "SELECT count(*) FROM memories \
         WHERE project_id IS ?1 AND accepted = ?2 AND id <> ?3";
    let project = row.project_id.map(|id| id.to_string());
    let count: Option<u32> = db.value(sql, params![project, row.accepted, row.id.to_string()])?;
    Ok(count.unwrap_or_default() as usize)
}
