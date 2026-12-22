//! `ChatRepository`, `MessageRepository`, and `TurnContextRepository` on Postgres (`chats`,
//! `chat_tool_servers`, `chat_tool_approvals`, `messages`, `turn_contexts`): chats with their join
//! rows, the chat list and search, messages with their tail changes (which also delete the
//! chat files only the deleted messages named), decisions under a row lock, and startup
//! recovery.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    AnswerDetails, ApprovedTool, BuiltinTool, CallDecision, Chat, ChatCursor, ChatFork, ChatId,
    ChatParts, ChatQuery, ChatRepository, ChatSummary, ContextHash, DomainError, DomainResult,
    FileId, INTERRUPTED, MemoryId, Message, MessageId, MessageParts, MessageRepository, ModelId,
    Page, Part, ProjectId, ProviderId, ReasoningLevel, ScheduleId, SearchHit, ServerOverride,
    SnapshotFile, SnapshotTool, Tags, ToolServerId, TurnContext, TurnContextRepository, Usage,
    UserId,
};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::records::{
    DetailsRecord, PartRecord, ProviderStateRecord, SnapshotFileRecord, SnapshotToolRecord,
    UsageRecord,
};
use crate::repositories::files::{copy_documents, lock_storage};
use crate::repositories::store::{PgStore, failed, invalid, json, record, text};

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

const CHAT_COLUMNS: &str = "c.created_at, c.updated_at, c.last_read_at, c.id, c.user_id, \
     c.project_id, c.model_id, c.schedule_id, c.forked_from_id, c.caller_chat_id, c.pinned, \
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
         AND later.role = 'assistant' AND later.seq > m.seq)) AS awaiting_approval";

#[derive(sqlx::FromRow)]
struct SummaryRow {
    #[sqlx(flatten)]
    chat: ChatRow,
    unread: bool,
    awaiting_approval: bool,
}

/// A chat with its tool overrides and approvals, each as parallel arrays.
#[derive(sqlx::FromRow)]
struct ChatRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    last_read_at: Option<DateTime<Utc>>,
    id: Uuid,
    user_id: Uuid,
    project_id: Option<Uuid>,
    model_id: Option<Uuid>,
    schedule_id: Option<Uuid>,
    forked_from_id: Option<Uuid>,
    caller_chat_id: Option<Uuid>,
    pinned: bool,
    voice_replies: bool,
    title: String,
    instructions: String,
    reasoning: Option<String>,
    builtin_tools: Option<Vec<String>>,
    tags: Option<Vec<String>>,
    override_ids: Vec<Uuid>,
    override_enabled: Vec<bool>,
    approval_ids: Vec<Uuid>,
    approval_names: Vec<String>,
}

impl TryFrom<ChatRow> for Chat {
    type Error = DomainError;

