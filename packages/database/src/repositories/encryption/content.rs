//! Translate protected fields between portable records and the final database columns.
//! PostgreSQL puts bytea in JSON as hex and consumes that same representation in
//! jsonb_populate_recordset. Only the sealed form of these fields reaches the staging table.

use std::borrow::Cow;

use copilot_core::{
    ChatId, ContextHash, DomainError, DomainResult, PlainRecord, RecordKind, Tags, UserId,
};
use copilot_records::{PartRecord, UsageRecord, bytea};
use serde_json::Value;
use uuid::Uuid;

use crate::repositories::content::{Content, unreadable};
use crate::repositories::store::PgStore;

struct Fields<'a> {
    content: Content<'a>,
    table: &'static str,
    columns: &'static [&'static str],
}

fn fields(store: &PgStore, user: UserId, kind: RecordKind, id: Uuid) -> Option<Fields<'_>> {
    let (row, columns): (_, &'static [&'static str]) = match kind {
        // Settings are keyed by the authenticated owner, even during restore.
        RecordKind::ToolServer => (
            id,
            &[
                "name",
                "slug",
                "url",
                "command",
                "args",
                "cwd",
                "device",
                "oauth_client_id",
                "oauth_client_issuer",
                "protocol_version",
                "tool_modes",
                "tools_cached",
            ],
        ),
        RecordKind::PluginSource => (id, &["url", "revision", "name", "error", "catalogs"]),
        RecordKind::Plugin => (
            id,
            &[
                "url",
                "revision",
                "key",
                "name",
                "description",
                "version",
                "location",
                "content",
                "module",
            ],
        ),
        RecordKind::Settings => (user.uuid(), &["instructions"]),
        RecordKind::Memory => (id, &["content"]),
        RecordKind::Schedule => (
            id,
            &[
                "name",
                "cron",
                "timezone",
                "prompt",
                "last_error",
                "disabled_reason",
            ],
        ),
        RecordKind::Persona => (id, &["name", "icon", "purpose", "instructions"]),
        RecordKind::Chat => (
            id,
            &[
                "title",
                "instructions",
                "tags",
                "past_answers",
                "past_calls",
            ],
        ),
        RecordKind::Message => (
            id,
            &[
                "parts",
                "provider_state",
                "error",
                "text_content",
                "details",
            ],
        ),
        RecordKind::TurnContext => (id, &["system", "summary", "tools", "files"]),
        _ => return None,
    };
    let table = kind.parts()[0].table;
    Some(Fields {
        content: store.content(user, table, row),
        table,
        columns,
    })
}

fn invalid() -> DomainError {
    DomainError::validation("A record is malformed.")
}

fn main<'a>(
    rows: &'a mut Value,
    table: &str,
    error: fn() -> DomainError,
) -> DomainResult<&'a mut Value> {
    let Some([row]) = rows
        .get_mut(table)
        .and_then(Value::as_array_mut)
        .map(Vec::as_mut_slice)
    else {
        return Err(error());
    };
    Ok(row)
}

