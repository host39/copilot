//! Chats with their tool choices and approvals.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ApprovedTool, Chat, ChatCursor, ChatFork, ChatId, ChatQuery, ChatRepository, ChatSummary,
    DomainResult, Page, RecordKind, UserId,
};
use copilot_records::rows::ChatRow;
use rusqlite::params;
use serde::Deserialize;
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, fields, time};
use crate::store::error::StoreResult;
use crate::store::files::{copy_files, stored_bytes};
use crate::store::messages::{ContextFields, MessageFields, insert_context, insert_message};

const CHAT: &str = "SELECT c.*, \
     (SELECT json_group_array(s.tool_server_id ORDER BY s.tool_server_id) \
       FROM chat_tool_servers s WHERE s.chat_id = c.id) AS \"override_ids [json]\", \
     (SELECT json_group_array(json(iif(s.enabled, 'true', 'false')) ORDER BY s.tool_server_id) \
       FROM chat_tool_servers s WHERE s.chat_id = c.id) AS \"override_enabled [json]\", \
     (SELECT json_group_array(a.tool_server_id ORDER BY a.tool_server_id, a.tool_name) \
       FROM chat_tool_approvals a WHERE a.chat_id = c.id) AS \"approval_ids [json]\", \
     (SELECT json_group_array(a.tool_name ORDER BY a.tool_server_id, a.tool_name) \
       FROM chat_tool_approvals a WHERE a.chat_id = c.id) AS \"approval_names [json]\"";

/// Whether the chat changed since it was last opened, and whether its last answer waits for a
/// decision about a tool.
const FLAGS: &str = "c.last_read_at IS NULL OR c.updated_at > c.last_read_at \
     AS \"unread [boolean]\", \
     EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id \
       AND m.status = 'awaiting_approval' AND m.role = 'assistant' \
       AND NOT EXISTS (SELECT 1 FROM messages later WHERE later.chat_id = m.chat_id \
         AND later.role = 'assistant' AND (later.seq, later.id) > (m.seq, m.id))) \
     AS \"awaiting_approval [boolean]\", \
     (SELECT count(*) FROM notes n WHERE n.chat_id = c.id AND NOT n.deleted) AS notes";

/// What the person turned off or narrowed for a chat holds for its copy too.
const FORKED_CHOICES: [&str; 3] = [
    "INSERT INTO chat_memories_off (chat_id, memory_id) \
     SELECT ?1, memory_id FROM chat_memories_off WHERE chat_id = ?2",
    "INSERT INTO chat_access (chat_id, mode) SELECT ?1, mode FROM chat_access WHERE chat_id = ?2",
    "INSERT INTO chat_access_chats (chat_id, readable_id) \
     SELECT ?1, readable_id FROM chat_access_chats WHERE chat_id = ?2",
];

#[derive(Deserialize)]
struct SummaryRow {
    #[serde(flatten)]
    chat: ChatRow,
    unread: bool,
    awaiting_approval: bool,
    notes: u32,
}

/// Adds the chat's tool choices and approvals, except those for servers that are gone.
fn join_rows(db: &Db<'_>, row: &ChatRow) -> StoreResult<()> {
    for (server, enabled) in row.override_ids.iter().zip(&row.override_enabled) {
        db.execute(
            "INSERT INTO chat_tool_servers (chat_id, tool_server_id, enabled) \
             SELECT ?1, id, ?3 FROM tool_servers WHERE id = ?2",
            params![row.id.to_string(), server.to_string(), enabled],
        )?;
    }
    let tools = row.approval_ids.iter().zip(&row.approval_names);
    approve(db, row.id, tools.map(|(server, name)| (*server, name)))
}

/// Adds approvals that are not there yet, if the chat and the server are.
fn approve<'a>(
    db: &Db<'_>,
    chat: Uuid,
    tools: impl Iterator<Item = (Uuid, &'a String)>,
) -> StoreResult<()> {
    for (server, name) in tools {
        db.execute(
            "INSERT INTO chat_tool_approvals (chat_id, tool_server_id, tool_name) \
             SELECT c.id, t.id, ?3 FROM chats c, tool_servers t WHERE c.id = ?1 AND t.id = ?2 \
             ON CONFLICT DO NOTHING",
            params![chat.to_string(), server.to_string(), name],
        )?;
    }
    Ok(())
}

fn insert(db: &Db<'_>, row: &ChatRow) -> StoreResult<()> {
    db.insert("chats", &fields(row)?)?;
    join_rows(db, row)
}

