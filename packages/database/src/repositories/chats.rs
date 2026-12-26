//! `ChatRepository`, `MessageRepository`, and `TurnContextRepository` on Postgres (`chats`,
//! `chat_tool_servers`, `chat_tool_approvals`, `messages`, `turn_contexts`): chats with their join
//! rows, the chat list and search, messages with their tail changes (which also delete the
//! chat files only the deleted messages named), decisions under a row lock, and startup
//! recovery.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::shared::constants::MESSAGE_TURNS;
use copilot_core::{
    ApprovedTool, CallDecision, Chat, ChatCursor, ChatFork, ChatId, ChatQuery, ChatRepository,
    ChatSummary, ContextHash, DomainError, DomainResult, FileId, INTERRUPTED, Message, MessageId,
    MessagePage, MessageRange, MessageRepository, ModelId, Page, PersonaId, ProviderId,
    ReasoningLevel, ScheduleId, SearchHit, Tags, TurnContext, TurnContextRepository, UserId,
};
use copilot_records::rows::{ChatRow, ContextRow, MessageRow};
use copilot_records::{
    DetailsRecord, PartRecord, ProviderStateRecord, SnapshotFileRecord, SnapshotToolRecord,
    UsageRecord,
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::repositories::content::Content;
use crate::repositories::files::{copy_documents, lock_storage};
use crate::repositories::notes::drop_notes;
use crate::repositories::search;
use crate::repositories::store::{PgStore, failed, json};

/// Copies a chat's choices for the optional features to its fork: `$1` the fork, `$2` the chat,
/// `$3` the user.
const FORKED_CHOICES: [&str; 3] = [
    "INSERT INTO chat_memories_off (chat_id, memory_id, user_id) \
     SELECT $1, memory_id, user_id FROM chat_memories_off WHERE chat_id = $2 AND user_id = $3",
    "INSERT INTO chat_access (chat_id, user_id, mode) \
     SELECT $1, user_id, mode FROM chat_access WHERE chat_id = $2 AND user_id = $3",
    "INSERT INTO chat_access_chats (chat_id, readable_id, user_id) \
     SELECT $1, readable_id, user_id FROM chat_access_chats WHERE chat_id = $2 AND user_id = $3",
];

const CHAT_COLUMNS: &str = "c.created_at, c.updated_at, c.last_read_at, c.closed_at, c.id, c.user_id, \
     c.persona_id, c.model_id, c.schedule_id, c.forked_from_id, c.caller_chat_id, c.pinned, \
     c.voice_replies, c.title, c.instructions, c.reasoning, c.builtin_tools, c.tags, \
     ARRAY(SELECT s.tool_server_id FROM chat_tool_servers s WHERE s.chat_id = c.id \
       ORDER BY s.tool_server_id) AS override_ids, \
     ARRAY(SELECT s.enabled FROM chat_tool_servers s WHERE s.chat_id = c.id \
       ORDER BY s.tool_server_id) AS override_enabled, \
     ARRAY(SELECT a.tool_server_id FROM chat_tool_approvals a WHERE a.chat_id = c.id \
       ORDER BY a.tool_server_id, a.tool_name) AS approval_ids, \
     ARRAY(SELECT a.tool_name FROM chat_tool_approvals a WHERE a.chat_id = c.id \
       ORDER BY a.tool_server_id, a.tool_name) AS approval_names";

/// A chat list row: the chat with its sidebar flags. `unread`: changed since the user last
/// opened it. `awaiting_approval`: its latest assistant message waits for a tool decision (the
/// partial index on open messages finds the candidates).
const SUMMARY_COLUMNS: &str = "(c.last_read_at IS NULL OR c.updated_at > c.last_read_at) \
     AS unread, \
     EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id AND m.user_id = c.user_id \
       AND m.status = 'awaiting_approval' AND m.role = 'assistant' \
       AND NOT EXISTS (SELECT 1 FROM messages later WHERE later.chat_id = m.chat_id \
         AND later.role = 'assistant' AND later.seq > m.seq)) AS awaiting_approval, \
     (SELECT count(*)::integer FROM notes n WHERE n.chat_id = c.id AND NOT n.deleted) AS notes";

#[derive(sqlx::FromRow)]
struct SummaryRow {
    #[sqlx(flatten)]
    chat: ChatRow<Vec<u8>, Vec<u8>>,
    unread: bool,
    awaiting_approval: bool,
    notes: i32,
}

fn open_chat(store: &PgStore, user: UserId, row: ChatRow<Vec<u8>, Vec<u8>>) -> DomainResult<Chat> {
    let content = store.content(user, "chats", row.id);
    Chat::try_from(ChatRow {
        title: content.open("title", &row.title)?,
        instructions: content.open("instructions", &row.instructions)?,
        tags: row
            .tags
            .map(|value| content.open_json("tags", &value))
            .transpose()?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        last_read_at: row.last_read_at,
        closed_at: row.closed_at,
        id: row.id,
        user_id: row.user_id,
        persona_id: row.persona_id,
        model_id: row.model_id,
        schedule_id: row.schedule_id,
        forked_from_id: row.forked_from_id,
        caller_chat_id: row.caller_chat_id,
        pinned: row.pinned,
        voice_replies: row.voice_replies,
        reasoning: row.reasoning,
        builtin_tools: row.builtin_tools,
        override_ids: row.override_ids,
        override_enabled: row.override_enabled,
        approval_ids: row.approval_ids,
        approval_names: row.approval_names,
    })
}

/// Sealing is randomized. A locked comparison keeps the existing conditional-update behavior.
async fn change_text(
    store: &PgStore,
    user: UserId,
    chat: ChatId,
    column: &'static str,
    expected: &str,
    value: &str,
    key: &'static str,
) -> DomainResult<bool> {
    let content = store.content(user, "chats", chat.uuid());
    let mut tx = store.pool().begin().await.map_err(failed(key))?;
    let read = format!("SELECT {column} FROM chats WHERE id = $1 AND user_id = $2 FOR UPDATE");
    let stored: Option<Vec<u8>> = sqlx::query_scalar(sqlx::AssertSqlSafe(read))
        .bind(chat.uuid())
        .bind(user.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
    let Some(stored) = stored else {
        return Ok(false);
    };
    if content.open(column, &stored)? != expected {
        return Ok(false);
    }
    let write = format!("UPDATE chats SET {column} = $3 WHERE id = $1 AND user_id = $2");
    sqlx::query(sqlx::AssertSqlSafe(write))
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(content.seal(column, value)?)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
    tx.commit().await.map_err(failed(key))?;
    Ok(true)
}

fn builtin(chat: &Chat) -> Option<Vec<&'static str>> {
    chat.builtin_tools()
        .map(|tools| tools.iter().map(|tool| tool.as_str()).collect())
}

/// Tool servers `t` that user `$2` may use: their own, and the shared ones granted to them (or
/// shared with everyone).
const USABLE_SERVER: &str = "(t.user_id = $2 OR (t.shared AND (t.audience = 'everyone' \
     OR EXISTS (SELECT 1 FROM tool_server_grants g \
       WHERE g.tool_server_id = t.id AND g.user_id = $2))))";

/// Writes the chat's `chat_tool_servers` and `chat_tool_approvals` rows, skipping servers the
/// user no longer has (deleted since the chat was read; their rows went with them).
async fn join_rows(tx: &mut Transaction<'_, Postgres>, chat: &Chat) -> DomainResult<()> {
    let overrides = chat.tool_overrides();
    if !overrides.is_empty() {
        let servers: Vec<Uuid> = overrides.iter().map(|row| row.server_id.uuid()).collect();
        let enabled: Vec<bool> = overrides.iter().map(|row| row.enabled).collect();
        let sql = format!(
            "INSERT INTO chat_tool_servers (chat_id, tool_server_id, user_id, enabled) \
             SELECT $1, rows.server, $2, rows.enabled \
             FROM UNNEST($3::uuid[], $4::boolean[]) AS rows (server, enabled) \
             WHERE EXISTS (SELECT 1 FROM tool_servers t \
               WHERE t.id = rows.server AND {USABLE_SERVER})"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(chat.id().uuid())
            .bind(chat.user_id().uuid())
            .bind(&servers)
            .bind(&enabled)
            .execute(&mut **tx)
            .await
            .map_err(failed("database.chats.tool-servers.failed"))?;
    }
    approvals(&mut **tx, chat.user_id(), chat.id(), chat.approved_tools()).await
}

/// Adds `chat_tool_approvals` rows, skipping existing ones, servers the user no longer has, and
/// a chat that is not the user's (or is gone).
async fn approvals<'c, E>(
    executor: E,
    user: UserId,
    chat: ChatId,
    tools: &[ApprovedTool],
) -> DomainResult<()>
where
    E: sqlx::Executor<'c, Database = Postgres>,
{
    if tools.is_empty() {
        return Ok(());
    }
    let servers: Vec<Uuid> = tools.iter().map(|tool| tool.server_id.uuid()).collect();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    let sql = format!(
        "INSERT INTO chat_tool_approvals (chat_id, tool_server_id, user_id, tool_name) \
         SELECT $1, rows.server, $2, rows.name \
         FROM UNNEST($3::uuid[], $4::text[]) AS rows (server, name) \
         WHERE EXISTS (SELECT 1 FROM tool_servers t \
           WHERE t.id = rows.server AND {USABLE_SERVER}) \
         AND EXISTS (SELECT 1 FROM chats c WHERE c.id = $1 AND c.user_id = $2) \
         ON CONFLICT DO NOTHING"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(&servers)
        .bind(&names)
        .execute(executor)
        .await
        .map_err(failed("database.chats.tool-approvals.failed"))?;
    Ok(())
}

/// Inserts `chat` with its join rows, inside `tx`.
async fn insert_chat(
    store: &PgStore,
    tx: &mut Transaction<'_, Postgres>,
    chat: &Chat,
    conflict: &str,
    key: &'static str,
) -> DomainResult<()> {
    let content = store.content(chat.user_id(), "chats", chat.id().uuid());
    let sql = format!(
        "INSERT INTO chats (created_at, updated_at, last_read_at, id, user_id, persona_id, \
         model_id, schedule_id, forked_from_id, caller_chat_id, pinned, voice_replies, title, \
         instructions, reasoning, builtin_tools, tags, closed_at, past_answers, past_calls) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20){conflict}",
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(chat.created_at())
        .bind(chat.updated_at())
        .bind(chat.last_read_at())
        .bind(chat.id().uuid())
        .bind(chat.user_id().uuid())
        .bind(chat.persona_id().uuid())
        .bind(chat.model_id().map(ModelId::uuid))
        .bind(chat.schedule_id().map(ScheduleId::uuid))
        .bind(chat.forked_from_id().map(ChatId::uuid))
        .bind(chat.caller_chat_id().map(ChatId::uuid))
        .bind(chat.pinned())
        .bind(chat.voice_replies())
        .bind(content.seal("title", chat.title())?)
        .bind(content.seal("instructions", chat.instructions())?)
        .bind(chat.reasoning().map(ReasoningLevel::as_str))
        .bind(builtin(chat))
        .bind(
            chat.tags()
                .map(Tags::as_slice)
                .map(|tags| content.seal_json("tags", tags))
                .transpose()?,
        )
        .bind(chat.closed_at())
        .bind(content.seal("past_answers", "[]")?)
        .bind(content.seal("past_calls", "[]")?)
        .execute(&mut **tx)
        .await
        .map_err(failed(key))?;
    join_rows(tx, chat).await
}

#[async_trait]
impl ChatRepository for PgStore {
    async fn list(&self, user: UserId, query: ChatQuery) -> DomainResult<Page<ChatSummary>> {
        let sql = format!(
            "SELECT {CHAT_COLUMNS}, {SUMMARY_COLUMNS} FROM chats c \
             WHERE c.user_id = $1 AND NOT c.ended \
             AND ($2::uuid IS NULL OR c.persona_id = $2) \
             AND ($3::uuid IS NULL OR c.schedule_id = $3) \
             AND ($4::boolean IS NULL OR c.pinned = $4) \
             AND ($5::boolean IS NULL OR CASE WHEN $5 THEN c.schedule_id IS NOT NULL \
               ELSE c.schedule_id IS NULL AND c.caller_chat_id IS NULL END) \
             AND ($6::boolean IS NULL OR (c.caller_chat_id IS NOT NULL) = $6) \
             AND ($7::boolean IS NULL OR (c.id = c.persona_id) = $7) \
             AND ($8::timestamptz IS NULL OR (c.updated_at, c.id) < ($8, $9::uuid)) \
             AND ($11::boolean IS NULL OR (c.closed_at IS NOT NULL) = $11) \
             ORDER BY c.updated_at DESC, c.id DESC LIMIT $10"
        );
        let limit = query.limit as usize;
        let rows: Vec<SummaryRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(query.persona.map(PersonaId::uuid))
            .bind(query.schedule.map(ScheduleId::uuid))
            .bind(query.pinned)
            .bind(query.scheduled)
            .bind(query.delegated)
            .bind(query.main)
            .bind(query.cursor.map(|cursor| cursor.updated_at))
            .bind(query.cursor.map(|cursor| cursor.id.uuid()))
            // One more than the page, to know whether another page follows.
            .bind(i64::from(query.limit) + 1)
            .bind(query.closed)
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.chats.list.failed"))?;
        let more = rows.len() > limit;
        let items = rows
            .into_iter()
            .take(limit)
            .map(|row| {
                Ok(ChatSummary {
                    chat: open_chat(self, user, row.chat)?,
                    unread: row.unread,
                    awaiting_approval: row.awaiting_approval,
                    notes: row.notes.cast_unsigned(),
                })
            })
            .collect::<DomainResult<Vec<_>>>()?;
        let next = if more {
            items.last().map(|last| ChatCursor {
                updated_at: last.chat.updated_at(),
                id: last.chat.id(),
            })
        } else {
            None
        };
        Ok(Page { items, next })
    }

    async fn get(&self, user: UserId, id: ChatId) -> DomainResult<Option<Chat>> {
        let sql = format!(
            "SELECT {CHAT_COLUMNS} FROM chats c \
             WHERE c.id = $1 AND c.user_id = $2 AND NOT c.ended"
        );
        let row: Option<ChatRow<Vec<u8>, Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.chats.get.failed"))?;
        row.map(|row| open_chat(self, user, row)).transpose()
    }

    async fn insert(&self, chat: &Chat) -> DomainResult<()> {
        let key = "database.chats.insert.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert_chat(self, &mut tx, chat, "", key).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn insert_main(&self, chat: &Chat) -> DomainResult<()> {
        let key = "database.chats.insert-main.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert_chat(self, &mut tx, chat, " ON CONFLICT DO NOTHING", key).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn insert_fork(&self, fork: &ChatFork, quota: u64) -> DomainResult<bool> {
        let key = "database.chats.fork.failed";
        let chat = &fork.chat;
        let user = chat.user_id();
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let (sources, copies): (Vec<Uuid>, Vec<Uuid>) = fork
            .files
            .iter()
            .map(|file| (file.from.uuid(), file.to.uuid()))
            .unzip();
        if !sources.is_empty() {
            let used = lock_storage(&mut tx, user, key).await?;
            let added: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(size_bytes + COALESCE(text_bytes, 0)), 0)::bigint FROM files \
                 WHERE user_id = $1 AND id = ANY($2)",
            )
            .bind(user.uuid())
            .bind(&sources)
            .fetch_one(&mut *tx)
            .await
            .map_err(failed(key))?;
            if used.saturating_add(u64::try_from(added).unwrap_or_default()) > quota {
                return Ok(false);
            }
        }
        insert_chat(self, &mut tx, chat, "", key).await?;
        for message in &fork.messages {
            insert(self, &mut tx, user, message, key).await?;
        }
        if let Some(context) = &fork.context {
            insert_context(self, &mut *tx, user, chat.id(), context, key).await?;
        }
        if !sources.is_empty() {
            sqlx::query(
                "INSERT INTO files (created_at, size_bytes, token_estimate, page_count, id, \
                 user_id, chat_id, included, name, media_type, sha256) \
                 SELECT f.created_at, f.size_bytes, f.token_estimate, f.page_count, \
                 pairs.copy, f.user_id, $2, f.included, f.name, f.media_type, f.sha256 \
                 FROM files f JOIN UNNEST($3::uuid[], $4::uuid[]) AS pairs (source, copy) \
                 ON pairs.source = f.id WHERE f.user_id = $1",
            )
            .bind(user.uuid())
            .bind(chat.id().uuid())
            .bind(&sources)
            .bind(&copies)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
            sqlx::query(
                "INSERT INTO file_contents (file_id, bytes) \
                 SELECT pairs.copy, c.bytes FROM file_contents c \
                 JOIN UNNEST($2::uuid[], $3::uuid[]) AS pairs (source, copy) \
                 ON pairs.source = c.file_id \
                 JOIN files f ON f.id = pairs.copy AND f.user_id = $1",
            )
            .bind(user.uuid())
            .bind(&sources)
            .bind(&copies)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
            copy_documents(&mut tx, user, &sources, &copies, key).await?;
        }
        // What the user turned off or narrowed for the chat holds for its copy.
        for statement in FORKED_CHOICES {
            sqlx::query(statement)
                .bind(chat.id().uuid())
                .bind(chat.forked_from_id().map(ChatId::uuid))
                .bind(user.uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn set_title(&self, user: UserId, id: ChatId, title: &str) -> DomainResult<bool> {
        change_text(
            self,
            user,
            id,
            "title",
            "",
            title,
            "database.chats.set-title.failed",
        )
        .await
    }

    async fn clear_instructions(
        &self,
        user: UserId,
        id: ChatId,
        saved: &str,
    ) -> DomainResult<bool> {
        change_text(
            self,
            user,
            id,
            "instructions",
            saved,
            "",
            "database.chats.clear-instructions.failed",
        )
        .await
    }

    async fn update(&self, chat: &Chat) -> DomainResult<()> {
        let content = self.content(chat.user_id(), "chats", chat.id().uuid());
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(failed("database.chats.update.failed"))?;
        let updated = sqlx::query(
            "UPDATE chats SET model_id = $3, schedule_id = $4, pinned = $5, \
             voice_replies = $6, title = $7, instructions = $8, reasoning = $9, \
             builtin_tools = $10, tags = $11 WHERE id = $1 AND user_id = $2",
        )
        .bind(chat.id().uuid())
        .bind(chat.user_id().uuid())
        .bind(chat.model_id().map(ModelId::uuid))
        .bind(chat.schedule_id().map(ScheduleId::uuid))
        .bind(chat.pinned())
        .bind(chat.voice_replies())
        .bind(content.seal("title", chat.title())?)
        .bind(content.seal("instructions", chat.instructions())?)
        .bind(chat.reasoning().map(ReasoningLevel::as_str))
        .bind(builtin(chat))
        .bind(
            chat.tags()
                .map(Tags::as_slice)
                .map(|tags| content.seal_json("tags", tags))
                .transpose()?,
        )
        .execute(&mut *tx)
        .await
        .map_err(failed("database.chats.update.failed"))?
        .rows_affected();
        if updated > 0 {
            // The overrides are the caller's to replace. Approvals only grow here: `chat` may
            // have been read before another request approved a tool for the chat.
            sqlx::query("DELETE FROM chat_tool_servers WHERE chat_id = $1 AND user_id = $2")
                .bind(chat.id().uuid())
                .bind(chat.user_id().uuid())
                .execute(&mut *tx)
                .await
                .map_err(failed("database.chats.update.failed"))?;
            join_rows(&mut tx, chat).await?;
        }
        tx.commit()
            .await
            .map_err(failed("database.chats.update.failed"))
    }

    async fn approve(
        &self,
        user: UserId,
        chat: ChatId,
        tools: &[ApprovedTool],
    ) -> DomainResult<()> {
        approvals(self.pool(), user, chat, tools).await
    }

    async fn delete(&self, user: UserId, id: ChatId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM chats WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.chats.delete.failed"))?
            .rows_affected();
        Ok(deleted > 0)
    }

    async fn close(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool> {
        let key = "database.chats.close.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let closed = sqlx::query(
            "UPDATE chats c SET closed_at = $3 WHERE c.id = $1 AND c.user_id = $2 \
             AND c.closed_at IS NULL AND c.id <> c.persona_id \
             AND NOT EXISTS (SELECT FROM messages m WHERE m.chat_id = c.id \
               AND m.status IN ('streaming', 'awaiting_approval'))",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(at)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if closed == 0 {
            return Ok(false);
        }
        sqlx::query("DELETE FROM chat_tool_approvals WHERE chat_id = $1")
            .bind(id.uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn reopen(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool> {
        let key = "database.chats.reopen.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let closed_at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT closed_at FROM chats \
             WHERE id = $1 AND user_id = $2 AND closed_at IS NOT NULL AND NOT ended FOR UPDATE",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        let Some(closed_at) = closed_at else {
            return Ok(false);
        };
        for sql in [
            "DELETE FROM notes WHERE chat_id = $1 AND created_at >= $2 AND corrected_at IS NULL",
            "DELETE FROM chat_summaries WHERE chat_id = $1 AND created_at >= $2",
        ] {
            sqlx::query(sql)
                .bind(id.uuid())
                .bind(closed_at)
                .execute(&mut *tx)
                .await
                .map_err(failed(key))?;
        }
        sqlx::query("UPDATE chats SET closed_at = NULL, last_read_at = $2 WHERE id = $1")
            .bind(id.uuid())
            .bind(at)
            .execute(&mut *tx)
            .await
            .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn mark_read(&self, user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<()> {
        sqlx::query("UPDATE chats SET last_read_at = $3 WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .bind(at)
            .execute(self.pool())
            .await
            .map_err(failed("database.chats.mark-read.failed"))?;
        Ok(())
    }
}

const MESSAGE_COLUMNS: &str = "created_at, updated_at, id, user_id, chat_id, model_id, \
     provider_id, role, status, finish_reason, context_hash, parts, provider_state, usage, \
     details, error";

fn open_message(
    store: &PgStore,
    user: UserId,
    row: MessageRow<Vec<u8>, Vec<u8>>,
) -> DomainResult<Message> {
    let fields = store.content(user, "messages", row.id);
    Message::try_from(MessageRow {
        parts: fields.open_json("parts", &row.parts)?,
        provider_state: row
            .provider_state
            .map(|bytes| fields.open_json("provider_state", &bytes))
            .transpose()?,
        details: row
            .details
            .map(|bytes| fields.open_json("details", &bytes))
            .transpose()?,
        error: row
            .error
            .map(|bytes| fields.open("error", &bytes))
            .transpose()?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        id: row.id,
        user_id: row.user_id,
        chat_id: row.chat_id,
        model_id: row.model_id,
        provider_id: row.provider_id,
        role: row.role,
        status: row.status,
        finish_reason: row.finish_reason,
        context_hash: row.context_hash,
        usage: row.usage,
    })
}

/// Only the version and numeric token counters remain queryable in usage.
struct Stored {
    parts: Vec<u8>,
    provider_state: Option<Vec<u8>>,
    usage: Option<UsageRecord>,
    details: Option<Vec<u8>>,
    error: Option<Vec<u8>>,
    text_content: Vec<u8>,
}

impl Stored {
    fn new(store: &PgStore, user: UserId, message: &Message) -> DomainResult<Self> {
        let content = store.content(user, "messages", message.id().uuid());
        let provider_state = message
            .provider_state()
            .map(|value| {
                let record = ProviderStateRecord::new(
                    value.clone(),
                    message.provider_id(),
                    message.model_id(),
                );
                content.seal_json("provider_state", &record)
            })
            .transpose()?;
        Ok(Self {
            parts: seal_parts(&content, message)?,
            provider_state,
            usage: message.usage().copied().map(UsageRecord::from),
            details: message
                .details()
                .map(|details| content.seal_json("details", &DetailsRecord::from(details)))
                .transpose()?,
            error: message
                .error()
                .map(|error| content.seal("error", error))
                .transpose()?,
            text_content: content.seal("text_content", &message.text_content())?,
        })
    }
}

fn seal_parts(content: &Content<'_>, message: &Message) -> DomainResult<Vec<u8>> {
    let parts: Vec<_> = message.parts().iter().map(PartRecord::from).collect();
    content.seal_json("parts", &parts)
}

/// A message written for `user` must be the user's.
fn owned(user: UserId, message: &Message) -> DomainResult<()> {
    if message.user_id() == user {
        Ok(())
    } else {
        Err(DomainError::Internal {
            key: "database.messages.owner.mismatch".to_owned(),
            source: None,
        })
    }
}

/// Moves the chat to the top of the recent list (`updated_at`).
async fn touch(
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    chat: ChatId,
    at: DateTime<Utc>,
) -> DomainResult<()> {
    sqlx::query("UPDATE chats SET updated_at = $3 WHERE id = $1 AND user_id = $2")
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(at)
        .execute(&mut **tx)
        .await
        .map_err(failed("database.chats.touch.failed"))?;
    Ok(())
}

/// Deletes the files of `ids` that `chat` still owns (a file moved to a persona stays), inside
/// `tx`. Their bytes go with them (`ON DELETE CASCADE`).
async fn drop_orphans(
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    chat: ChatId,
    ids: &[FileId],
    key: &'static str,
) -> DomainResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = ids.iter().map(|id| id.uuid()).collect();
    sqlx::query("DELETE FROM files WHERE id = ANY($1) AND user_id = $2 AND chat_id = $3")
        .bind(&ids)
        .bind(user.uuid())
        .bind(chat.uuid())
        .execute(&mut **tx)
        .await
        .map_err(failed(key))?;
    Ok(())
}

/// Inserts `message` (the next `seq`), inside `tx`.
async fn insert(
    store: &PgStore,
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    message: &Message,
    key: &'static str,
) -> DomainResult<()> {
    let stored = Stored::new(store, user, message)?;
    sqlx::query(
        "INSERT INTO messages (created_at, updated_at, id, user_id, chat_id, model_id, \
         provider_id, role, status, finish_reason, context_hash, parts, provider_state, \
         usage, details, error, text_content) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(message.created_at())
    .bind(message.updated_at())
    .bind(message.id().uuid())
    .bind(user.uuid())
    .bind(message.chat_id().uuid())
    .bind(message.model_id().map(ModelId::uuid))
    .bind(message.provider_id().map(ProviderId::uuid))
    .bind(message.role().as_str())
    .bind(message.status().as_str())
    .bind(message.finish_reason().map(|reason| reason.as_str()))
    .bind(message.context_hash().map(|hash| hash.as_bytes().to_vec()))
    .bind(stored.parts)
    .bind(stored.provider_state)
    .bind(stored.usage.map(json))
    .bind(stored.details)
    .bind(stored.error)
    .bind(stored.text_content)
    .execute(&mut **tx)
    .await
    .map_err(failed(key))?;
    Ok(())
}

#[async_trait]
impl MessageRepository for PgStore {
    async fn history(&self, user: UserId, chat: ChatId) -> DomainResult<Vec<Message>> {
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE chat_id = $1 AND user_id = $2 \
             ORDER BY seq"
        );
        let rows: Vec<MessageRow<Vec<u8>, Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(chat.uuid())
            .bind(user.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.messages.history.failed"))?;
        rows.into_iter()
            .map(|row| open_message(self, user, row))
            .collect()
    }

    async fn page(
        &self,
        user: UserId,
        chat: ChatId,
        range: MessageRange,
    ) -> DomainResult<MessagePage> {
        let key = "database.messages.page.failed";
        // The turn of `from`, else the newest turns, else (there are fewer) all of them.
        let (start, earlier): (i64, bool) = sqlx::query_as(
            "WITH part AS (SELECT id, seq, role FROM messages WHERE chat_id = $1 AND user_id = $2 \
               AND ($3::uuid IS NULL \
                 OR seq < (SELECT seq FROM messages WHERE id = $3 AND chat_id = $1))) \
             SELECT start, EXISTS (SELECT 1 FROM part WHERE seq < start) FROM ( \
               SELECT CASE WHEN EXISTS (SELECT 1 FROM part WHERE id = $4) \
               THEN coalesce((SELECT max(seq) FROM part WHERE role = 'user' \
                 AND seq <= (SELECT seq FROM part WHERE id = $4)), 0) \
               ELSE coalesce((SELECT seq FROM part WHERE role = 'user' \
                 ORDER BY seq DESC OFFSET $5 LIMIT 1), 0) END) AS found (start)",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(range.before.map(MessageId::uuid))
        .bind(range.from.map(MessageId::uuid))
        .bind(MESSAGE_TURNS as i64 - 1)
        .fetch_one(self.pool())
        .await
        .map_err(failed(key))?;
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE chat_id = $1 AND user_id = $2 \
             AND seq >= $3 AND ($4::uuid IS NULL \
               OR seq < (SELECT seq FROM messages WHERE id = $4 AND chat_id = $1)) \
             ORDER BY seq"
        );
        let rows: Vec<MessageRow<Vec<u8>, Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(chat.uuid())
            .bind(user.uuid())
            .bind(start)
            .bind(range.before.map(MessageId::uuid))
            .fetch_all(self.pool())
            .await
            .map_err(failed(key))?;
        Ok(MessagePage {
            items: rows
                .into_iter()
                .map(|row| open_message(self, user, row))
                .collect::<DomainResult<_>>()?,
            earlier,
        })
    }

    async fn append(&self, user: UserId, message: &Message) -> DomainResult<()> {
        owned(user, message)?;
        let key = "database.messages.append.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert(self, &mut tx, user, message, key).await?;
        touch(&mut tx, user, message.chat_id(), message.updated_at()).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn update(&self, user: UserId, message: &Message) -> DomainResult<()> {
        owned(user, message)?;
        let stored = Stored::new(self, user, message)?;
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(failed("database.messages.update.failed"))?;
        // The model and connection are set once, at append; a delete may have cleared them
        // since (`ON DELETE SET NULL`), and writing them back would break the foreign keys.
        let updated = sqlx::query(
            "UPDATE messages SET updated_at = $3, status = $4, finish_reason = $5, \
             context_hash = $6, parts = $7, provider_state = $8, usage = $9, details = $10, \
             error = $11, text_content = $12 WHERE id = $1 AND user_id = $2",
        )
        .bind(message.id().uuid())
        .bind(user.uuid())
        .bind(message.updated_at())
        .bind(message.status().as_str())
        .bind(message.finish_reason().map(|reason| reason.as_str()))
        .bind(message.context_hash().map(|hash| hash.as_bytes().to_vec()))
        .bind(stored.parts)
        .bind(stored.provider_state)
        .bind(stored.usage.map(json))
        .bind(stored.details)
        .bind(stored.error)
        .bind(stored.text_content)
        .execute(&mut *tx)
        .await
        .map_err(failed("database.messages.update.failed"))?
        .rows_affected();
        if updated > 0 {
            touch(&mut tx, user, message.chat_id(), message.updated_at()).await?;
        }
        tx.commit()
            .await
            .map_err(failed("database.messages.update.failed"))
    }

    async fn replace_tail(
        &self,
        user: UserId,
        chat: ChatId,
        from: MessageId,
        message: &Message,
        orphans: &[FileId],
    ) -> DomainResult<()> {
        owned(user, message)?;
        let key = "database.messages.replace-tail.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // An unknown `from` matches nothing (`seq >= NULL`), so only the append happens.
        let at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT created_at FROM messages WHERE id = $1 AND chat_id = $2 AND user_id = $3",
        )
        .bind(from.uuid())
        .bind(chat.uuid())
        .bind(user.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed(key))?;
        drop_notes(&mut tx, chat, at, key).await?;
        sqlx::query(
            "DELETE FROM messages WHERE chat_id = $1 AND user_id = $2 AND seq >= \
             (SELECT seq FROM messages WHERE id = $3 AND chat_id = $1 AND user_id = $2)",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(from.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        drop_orphans(&mut tx, user, chat, orphans, key).await?;
        insert(self, &mut tx, user, message, key).await?;
        touch(&mut tx, user, message.chat_id(), message.updated_at()).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn delete_after(
        &self,
        user: UserId,
        chat: ChatId,
        after: MessageId,
        orphans: &[FileId],
    ) -> DomainResult<u64> {
        let key = "database.messages.delete-after.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT min(created_at) FROM messages WHERE chat_id = $1 AND user_id = $2 AND seq > \
             (SELECT seq FROM messages WHERE id = $3 AND chat_id = $1 AND user_id = $2)",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(after.uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(failed(key))?;
        drop_notes(&mut tx, chat, at, key).await?;
        let deleted = sqlx::query(
            "DELETE FROM messages WHERE chat_id = $1 AND user_id = $2 AND seq > \
             (SELECT seq FROM messages WHERE id = $3 AND chat_id = $1 AND user_id = $2)",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(after.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?
        .rows_affected();
        if deleted > 0 {
            drop_orphans(&mut tx, user, chat, orphans, key).await?;
            touch(&mut tx, user, chat, self.now()).await?;
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(deleted)
    }

    async fn decide(
        &self,
        user: UserId,
        message: MessageId,
        decisions: &[CallDecision],
    ) -> DomainResult<bool> {
        let key = "database.messages.decide.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // The row lock makes the check and the write one step: a second decision on the same
        // message waits, then finds it no longer awaiting approval.
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE id = $1 AND user_id = $2 \
             AND status = 'awaiting_approval' FOR UPDATE"
        );
        let row: Option<MessageRow<Vec<u8>, Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(message.uuid())
            .bind(user.uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(failed(key))?;
        let Some(row) = row else {
            return Ok(false);
        };
        let decided = open_message(self, user, row)?.decided(decisions, self.now());
        let content = self.content(user, "messages", message.uuid());
        sqlx::query(
            "UPDATE messages SET updated_at = $3, status = $4, parts = $5, text_content = $6 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(message.uuid())
        .bind(user.uuid())
        .bind(decided.updated_at())
        .bind(decided.status().as_str())
        .bind(seal_parts(&content, &decided)?)
        .bind(content.seal("text_content", &decided.text_content())?)
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        touch(&mut tx, user, decided.chat_id(), decided.updated_at()).await?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn search(&self, user: UserId, query: &str, limit: u32) -> DomainResult<Vec<SearchHit>> {
        search::chats(self, user, query, limit).await
    }

    async fn recover(&self, now: DateTime<Utc>) -> DomainResult<u64> {
        // Only a final assistant message without a result can be mid-round. Inspect the
        // sealed parts under the same row lock as the update. Keep chats' unread flags.
        let key = "database.messages.recover.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        let mut recovered = 0;
        let mut after: Option<Uuid> = None;
        loop {
            let next: Option<(Uuid, Uuid, bool, Vec<u8>)> = sqlx::query_as(
                "SELECT m.id, m.user_id, m.status = 'streaming', m.parts FROM messages m \
                 WHERE ($1::uuid IS NULL OR m.id > $1) AND (m.status = 'streaming' OR \
                   (m.status = 'complete' AND m.role = 'assistant' AND NOT EXISTS ( \
                     SELECT 1 FROM messages later WHERE later.chat_id = m.chat_id \
                     AND later.seq > m.seq AND later.role <> 'user'))) \
                 ORDER BY m.id LIMIT 1 FOR UPDATE",
            )
            .bind(after)
            .fetch_optional(&mut *tx)
            .await
            .map_err(failed(key))?;
            let Some((id, user, streaming, sealed)) = next else {
                break;
            };
            after = Some(id);
            let content = self.content(UserId::new(user), "messages", id);
            if !streaming {
                let parts: Vec<PartRecord> = content.open_json("parts", &sealed)?;
                if !parts
                    .iter()
                    .any(|part| matches!(part, PartRecord::ToolCall { .. }))
                {
                    continue;
                }
            }
            recovered += sqlx::query("UPDATE messages SET status = 'error', error = $3, updated_at = $4 WHERE id = $1 AND user_id = $2")
                .bind(id).bind(user).bind(content.seal("error", INTERRUPTED)?).bind(now)
                .execute(&mut *tx).await.map_err(failed(key))?.rows_affected();
        }
        tx.commit().await.map_err(failed(key))?;
        Ok(recovered)
    }
}

/// Inserts a snapshot unless `chat` already has one with its hash.
async fn insert_context<'c, E>(
    store: &PgStore,
    executor: E,
    user: UserId,
    chat: ChatId,
    context: &TurnContext,
    key: &'static str,
) -> DomainResult<()>
where
    E: sqlx::Executor<'c, Database = Postgres>,
{
    let content = store.content(user, "turn_contexts", context.hash.record_id(chat));
    let tools: Vec<SnapshotToolRecord> =
        context.tools.iter().map(SnapshotToolRecord::from).collect();
    let files: Vec<SnapshotFileRecord> =
        context.files.iter().map(SnapshotFileRecord::from).collect();
    sqlx::query(
        "INSERT INTO turn_contexts (created_at, chat_id, user_id, window_start_id, \
         reasoning, hash, memories, system, summary, tools, files) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
         ON CONFLICT (chat_id, hash) DO NOTHING",
    )
    .bind(store.now())
    .bind(chat.uuid())
    .bind(user.uuid())
    .bind(context.window_start_id.map(MessageId::uuid))
    .bind(context.reasoning.map(ReasoningLevel::as_str))
    .bind(context.hash.as_bytes().to_vec())
    .bind(
        context
            .memories
            .iter()
            .map(|id| id.uuid())
            .collect::<Vec<Uuid>>(),
    )
    .bind(content.seal("system", &context.system)?)
    .bind(
        context
            .summary
            .as_deref()
            .map(|text| content.seal("summary", text))
            .transpose()?,
    )
    .bind(content.seal_json("tools", &tools)?)
    .bind(content.seal_json("files", &files)?)
    .execute(executor)
    .await
    .map_err(failed(key))?;
    Ok(())
}

#[async_trait]
impl TurnContextRepository for PgStore {
    async fn save(&self, user: UserId, chat: ChatId, context: &TurnContext) -> DomainResult<()> {
        let key = "database.turn-contexts.save.failed";
        insert_context(self, self.pool(), user, chat, context, key).await
    }

    async fn get(
        &self,
        user: UserId,
        chat: ChatId,
        hash: &ContextHash,
    ) -> DomainResult<Option<TurnContext>> {
        let row: Option<ContextRow<Vec<u8>, Vec<u8>>> = sqlx::query_as(
            "SELECT window_start_id, reasoning, hash, memories, system, summary, tools, files \
             FROM turn_contexts WHERE chat_id = $1 AND user_id = $2 AND hash = $3",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(hash.as_bytes().to_vec())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.turn-contexts.get.failed"))?;
        let content = self.content(user, "turn_contexts", hash.record_id(chat));
        row.map(|row| {
            TurnContext::try_from(ContextRow {
                system: content.open("system", &row.system)?,
                summary: row
                    .summary
                    .map(|bytes| content.open("summary", &bytes))
                    .transpose()?,
                tools: content.open_json("tools", &row.tools)?,
                files: content.open_json("files", &row.files)?,
                window_start_id: row.window_start_id,
                reasoning: row.reasoning,
                hash: row.hash,
                memories: row.memories,
            })
        })
        .transpose()
    }
}
