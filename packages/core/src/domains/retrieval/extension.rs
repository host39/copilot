//! Search in a turn: `search_files` and `search_chats`, which the model calls when it needs to.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::retrieval::entities::ChatFilter;
use crate::domains::retrieval::service::RetrievalService;
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::constants::{CHAT_PASSAGE_CHARS, CHAT_RESULT_CHARS};
use crate::shared::errors::{DomainError, DomainResult};

pub const SEARCH_FILES: &str = "search_files";
pub const SEARCH_CHATS: &str = "search_chats";
/// The note on the search tools, when one is offered.
pub const SEARCH_NOTE: &str = "Search when the answer may be in the user's files or other chats \
     and is not in this one. Name the file, with its page or heading if it has one, or the chat each fact comes from.";

#[async_trait]
impl Extension for RetrievalService {
    /// Each tool only when there is something to search.
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut offer = Offer::default();
        if !turn.tools || !turn.settings.switches().search {
            return Ok(offer);
        }
        let documents = turn.settings.switches().documents;
        let files = self.files(turn.actor, turn.chat, documents).await?;
        if !files.is_empty() {
            offer.tools.push(files_spec(documents));
        }
        if self.scope(turn.actor, turn.chat).await?.is_some() {
            offer.tools.push(chats_spec());
        }
        if !offer.tools.is_empty() {
            offer.notes.push(SEARCH_NOTE.to_owned());
        }
        Ok(offer)
    }

    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        if name != SEARCH_FILES && name != SEARCH_CHATS {
            return None;
        }
        if !turn.settings.switches().search {
            return Some(Err(DomainError::validation("The user turned search off.")));
        }
        Some(if name == SEARCH_FILES {
            self.files_found(turn, arguments).await
        } else {
            self.chats_found(turn, arguments).await
        })
    }
}

impl RetrievalService {
    async fn files_found(
        &self,
        turn: &ExtensionTurn<'_>,
        arguments: &Value,
    ) -> DomainResult<Value> {
        let query = text(arguments, "query")?
            .ok_or_else(|| DomainError::validation("search_files needs a query."))?;
        let documents = turn.settings.switches().documents;
        let found = self
            .search_files(turn.actor, turn.chat, &query, documents)
            .await?;
        let mut result = json!({
            "passages": found
                .passages
                .iter()
                .map(|passage| {
                    let mut item = json!({
                        "file": passage.name,
                        "file_id": passage.file_id.to_string(),
                        "part": passage.part,
                        "text": passage.text,
                    });
                    if let Some(page) = passage.page {
                        item["page"] = json!(page);
                    }
                    if let Some(heading) = &passage.heading {
                        item["heading"] = json!(heading);
                    }
                    item
                })
                .collect::<Vec<_>>()
        });
        if !found.unread.is_empty() {
            result["not_searched"] = found
                .unread
                .iter()
                .map(|(file, reason)| json!({"file": file, "reason": reason}))
                .collect();
        }
        Ok(result)
    }

    async fn chats_found(
        &self,
        turn: &ExtensionTurn<'_>,
        arguments: &Value,
    ) -> DomainResult<Value> {
        let filter = ChatFilter {
            query: text(arguments, "query")?,
            chat: text(arguments, "chat_id")?
                .map(|id| {
                    id.parse()
                        .map_err(|_| DomainError::validation("chat_id is not a chat's id."))
                })
                .transpose()?,
            after: time(arguments, "after")?,
            before: time(arguments, "before")?,
        };
        let found = self.search_chats(turn.actor, turn.chat, &filter).await?;
        let mut left = CHAT_RESULT_CHARS;
        let mut messages = Vec::new();
        for passage in &found {
            let text: String = passage.text.chars().take(CHAT_PASSAGE_CHARS).collect();
            let Some(rest) = left.checked_sub(text.chars().count()) else {
                break;
            };
            left = rest;
            messages.push(json!({
                "chat": passage.chat_title,
                "chat_id": passage.chat_id.to_string(),
                "message_id": passage.message_id.to_string(),
                "from": passage.role.as_str(),
                "at": passage.at.to_rfc3339(),
                "text": text,
            }));
        }
        Ok(json!({
            "now": self.clock.now().to_rfc3339(),
            "more": messages.len() < found.len(),
            "messages": messages,
        }))
    }
}

/// An optional text argument; blank counts as none.
fn text(arguments: &Value, name: &str) -> DomainResult<Option<String>> {
    match &arguments[name] {
        Value::Null => Ok(None),
        Value::String(value) => Ok(Some(value.trim().to_owned()).filter(|text| !text.is_empty())),
        _ => Err(DomainError::validation(format!("{name} must be text."))),
    }
}

fn time(arguments: &Value, name: &str) -> DomainResult<Option<DateTime<Utc>>> {
    text(arguments, name)?
        .map(|value| {
            DateTime::parse_from_rfc3339(&value)
                .map(|at| at.to_utc())
                .map_err(|_| {
                    DomainError::validation(format!(
                        "{name} must be a time like 2026-01-31T08:00:00Z."
                    ))
                })
        })
        .transpose()
}

fn files_spec(documents: bool) -> ToolSpec {
    let kinds = if documents {
        "text files and documents"
    } else {
        "text files"
    };
    ToolSpec {
        alias: ToolAlias::builtin(SEARCH_FILES),
        description: format!(
            "Search the {kinds} of this chat and its project that are not in the conversation. \
             Returns the passages that match best."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Words the passage contains."}
            },
            "required": ["query"],
            "additionalProperties": false
        }),
    }
}

fn chats_spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(SEARCH_CHATS),
        description: "Read messages of the user's other chats. With query, the messages that \
                      match best; without it, the latest ones. The result says what time it is \
                      now, so call it once to work out today."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Words the message contains."},
                "chat_id": {"type": "string", "description": "Only this chat, by the id of an earlier result."},
                "after": {"type": "string", "description": "Only messages from this time on, for example 2026-01-31T00:00:00Z."},
                "before": {"type": "string", "description": "Only messages before this time."}
            },
            "additionalProperties": false
        }),
    }
}
