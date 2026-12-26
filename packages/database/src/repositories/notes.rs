//! `NoteRepository` on Postgres (`notes`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainResult, Note, NoteChanges, NoteEntry, NoteId, NoteQuery, NoteRepository,
    PersonaId, UserId,
};
use copilot_records::rows::{NoteEntryRow, NoteRow};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

/// The columns of a [`NoteEntryRow`] from the notes `n` and their chats `c`.
macro_rules! entry_columns {
    () => {
        "n.starts_at, n.ends_at, n.created_at, n.corrected_at, n.id, n.chat_id, n.deleted, \
         n.content, c.title AS chat_title, c.persona_id, c.ended AS chat_ended"
    };
}
#[cfg(feature = "retrieval")]
pub(crate) use entry_columns;

pub(super) fn open_entry(
    store: &PgStore,
    user: UserId,
    row: NoteEntryRow<Vec<u8>>,
) -> DomainResult<NoteEntry> {
    let chat_title = store
        .content(user, "chats", row.note.chat_id)
        .open("title", &row.chat_title)?;
    Ok(NoteEntryRow {
        chat_title,
        note: row.note,
        persona_id: row.persona_id,
        chat_ended: row.chat_ended,
    }
    .entry(user))
}

#[async_trait]
impl NoteRepository for PgStore {
    async fn list(
        &self,
        user: UserId,
        query: &NoteQuery,
        limit: u32,
    ) -> DomainResult<Vec<NoteEntry>> {
        let rows: Vec<NoteEntryRow<Vec<u8>>> = sqlx::query_as(concat!(
            "SELECT ",
            entry_columns!(),
            " FROM notes n JOIN chats c ON c.id = n.chat_id \
             WHERE n.user_id = $1 AND NOT n.deleted \
             AND ($2::uuid IS NULL OR c.persona_id = $2) \
             AND ($3::uuid IS NULL OR n.chat_id = $3) \
             AND ($4::text IS NULL OR strpos(lower(n.content), lower($4)) > 0) \
             AND ($5::uuid IS NULL OR n.id < $5) \
             ORDER BY n.id DESC LIMIT $6"
        ))
        .bind(user.uuid())
        .bind(query.persona.map(PersonaId::uuid))
        .bind(query.chat.map(ChatId::uuid))
        .bind(&query.text)
        .bind(query.before.map(NoteId::uuid))
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.notes.list.failed"))?;
        rows.into_iter()
            .map(|row| open_entry(self, user, row))
            .collect()
    }

    async fn get(&self, user: UserId, id: NoteId) -> DomainResult<Option<NoteEntry>> {
        let row: Option<NoteEntryRow<Vec<u8>>> = sqlx::query_as(concat!(
            "SELECT ",
            entry_columns!(),
            " FROM notes n JOIN chats c ON c.id = n.chat_id \
             WHERE n.id = $1 AND n.user_id = $2 AND NOT n.deleted"
        ))
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.notes.get.failed"))?;
        row.map(|row| open_entry(self, user, row)).transpose()
    }

    async fn update(&self, note: &Note) -> DomainResult<bool> {
        let done = sqlx::query(
            "UPDATE notes SET content = $3, corrected_at = $4 \
             WHERE id = $1 AND user_id = $2 AND NOT deleted",
        )
        .bind(note.id.uuid())
        .bind(note.user_id.uuid())
        .bind(&note.content)
        .bind(note.corrected_at)
        .execute(self.pool())
        .await
        .map_err(failed("database.notes.update.failed"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn delete(&self, user: UserId, id: NoteId) -> DomainResult<bool> {
        let key = "database.notes.delete.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let hidden = sqlx::query(
            "UPDATE notes n SET deleted = true \
             WHERE n.id = $1 AND n.user_id = $2 AND NOT n.deleted \
             AND EXISTS (SELECT FROM chat_summaries s WHERE s.chat_id = n.chat_id)",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if hidden > 0 {
            tx.commit().await.map_err(failed(key))?;
            return Ok(true);
        }
        let chat: Option<Uuid> = sqlx::query_scalar(
            "DELETE FROM notes WHERE id = $1 AND user_id = $2 AND NOT deleted RETURNING chat_id",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        // The last note of an ended thread takes with it what the thread was kept for.
        sqlx::query(
            "DELETE FROM chats c WHERE c.id = $1 AND c.ended \
             AND NOT EXISTS (SELECT FROM notes n WHERE n.chat_id = c.id)",
        )
        .bind(chat)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(chat.is_some())
    }

    async fn changes(&self, user: UserId, chat: ChatId) -> DomainResult<NoteChanges> {
        let rows: Vec<NoteRow> = sqlx::query_as(
            "SELECT n.starts_at, n.ends_at, n.created_at, n.corrected_at, n.id, n.chat_id, \
             n.deleted, n.content FROM notes n JOIN chat_summaries s ON s.chat_id = n.chat_id \
             WHERE n.chat_id = $1 AND n.user_id = $2 \
             AND (n.deleted OR n.corrected_at > s.created_at) ORDER BY n.id",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.notes.changes.failed"))?;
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

/// Deletes the notes of a chat that cover any message from `at` on.
pub(crate) async fn drop_notes(
    tx: &mut Transaction<'_, Postgres>,
    chat: ChatId,
    at: Option<DateTime<Utc>>,
    key: &'static str,
) -> DomainResult<()> {
    sqlx::query("DELETE FROM notes WHERE chat_id = $1 AND ends_at >= $2")
        .bind(chat.uuid())
        .bind(at)
        .execute(&mut **tx)
        .await
        .map_err(failed(key))?;
    Ok(())
}