    fn try_from(row: ChatRow) -> DomainResult<Self> {
        let builtin_tools = row
            .builtin_tools
            .map(|tools| {
                tools
                    .iter()
                    .map(|tool| text::<BuiltinTool>(tool, "database.chats.builtin-tools.invalid"))
                    .collect::<DomainResult<Vec<_>>>()
            })
            .transpose()?;
        Ok(Self::restore(ChatParts {
            id: ChatId::new(row.id),
            user_id: UserId::new(row.user_id),
            project_id: row.project_id.map(ProjectId::new),
            model_id: row.model_id.map(ModelId::new),
            schedule_id: row.schedule_id.map(ScheduleId::new),
            forked_from_id: row.forked_from_id.map(ChatId::new),
            caller_chat_id: row.caller_chat_id.map(ChatId::new),
            title: row.title,
            instructions: row.instructions,
            reasoning: reasoning(row.reasoning.as_deref(), "database.chats.reasoning.invalid")?,
            builtin_tools,
            approved_tools: row
                .approval_ids
                .into_iter()
                .zip(row.approval_names)
                .map(|(server, name)| ApprovedTool {
                    server_id: ToolServerId::new(server),
                    name,
                })
                .collect(),
            tool_overrides: row
                .override_ids
                .into_iter()
                .zip(row.override_enabled)
                .map(|(server, enabled)| ServerOverride {
                    server_id: ToolServerId::new(server),
                    enabled,
                })
                .collect(),
            tags: row.tags.map(Tags::restore),
            pinned: row.pinned,
            voice_replies: row.voice_replies,
            last_read_at: row.last_read_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

fn reasoning(value: Option<&str>, key: &'static str) -> DomainResult<Option<ReasoningLevel>> {
    value.map(|level| text(level, key)).transpose()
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
    tx: &mut Transaction<'_, Postgres>,
    chat: &Chat,
    key: &'static str,
) -> DomainResult<()> {
    sqlx::query(
        "INSERT INTO chats (created_at, updated_at, last_read_at, id, user_id, project_id, \
         model_id, schedule_id, forked_from_id, caller_chat_id, pinned, voice_replies, title, \
         instructions, reasoning, builtin_tools, tags) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(chat.created_at())
    .bind(chat.updated_at())
    .bind(chat.last_read_at())
    .bind(chat.id().uuid())
    .bind(chat.user_id().uuid())
    .bind(chat.project_id().map(ProjectId::uuid))
    .bind(chat.model_id().map(ModelId::uuid))
    .bind(chat.schedule_id().map(ScheduleId::uuid))
    .bind(chat.forked_from_id().map(ChatId::uuid))
    .bind(chat.caller_chat_id().map(ChatId::uuid))
    .bind(chat.pinned())
    .bind(chat.voice_replies())
    .bind(chat.title())
    .bind(chat.instructions())
    .bind(chat.reasoning().map(ReasoningLevel::as_str))
    .bind(builtin(chat))
    .bind(chat.tags().map(Tags::as_slice))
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
             WHERE c.user_id = $1 \
             AND ($2::uuid IS NULL OR c.project_id = $2) \
             AND ($3::uuid IS NULL OR c.schedule_id = $3) \
             AND ($4::boolean IS NULL OR c.pinned = $4) \
             AND ($5::boolean IS NULL OR CASE WHEN $5 THEN c.schedule_id IS NOT NULL \
               ELSE c.schedule_id IS NULL AND c.caller_chat_id IS NULL END) \
             AND ($6::boolean IS NULL OR (c.caller_chat_id IS NOT NULL) = $6) \
             AND ($7::timestamptz IS NULL OR (c.updated_at, c.id) < ($7, $8::uuid)) \
             ORDER BY c.updated_at DESC, c.id DESC LIMIT $9"
        );
        let limit = query.limit as usize;
        let rows: Vec<SummaryRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(query.project.map(ProjectId::uuid))
            .bind(query.schedule.map(ScheduleId::uuid))
            .bind(query.pinned)
            .bind(query.scheduled)
            .bind(query.delegated)
            .bind(query.cursor.map(|cursor| cursor.updated_at))
            .bind(query.cursor.map(|cursor| cursor.id.uuid()))
            // One more than the page, to know whether another page follows.
            .bind(i64::from(query.limit) + 1)
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.chats.list.failed"))?;
        let more = rows.len() > limit;
        let items = rows
            .into_iter()
            .take(limit)
            .map(|row| {
                Ok(ChatSummary {
                    chat: Chat::try_from(row.chat)?,
                    unread: row.unread,
                    awaiting_approval: row.awaiting_approval,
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
        let sql = format!("SELECT {CHAT_COLUMNS} FROM chats c WHERE c.id = $1 AND c.user_id = $2");
        let row: Option<ChatRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.chats.get.failed"))?;
        row.map(Chat::try_from).transpose()
    }

    async fn insert(&self, chat: &Chat) -> DomainResult<()> {
        let key = "database.chats.insert.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert_chat(&mut tx, chat, key).await?;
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
        insert_chat(&mut tx, chat, key).await?;
        for message in &fork.messages {
            insert(&mut tx, user, message, key).await?;
        }
        if let Some(context) = &fork.context {
            insert_context(&mut *tx, user, chat.id(), context, self.now(), key).await?;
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
        let updated = sqlx::query(
            "UPDATE chats SET title = $3 WHERE id = $1 AND user_id = $2 AND title = ''",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(title)
        .execute(self.pool())
        .await
        .map_err(failed("database.chats.set-title.failed"))?
        .rows_affected();
        Ok(updated > 0)
    }

    async fn clear_instructions(
        &self,
        user: UserId,
        id: ChatId,
        saved: &str,
    ) -> DomainResult<bool> {
        let updated = sqlx::query(
            "UPDATE chats SET instructions = '' \
             WHERE id = $1 AND user_id = $2 AND instructions = $3",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(saved)
        .execute(self.pool())
        .await
        .map_err(failed("database.chats.clear-instructions.failed"))?
        .rows_affected();
        Ok(updated > 0)
    }

    async fn update(&self, chat: &Chat) -> DomainResult<()> {
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(failed("database.chats.update.failed"))?;
        let updated = sqlx::query(
            "UPDATE chats SET project_id = $3, model_id = $4, schedule_id = $5, pinned = $6, \
             voice_replies = $7, title = $8, instructions = $9, reasoning = $10, \
             builtin_tools = $11, tags = $12 WHERE id = $1 AND user_id = $2",
        )
        .bind(chat.id().uuid())
        .bind(chat.user_id().uuid())
        .bind(chat.project_id().map(ProjectId::uuid))
        .bind(chat.model_id().map(ModelId::uuid))
        .bind(chat.schedule_id().map(ScheduleId::uuid))
        .bind(chat.pinned())
        .bind(chat.voice_replies())
        .bind(chat.title())
        .bind(chat.instructions())
        .bind(chat.reasoning().map(ReasoningLevel::as_str))
        .bind(builtin(chat))
        .bind(chat.tags().map(Tags::as_slice))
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

#[derive(sqlx::FromRow)]
struct MessageRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    id: Uuid,
    user_id: Uuid,
    chat_id: Uuid,
    model_id: Option<Uuid>,
    provider_id: Option<Uuid>,
    role: String,
    status: String,
    finish_reason: Option<String>,
    context_hash: Option<Vec<u8>>,
    parts: Value,
    provider_state: Option<Value>,
    usage: Option<Value>,
    details: Option<Value>,
    error: Option<String>,
}

impl TryFrom<MessageRow> for Message {
    type Error = DomainError;

    fn try_from(row: MessageRow) -> DomainResult<Self> {
        let parts: Vec<PartRecord> = record(row.parts, "database.messages.parts.invalid")?;
        let parts = parts
            .into_iter()
            .map(Part::try_from)
            .collect::<Result<Vec<_>, _>>()
            .map_err(invalid("database.messages.parts.invalid"))?;
        let provider_state = row
            .provider_state
            .map(|value| {
                record::<ProviderStateRecord>(value, "database.messages.provider-state.invalid")?
                    .content()
                    .map_err(invalid("database.messages.provider-state.invalid"))
            })
            .transpose()?;
        let usage = row
            .usage
            .map(|value| {
                Usage::try_from(record::<UsageRecord>(
                    value,
                    "database.messages.usage.invalid",
                )?)
                .map_err(invalid("database.messages.usage.invalid"))
            })
            .transpose()?;
        let details = row
            .details
            .map(|value| {
                AnswerDetails::try_from(record::<DetailsRecord>(
                    value,
                    "database.messages.details.invalid",
                )?)
                .map_err(invalid("database.messages.details.invalid"))
            })
            .transpose()?;
        let context_hash = row
            .context_hash
            .map(|bytes| {
                ContextHash::restore(&bytes).ok_or_else(|| DomainError::Internal {
                    key: "database.messages.context-hash.invalid".to_owned(),
                    source: None,
                })
            })
            .transpose()?;
        Ok(Self::restore(MessageParts {
            id: MessageId::new(row.id),
            user_id: UserId::new(row.user_id),
            chat_id: ChatId::new(row.chat_id),
            role: text(&row.role, "database.messages.role.invalid")?,
            status: text(&row.status, "database.messages.status.invalid")?,
            finish_reason: row
                .finish_reason
                .map(|reason| text(&reason, "database.messages.finish-reason.invalid"))
                .transpose()?,
            model_id: row.model_id.map(ModelId::new),
            provider_id: row.provider_id.map(ProviderId::new),
            context_hash,
            parts,
            provider_state,
            usage,
            details,
            error: row.error,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

/// Full-text search over the user's chat titles and message text (`text_content`, whose GIN
/// index is on `to_tsvector('simple', text_content)`). Every word of the search text matches as a
/// prefix: Postgres parses the text into lexemes (`plainto_tsquery`, which accepts any input),
/// and each quoted lexeme gets `:*`. Title matches come first (most recently updated chat
/// first), then message matches by rank, newest first. Snippets are plain text: the title, or
/// the words around the match on one line.
const SEARCH: &str = r#"WITH q AS (
  SELECT to_tsquery('simple', regexp_replace(plainto_tsquery('simple', $2)::text,
    '''( |$)', ''':*\1', 'g')) AS query
),
hits AS (
  (SELECT c.id AS chat_id, NULL::uuid AS message_id, c.title AS body, 0 AS kind,
     1::real AS rank, c.updated_at AS at
   FROM chats c, q
   WHERE c.user_id = $1 AND to_tsvector('simple', c.title) @@ q.query
   ORDER BY c.updated_at DESC, c.id DESC LIMIT $3)
  UNION ALL
  (SELECT m.chat_id, m.id, m.text_content, 1,
     ts_rank(to_tsvector('simple', m.text_content), q.query), m.created_at
   FROM messages m, q
   WHERE m.user_id = $1 AND to_tsvector('simple', m.text_content) @@ q.query
   ORDER BY 5 DESC, m.created_at DESC, m.id DESC LIMIT $3)
),
best AS (
  SELECT * FROM hits
  ORDER BY kind, rank DESC, at DESC, chat_id DESC, message_id DESC
  LIMIT $3
)
SELECT b.chat_id, c.title AS chat_title, b.message_id,
  CASE WHEN b.message_id IS NULL THEN b.body
    ELSE btrim(regexp_replace(ts_headline('simple', b.body, q.query,
      'StartSel="", StopSel="", MaxWords=24, MinWords=8'), '\s+', ' ', 'g'))
  END AS snippet
FROM best b JOIN chats c ON c.id = b.chat_id AND c.user_id = $1, q
ORDER BY b.kind, b.rank DESC, b.at DESC, b.chat_id DESC, b.message_id DESC"#;

#[derive(sqlx::FromRow)]
struct SearchRow {
    chat_id: Uuid,
    chat_title: String,
    message_id: Option<Uuid>,
    snippet: String,
}

/// The stored `jsonb` values of a message: parts, provider state, usage, and details.
struct Stored {
    parts: Vec<PartRecord>,
    provider_state: Option<ProviderStateRecord>,
    usage: Option<UsageRecord>,
    details: Option<DetailsRecord>,
}

impl Stored {
    fn new(message: &Message) -> Self {
        Self {
            parts: message.parts().iter().map(PartRecord::from).collect(),
            provider_state: message.provider_state().map(|content| {
                ProviderStateRecord::new(content.clone(), message.provider_id(), message.model_id())
            }),
            usage: message.usage().copied().map(UsageRecord::from),
            details: message.details().map(DetailsRecord::from),
        }
    }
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

/// Deletes the files of `ids` that `chat` still owns (a file moved to a project stays), inside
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
    tx: &mut Transaction<'_, Postgres>,
    user: UserId,
    message: &Message,
    key: &'static str,
) -> DomainResult<()> {
    let stored = Stored::new(message);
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
    .bind(json(stored.parts))
    .bind(stored.provider_state.map(json))
    .bind(stored.usage.map(json))
    .bind(stored.details.map(json))
    .bind(message.error())
    .bind(message.text_content())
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
        let rows: Vec<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(chat.uuid())
            .bind(user.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.messages.history.failed"))?;
        rows.into_iter().map(Message::try_from).collect()
    }

    async fn append(&self, user: UserId, message: &Message) -> DomainResult<()> {
        owned(user, message)?;
        let key = "database.messages.append.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        insert(&mut tx, user, message, key).await?;
        touch(&mut tx, user, message.chat_id(), message.updated_at()).await?;
        tx.commit().await.map_err(failed(key))
    }

    async fn update(&self, user: UserId, message: &Message) -> DomainResult<()> {
        owned(user, message)?;
        let stored = Stored::new(message);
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
        .bind(json(stored.parts))
        .bind(stored.provider_state.map(json))
        .bind(stored.usage.map(json))
        .bind(stored.details.map(json))
        .bind(message.error())
        .bind(message.text_content())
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
        insert(&mut tx, user, message, key).await?;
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
        let row: Option<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(message.uuid())
            .bind(user.uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(failed(key))?;
        let Some(row) = row else {
            return Ok(false);
        };
        let decided = Message::try_from(row)?.decided(decisions, self.now());
        let stored = Stored::new(&decided);
        sqlx::query(
            "UPDATE messages SET updated_at = $3, status = $4, parts = $5, text_content = $6 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(message.uuid())
        .bind(user.uuid())
        .bind(decided.updated_at())
        .bind(decided.status().as_str())
        .bind(json(stored.parts))
        .bind(decided.text_content())
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        touch(&mut tx, user, decided.chat_id(), decided.updated_at()).await?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }

    async fn search(&self, user: UserId, query: &str, limit: u32) -> DomainResult<Vec<SearchHit>> {
        // Text without a letter or digit holds no word to look for (and Postgres would only
        // log a notice).
        if !query.chars().any(char::is_alphanumeric) {
            return Ok(Vec::new());
        }
        let rows: Vec<SearchRow> = sqlx::query_as(SEARCH)
            .bind(user.uuid())
            .bind(query)
            .bind(i64::from(limit))
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.messages.search.failed"))?;
        Ok(rows
            .into_iter()
            .map(|row| SearchHit {
                chat_id: ChatId::new(row.chat_id),
                chat_title: row.chat_title,
                message_id: row.message_id.map(MessageId::new),
                snippet: row.snippet,
            })
            .collect())
    }

    async fn recover(&self, now: DateTime<Utc>) -> DomainResult<u64> {
        // A system write at startup: chats keep their `updated_at`, so nothing turns unread.
        // An answer is saved `complete` before its calls run and the `tool` message follows
        // them, so a complete answer with calls that ends its chat was stopped mid-round.
        let recovered = sqlx::query(
            "UPDATE messages m SET status = 'error', error = $1, updated_at = $2 \
             WHERE m.status = 'streaming' OR (m.status = 'complete' AND m.role = 'assistant' \
             AND m.parts @> '[{\"type\": \"tool_call\"}]' \
             AND NOT EXISTS (SELECT 1 FROM messages later \
             WHERE later.chat_id = m.chat_id AND later.seq > m.seq))",
        )
        .bind(INTERRUPTED)
        .bind(now)
        .execute(self.pool())
        .await
        .map_err(failed("database.messages.recover.failed"))?
        .rows_affected();
        Ok(recovered)
    }
}

#[derive(sqlx::FromRow)]
struct ContextRow {
    window_start_id: Option<Uuid>,
    reasoning: Option<String>,
    hash: Vec<u8>,
    memories: Vec<Uuid>,
    system: String,
    summary: Option<String>,
    tools: Value,
    files: Value,
}

impl TryFrom<ContextRow> for TurnContext {
    type Error = DomainError;

    fn try_from(row: ContextRow) -> DomainResult<Self> {
        let tools: Vec<SnapshotToolRecord> =
            record(row.tools, "database.turn-contexts.tools.invalid")?;
        let files: Vec<SnapshotFileRecord> =
            record(row.files, "database.turn-contexts.files.invalid")?;
        Ok(Self {
            hash: ContextHash::restore(&row.hash).ok_or_else(|| DomainError::Internal {
                key: "database.turn-contexts.hash.invalid".to_owned(),
                source: None,
            })?,
            system: row.system,
            memories: row.memories.into_iter().map(MemoryId::new).collect(),
            summary: row.summary,
            tools: tools
                .into_iter()
                .map(SnapshotTool::try_from)
                .collect::<Result<_, _>>()
                .map_err(invalid("database.turn-contexts.tools.invalid"))?,
            files: files
                .into_iter()
                .map(SnapshotFile::try_from)
                .collect::<Result<_, _>>()
                .map_err(invalid("database.turn-contexts.files.invalid"))?,
            window_start_id: row.window_start_id.map(MessageId::new),
            reasoning: reasoning(
                row.reasoning.as_deref(),
                "database.turn-contexts.reasoning.invalid",
            )?,
        })
    }
}

/// Inserts a snapshot unless `chat` already has one with its hash.
async fn insert_context<'c, E>(
    executor: E,
    user: UserId,
    chat: ChatId,
    context: &TurnContext,
    now: DateTime<Utc>,
    key: &'static str,
) -> DomainResult<()>
where
    E: sqlx::Executor<'c, Database = Postgres>,
{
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
    .bind(now)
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
    .bind(&context.system)
    .bind(&context.summary)
    .bind(json(tools))
    .bind(json(files))
    .execute(executor)
    .await
    .map_err(failed(key))?;
    Ok(())
}

#[async_trait]
impl TurnContextRepository for PgStore {
    async fn save(&self, user: UserId, chat: ChatId, context: &TurnContext) -> DomainResult<()> {
        let key = "database.turn-contexts.save.failed";
        insert_context(self.pool(), user, chat, context, self.now(), key).await
    }

    async fn get(
        &self,
        user: UserId,
        chat: ChatId,
        hash: &ContextHash,
    ) -> DomainResult<Option<TurnContext>> {
        let row: Option<ContextRow> = sqlx::query_as(
            "SELECT window_start_id, reasoning, hash, memories, system, summary, tools, files \
             FROM turn_contexts WHERE chat_id = $1 AND user_id = $2 AND hash = $3",
        )
        .bind(chat.uuid())
        .bind(user.uuid())
        .bind(hash.as_bytes().to_vec())
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.turn-contexts.get.failed"))?;
        row.map(TurnContext::try_from).transpose()
    }
}