/// Restore only the numeric usage record. Derive search text from the same text parts
/// as Message::text_content, even when the device supplied a stale projection.
fn prepare(record: &PlainRecord, row: &mut Value) -> DomainResult<()> {
    match record.kind {
        RecordKind::ToolServer => {
            let slug = row["slug"].as_str().ok_or_else(invalid)?;
            if copilot_core::Slug::parse(slug)?.as_str() != slug {
                return Err(invalid());
            }
            if !row["args"].is_null() {
                serde_json::from_value::<Vec<String>>(row["args"].clone())
                    .map_err(|_| invalid())?;
            }
        }
        RecordKind::Message => {
            let parts: Vec<PartRecord> =
                serde_json::from_value(row["parts"].clone()).map_err(|_| invalid())?;
            let text: Vec<_> = parts
                .iter()
                .filter_map(|part| match part {
                    PartRecord::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            row["text_content"] = Value::String(text.join("\n"));
            if !row["usage"].is_null() {
                let usage: UsageRecord =
                    serde_json::from_value(row["usage"].take()).map_err(|_| invalid())?;
                row["usage"] = serde_json::to_value(usage).map_err(|_| invalid())?;
            }
        }
        RecordKind::Chat => {
            if !row["tags"].is_null() {
                let tags: Vec<String> =
                    serde_json::from_value(row["tags"].clone()).map_err(|_| invalid())?;
                if Tags::parse(&tags)?.as_slice() != tags {
                    return Err(invalid());
                }
            }
            if !row["past_answers"].is_array() || !row["past_calls"].is_array() {
                return Err(invalid());
            }
        }
        RecordKind::TurnContext => {
            // PostgreSQL derives this ID at insertion. Never authenticate a different one.
            let chat = row["chat_id"]
                .as_str()
                .and_then(|id| id.parse().ok())
                .ok_or_else(invalid)?;
            let bytes = row["hash"]
                .as_str()
                .and_then(bytea::from_text)
                .ok_or_else(invalid)?;
            let hash = ContextHash::restore(&bytes).ok_or_else(invalid)?;
            if hash.record_id(ChatId::new(chat)) != record.id {
                return Err(invalid());
            }
        }
        _ => {}
    }
    Ok(())
}

impl Fields<'_> {
    fn convert(&self, rows: &mut Value, opening: bool) -> DomainResult<()> {
        let error = if opening { unreadable } else { invalid };
        let row = main(rows, self.table, error)?;
        for &column in self.columns {
            let optional = matches!(
                (self.table, column),
                ("schedules", "last_error" | "disabled_reason")
                    | (
                        "tool_servers",
                        "url"
                            | "command"
                            | "args"
                            | "cwd"
                            | "device"
                            | "oauth_client_id"
                            | "oauth_client_issuer"
                            | "protocol_version"
                            | "tools_cached"
                    )
                    | ("plugin_sources", "revision" | "error")
                    | ("plugins", "revision" | "version" | "module")
                    | ("chats", "tags")
                    | ("messages", "provider_state" | "error" | "details")
                    | ("turn_contexts", "summary")
            );
            if optional && row[column].is_null() {
                continue;
            }
            let value = row.get_mut(column).ok_or_else(error)?;
            let json = matches!(
                column,
                "args"
                    | "tool_modes"
                    | "tools_cached"
                    | "catalogs"
                    | "tags"
                    | "past_answers"
                    | "past_calls"
                    | "parts"
                    | "provider_state"
                    | "details"
                    | "tools"
                    | "files"
            );
            if opening {
                let sealed = value
                    .as_str()
                    .and_then(bytea::from_text)
                    .ok_or_else(unreadable)?;
                *value = if json {
                    self.content.open_json(column, &sealed)?
                } else {
                    Value::String(self.content.open(column, &sealed)?)
                };
            } else {
                let sealed = if json {
                    self.content.seal_json(column, value)?
                } else {
                    self.content
                        .seal(column, value.as_str().ok_or_else(invalid)?)?
                };
                *value = Value::String(bytea::to_text(&sealed));
            }
        }
        Ok(())
    }
}

fn convert(
    store: &PgStore,
    user: UserId,
    id: Uuid,
    fields: Fields<'_>,
    rows: &mut Value,
    opening: bool,
) -> DomainResult<()> {
    fields.convert(rows, opening)?;
    if fields.table == "chats" && rows.get("chat_summaries").is_some() {
        let table = "chat_summaries";
        let summary = Fields {
            content: store.content(user, table, id),
            table,
            columns: &["summary", "model"],
        };
        summary.convert(rows, opening)?;
    }
    Ok(())
}

pub(super) fn open(store: &PgStore, user: UserId, record: &mut PlainRecord) -> DomainResult<bool> {
    let Some(fields) = fields(store, user, record.kind, record.id) else {
        return Ok(false);
    };
    convert(store, user, record.id, fields, &mut record.rows, true)?;
    Ok(true)
}

pub(super) fn stage<'a>(
    store: &PgStore,
    user: UserId,
    record: &'a PlainRecord,
) -> DomainResult<(Cow<'a, Value>, Option<i32>)> {
    let Some(fields) = fields(store, user, record.kind, record.id) else {
        return Ok((Cow::Borrowed(&record.rows), None));
    };
    let mut rows = record.rows.clone();
    prepare(record, main(&mut rows, fields.table, invalid)?)?;
    // Charge for the portable rows, without ciphertext and hex expansion.
    let bytes = i32::try_from(rows.to_string().len()).map_err(|_| invalid())?;
    convert(store, user, record.id, fields, &mut rows, false)?;
    Ok((Cow::Owned(rows), Some(bytes)))
}