#[async_trait]
impl ChatRepository for Store {
    async fn list(&self, _user: UserId, query: ChatQuery) -> DomainResult<Page<ChatSummary>> {
        let limit = query.limit as usize;
        let rows: Vec<SummaryRow> = self
            .read("device.chats.list.failed", move |db| {
                let sql = format!(
                    "{CHAT}, {FLAGS} FROM chats c \
                     WHERE NOT c.ended AND (?1 IS NULL OR c.persona_id = ?1) \
                     AND (?2 IS NULL OR c.schedule_id = ?2) \
                     AND (?3 IS NULL OR c.pinned = ?3) \
                     AND (?4 IS NULL OR iif(?4, c.schedule_id IS NOT NULL, \
                       c.schedule_id IS NULL AND c.caller_chat_id IS NULL)) \
                     AND (?5 IS NULL OR (c.caller_chat_id IS NOT NULL) = ?5) \
                     AND (?6 IS NULL OR (c.id = c.persona_id) = ?6) \
                     AND (?10 IS NULL OR (c.closed_at IS NOT NULL) = ?10) \
                     AND (?7 IS NULL OR (c.updated_at, c.id) < (?7, ?8)) \
                     ORDER BY c.updated_at DESC, c.id DESC LIMIT ?9"
                );
                db.all(
                    &sql,
                    params![
                        query.persona.map(|id| id.to_string()),
                        query.schedule.map(|id| id.to_string()),
                        query.pinned,
                        query.scheduled,
                        query.delegated,
                        query.main,
                        query.cursor.map(|cursor| time(cursor.updated_at)),
                        query.cursor.map(|cursor| cursor.id.to_string()),
                        // One more than the page, to know whether another page follows.
                        i64::from(query.limit) + 1,
                        query.closed,
                    ],
                )
            })
            .await?;
        let has_more = rows.len() > limit;
        let items = rows
            .into_iter()
            .take(limit)
            .map(|row| {
                Ok(ChatSummary {
                    chat: Chat::try_from(row.chat)?,
                    unread: row.unread,
                    awaiting_approval: row.awaiting_approval,
                    notes: row.notes,
                })
            })
            .collect::<DomainResult<Vec<_>>>()?;
        let last = items.last().filter(|_| has_more);
        let next = last.map(|last| ChatCursor {
            updated_at: last.chat.updated_at(),
            id: last.chat.id(),
        });
        Ok(Page { items, next })
    }

    async fn get(&self, _user: UserId, id: ChatId) -> DomainResult<Option<Chat>> {
        let row: Option<ChatRow> = self
            .read("device.chats.get.failed", move |db| {
                let sql = format!("{CHAT} FROM chats c WHERE c.id = ?1 AND NOT c.ended");
                db.one(&sql, [id.to_string()])
            })
            .await?;
        row.map(Chat::try_from).transpose()
    }

    async fn insert(&self, chat: &Chat) -> DomainResult<()> {
        let row = ChatRow::from(chat);
        self.write("device.chats.insert.failed", move |db| insert(db, &row))
            .await
    }

    async fn insert_main(&self, chat: &Chat) -> DomainResult<()> {
        let row = ChatRow::from(chat);
        self.write("device.chats.insert-main.failed", move |db| {
            db.insert_new("chats", &fields(&row)?)?;
            db.give_way(RecordKind::Chat, row.id)
        })
        .await
    }

    async fn insert_fork(&self, fork: &ChatFork, quota: u64) -> DomainResult<bool> {
        let key = "device.chats.fork.failed";
        let chat = ChatRow::from(&fork.chat);
        let messages: Vec<_> = fork.messages.iter().map(MessageFields::from).collect();
        let context = fork
            .context
            .as_ref()
            .map(|context| ContextFields::new(fork.chat.id(), context, self.clock.now()));
        let files: Vec<_> = fork.files.iter().map(|file| (file.from, file.to)).collect();
        // The copies need the content, which may still be on the server only.
        for (from, _) in &files {
            self.fetch(*from).await?;
        }
        self.write(key, move |db| {
            if !files.is_empty() {
                let copied = stored_bytes(db, Some(files.iter().map(|(from, _)| *from)))?;
                if stored_bytes(db, None::<[_; 0]>)?.saturating_add(copied) > quota {
                    return Ok(false);
                }
            }
            insert(db, &chat)?;
            for message in messages {
                insert_message(db, message)?;
            }
            if let Some(context) = context {
                insert_context(db, context)?;
            }
            copy_files(db, chat.id, &files)?;
            if let Some(from) = chat.forked_from_id {
                for statement in FORKED_CHOICES {
                    db.execute(statement, [chat.id.to_string(), from.to_string()])?;
                }
            }
            Ok(true)
        })
        .await
    }

