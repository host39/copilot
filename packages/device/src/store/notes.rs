//! Notes on earlier messages.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainResult, Note, NoteChanges, NoteEntry, NoteId, NoteQuery, NoteRepository, UserId,
};
use copilot_records::rows::{NoteEntryRow, NoteRow};
use rusqlite::params;

use crate::store::Store;
use crate::store::db::{Db, fields, time};
use crate::store::error::StoreResult;

/// The columns of a [`NoteEntryRow`] from the notes `n` and their chats `c`.
pub(super) const ENTRY: &str = "n.starts_at, n.ends_at, n.created_at, n.corrected_at, n.id, \
     n.chat_id, n.deleted, n.content, c.title AS chat_title, c.persona_id, c.ended AS chat_ended";

#[async_trait]
impl NoteRepository for Store {
    async fn list(
        &self,
        user: UserId,
        query: &NoteQuery,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let persona = query.persona.map(|id| id.to_string());
        let chat = query.chat.map(|id| id.to_string());
        let before = query.before.map(|id| id.to_string());
        let mut rows: Vec<NoteEntryRow> = self
            .read("device.notes.list.failed", move |db| {
                let sql = format!(
                    "SELECT {ENTRY} FROM notes n JOIN chats c ON c.id = n.chat_id \
                     WHERE NOT n.deleted AND NOT n.replaced AND (?1 IS NULL OR c.persona_id = ?1) \
                     AND (?2 IS NULL OR n.chat_id = ?2) AND (?3 IS NULL OR n.id < ?3) \
                     ORDER BY n.id DESC"
                );
                db.all(&sql, params![persona, chat, before])
            })
            .await?;
        if let Some(text) = &query.text {
            // SQLite folds the case of ASCII only.
            let text = text.to_lowercase();
            rows.retain(|row| row.note.content.to_lowercase().contains(&text));
        }
        rows.truncate(limit as usize);
        Ok(rows.into_iter().map(|row| row.entry(user)).collect())
    }

    async fn get(&self, user: UserId, id: NoteId) -> DomainResult<Option<NoteEntry>> {
        let row: Option<NoteEntryRow> = self
            .read("device.notes.get.failed", move |db| {
                let sql = format!(
                    "SELECT {ENTRY} FROM notes n JOIN chats c ON c.id = n.chat_id \
                     WHERE n.id = ?1 AND NOT n.deleted AND NOT n.replaced"
                );
                db.one(&sql, [id.to_string()])
            })
            .await?;
        Ok(row.map(|row| row.entry(user)))
    }

    async fn update(&self, note: &Note) -> DomainResult<bool> {
        let (id, content) = (note.id.to_string(), note.content.clone());
        let corrected_at = note.corrected_at.map(time);
        self.write("device.notes.update.failed", move |db| {
            let sql = "UPDATE notes SET content = ?2, corrected_at = ?3 \
                       WHERE id = ?1 AND NOT deleted AND NOT replaced";
            Ok(db.execute(sql, params![id, content, corrected_at])? > 0)
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: NoteId) -> DomainResult<bool> {
        self.write("device.notes.delete.failed", move |db| {
            let id = id.to_string();
            let sql = "UPDATE notes SET deleted = 1 WHERE id = ?1 AND NOT deleted AND NOT replaced \
                       AND EXISTS (SELECT 1 FROM chat_summaries s WHERE s.chat_id = notes.chat_id)";
            if db.execute(sql, [&id])? > 0 {
                return Ok(true);
            }
            let sql = "SELECT chat_id FROM notes WHERE id = ?1 AND NOT deleted AND NOT replaced";
            let Some(chat) = db.value::<String>(sql, [&id])? else {
                return Ok(false);
            };
            db.execute("DELETE FROM notes WHERE id = ?1", [&id])?;
            // The last note of an ended thread takes with it what the thread was kept for.
            db.execute(
                "DELETE FROM chats WHERE id = ?1 AND ended \
                 AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.chat_id = chats.id)",
                [&chat],
            )?;
            Ok(true)
        })
        .await
    }

    async fn changes(&self, _user: UserId, chat: ChatId) -> DomainResult<NoteChanges> {
        let rows: Vec<NoteRow> = self
            .read("device.notes.changes.failed", move |db| {
                db.all(
                    "SELECT n.* FROM notes n JOIN chat_summaries s ON s.chat_id = n.chat_id \
                     WHERE n.chat_id = ?1 AND (n.deleted OR n.corrected_at > s.created_at) \
                     ORDER BY n.id",
                    [chat.to_string()],
                )
            })
            .await?;
        let mut changes = NoteChanges::default();
        for row in rows {
            if row.deleted {
                changes.deleted.push((NoteId::new(row.id), row.content));
            } else {
                changes.corrected.push(row.content);
            }
        }
        Ok(changes)
    }
}

/// Adds the notes of a compaction. Those from `since` on are replaced, and `forgotten`, a list of
/// ids, are deleted.
pub(super) fn save_notes(
    db: &Db<'_>,
    chat: &str,
    notes: Vec<NoteRow>,
    since: Option<DateTime<Utc>>,
    forgotten: &str,
) -> StoreResult<()> {
    if let Some(since) = since {
        let sql = "UPDATE notes SET replaced = 1 WHERE chat_id = ?1 AND starts_at >= ?2 \
                   AND corrected_at IS NULL AND NOT deleted AND NOT replaced";
        db.execute(sql, [chat, &time(since)])?;
    }
    let sql = "DELETE FROM notes WHERE chat_id = ?1 AND deleted \
               AND id IN (SELECT value FROM json_each(?2))";
    db.execute(sql, [chat, forgotten])?;
    for note in notes {
        db.insert("notes", &fields(note)?)?;
    }
    Ok(())
}