    async fn set_title(&self, _user: UserId, id: ChatId, title: &str) -> DomainResult<bool> {
        let title = title.to_owned();
        self.write("device.chats.set-title.failed", move |db| {
            let sql = "UPDATE chats SET title = ?2 WHERE id = ?1 AND title = ''";
            Ok(db.execute(sql, [id.to_string(), title])? > 0)
        })
        .await
    }

    async fn clear_instructions(
        &self,
        _user: UserId,
        id: ChatId,
        saved: &str,
    ) -> DomainResult<bool> {
        let saved = saved.to_owned();
        self.write("device.chats.clear-instructions.failed", move |db| {
            let sql = "UPDATE chats SET instructions = '' WHERE id = ?1 AND instructions = ?2";
            Ok(db.execute(sql, [id.to_string(), saved])? > 0)
        })
        .await
    }

    async fn update(&self, chat: &Chat) -> DomainResult<()> {
        let row = ChatRow::from(chat);
        self.write("device.chats.update.failed", move |db| {
            let columns = [
                "model_id",
                "schedule_id",
                "pinned",
                "voice_replies",
                "title",
                "instructions",
                "reasoning",
                "builtin_tools",
                "tags",
            ];
            if db.update("chats", "id", &fields(&row)?, &columns)? {
                // The caller replaces the choices. Approvals only grow: another request may have
                // approved a tool since the chat was read.
                let sql = "DELETE FROM chat_tool_servers WHERE chat_id = ?1";
                db.execute(sql, [row.id.to_string()])?;
                join_rows(db, &row)?;
            }
            Ok(())
        })
        .await
    }

    async fn approve(
        &self,
        _user: UserId,
        chat: ChatId,
        tools: &[ApprovedTool],
    ) -> DomainResult<()> {
        let tools = tools.to_vec();
        self.write("device.chats.approve.failed", move |db| {
            let tools = tools.iter().map(|tool| (tool.server_id.uuid(), &tool.name));
            approve(db, chat.uuid(), tools)
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: ChatId) -> DomainResult<bool> {
        self.write("device.chats.delete.failed", move |db| {
            let sql = "DELETE FROM chats WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn close(&self, _user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool> {
        self.write("device.chats.close.failed", move |db| {
            let id = id.to_string();
            let sql = "UPDATE chats SET closed_at = ?2 WHERE id = ?1 AND closed_at IS NULL \
                       AND id <> persona_id AND NOT EXISTS (SELECT 1 FROM messages m \
                         WHERE m.chat_id = ?1 AND m.status IN ('streaming', 'awaiting_approval'))";
            if db.execute(sql, [&id, &time(at)])? == 0 {
                return Ok(false);
            }
            db.execute("DELETE FROM chat_tool_approvals WHERE chat_id = ?1", [&id])?;
            Ok(true)
        })
        .await
    }

    async fn reopen(&self, _user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<bool> {
        self.write("device.chats.reopen.failed", move |db| {
            let id = id.to_string();
            let ended = "SELECT ended FROM chats WHERE id = ?1";
            if db.value::<bool>(ended, [&id])? != Some(false) {
                return Ok(false);
            }
            for sql in [
                "DELETE FROM notes WHERE chat_id = ?1 AND corrected_at IS NULL \
                 AND created_at >= (SELECT closed_at FROM chats WHERE id = ?1)",
                "DELETE FROM chat_summaries WHERE chat_id = ?1 \
                 AND created_at >= (SELECT closed_at FROM chats WHERE id = ?1)",
            ] {
                db.execute(sql, [&id])?;
            }
            let sql = "UPDATE chats SET closed_at = NULL, last_read_at = ?2 \
                       WHERE id = ?1 AND closed_at IS NOT NULL";
            Ok(db.execute(sql, [&id, &time(at)])? > 0)
        })
        .await
    }

    async fn mark_read(&self, _user: UserId, id: ChatId, at: DateTime<Utc>) -> DomainResult<()> {
        self.write("device.chats.mark-read.failed", move |db| {
            let sql = "UPDATE chats SET last_read_at = ?2 WHERE id = ?1";
            db.execute(sql, [id.to_string(), time(at)])?;
            Ok(())
        })
        .await
    }
}
