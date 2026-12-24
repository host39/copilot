//! Search in a turn: `search_files` and `search_chats`, which the model calls when it needs to.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::domains::chat::{Message, Source};
use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::file::StoredFile;
use crate::domains::note::NoteEntry;
use crate::domains::retrieval::citation::{reference, sources};
use crate::domains::retrieval::entities::{ChatFilter, FilePassage};
use crate::domains::retrieval::service::RetrievalService;
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::constants::{
    CHAT_PASSAGE_CHARS, CHAT_RESULT_CHARS, NOTE_PASSAGE_CHARS, NOTE_RESULT_CHARS,
    SEARCH_QUERY_CHARS,
};
use crate::shared::errors::{DomainError, DomainResult};

pub const SEARCH_FILES: &str = "search_files";
pub const READ_PAGES: &str = "read_pages";
pub const SEARCH_CHATS: &str = "search_chats";
/// The note on the search tools, when one is offered.
pub const SEARCH_NOTE: &str = "Search when the answer may be in the user's files, other chats, or \
     older messages, and is not in this chat. Name the file, with its page or heading if it has one, or the chat \
     each fact comes from.";
/// The note while passages have references.
pub const CITE_NOTE: &str = "Each passage of a file has a ref. Right after a statement that a \
     passage supports, write its ref in double square brackets, for example [[1a2b3c4d:14]]. Copy \
     it exactly and never make one up. The user sees it as a numbered source. A scanned passage \
     was read from a picture and can have mistakes.";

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
            if documents {
                offer.tools.push(pages_spec());
                offer.notes.push(CITE_NOTE.to_owned());
            }
        }
        if self.may_search_chats(turn.actor, turn.chat).await? {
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
        if ![SEARCH_FILES, READ_PAGES, SEARCH_CHATS].contains(&name) {
            return None;
        }
        if !turn.settings.switches().search {
            return Some(Err(DomainError::validation("The user turned search off.")));
        }
        Some(match name {
            SEARCH_FILES => self.files_found(turn, arguments).await,
            READ_PAGES => self.pages_read(turn, arguments).await,
            _ => self.chats_found(turn, arguments).await,
        })
    }

    async fn sources(
        &self,
        turn: &ExtensionTurn<'_>,
        history: &[Message],
        text: &str,
    ) -> DomainResult<Vec<Source>> {
        if !turn.settings.switches().documents || !text.contains("[[") {
            return Ok(Vec::new());
        }
        let files = self.all_files(turn.actor, turn.chat).await?;
        Ok(sources(text, history, &files))
    }
}

impl RetrievalService {
    async fn files_found(
        &self,
        turn: &ExtensionTurn<'_>,
        arguments: &Value,
    ) -> DomainResult<Value> {
        let query = query(arguments)?
            .ok_or_else(|| DomainError::validation("search_files needs a query."))?;
        let documents = turn.settings.switches().documents;
        let found = self
            .search_files(turn.actor, turn.chat, &query, documents)
            .await?;
        let mut result = json!({ "passages": passages(&found.passages, documents) });
        if !found.unread.is_empty() {
            result["not_searched"] = found
                .unread
                .iter()
                .map(|(file, reason)| json!({"file": file, "reason": reason}))
                .collect();
        }
        Ok(result)
    }

    async fn pages_read(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        if !turn.settings.switches().documents {
            return Err(DomainError::validation("The user turned documents off."));
        }
        let reference = text(arguments, "ref")?
            .ok_or_else(|| DomainError::validation("read_pages needs a ref."))?;
        let reference = reference.trim_matches(['[', ']']);
        let page = match &arguments["page"] {
            Value::Null => None,
            value => Some(
                value
                    .as_u64()
                    .and_then(|page| page.try_into().ok())
                    .ok_or_else(|| DomainError::validation("page must be a number."))?,
            ),
        };
        let (found, more) = self
            .read_pages(turn.actor, turn.chat, reference, page)
            .await?;
        Ok(json!({ "passages": passages(&found, true), "more": more }))
    }

    async fn chats_found(
        &self,
        turn: &ExtensionTurn<'_>,
        arguments: &Value,
    ) -> DomainResult<Value> {
        let filter = ChatFilter {
            query: query(arguments)?,
            chat: text(arguments, "chat_id")?
                .map(|id| {
                    id.parse()
                        .map_err(|_| DomainError::validation("chat_id is not a chat's id."))
                })
                .transpose()?,
            after: time(arguments, "after")?,
            before: time(arguments, "before")?,
        };
        let documents = turn.settings.switches().documents;
        let (found, written) = self
            .search_chats(turn.actor, turn.chat, &filter, documents)
            .await?;
        let mut left = CHAT_RESULT_CHARS;
        let mut messages = Vec::new();
        for passage in &found {
            let Some(text) = fitting(&passage.text, CHAT_PASSAGE_CHARS, &mut left) else {
                break;
            };
            messages.push(json!({
                "chat": passage.chat_title,
                "chat_id": passage.chat_id.to_string(),
                "message_id": passage.message_id.to_string(),
                "from": passage.role.as_str(),
                "at": passage.at.to_rfc3339(),
                "text": text,
            }));
        }
        let mut left = NOTE_RESULT_CHARS;
        let mut notes = Vec::new();
        for NoteEntry {
            note, chat_title, ..
        } in &written
        {
            let Some(text) = fitting(&note.content, NOTE_PASSAGE_CHARS, &mut left) else {
                break;
            };
            notes.push(json!({
                "chat": chat_title,
                "chat_id": note.chat_id.to_string(),
                "from": note.starts_at.to_rfc3339(),
                "to": note.ends_at.to_rfc3339(),
                "text": text,
            }));
        }
        Ok(json!({
            "now": self.clock.now().to_rfc3339(),
            "more": messages.len() < found.len() || notes.len() < written.len(),
            "messages": messages,
            "notes": notes,
        }))
    }
}

/// `text` cut to `max` characters, taken off what is `left`; `None` when that is not enough.
fn fitting(text: &str, max: usize, left: &mut usize) -> Option<String> {
    let text: String = text.chars().take(max).collect();
    *left = left.checked_sub(text.chars().count())?;
    Some(text)
}

/// Passages as the model reads them, with references while it may cite.
fn passages(found: &[(StoredFile, FilePassage)], cite: bool) -> Vec<Value> {
    found
        .iter()
        .map(|(file, passage)| {
            let mut item = json!({
                "file": passage.name,
                "file_id": passage.file_id.to_string(),
                "part": passage.part,
                "text": passage.text,
            });
            if cite {
                item["ref"] = json!(reference(file, passage.part));
            }
            if let Some(page) = passage.page {
                item["page"] = json!(page);
            }
            if let Some(heading) = &passage.heading {
                item["heading"] = json!(heading);
            }
            if passage.scanned {
                item["scanned"] = json!(true);
            }
            item
        })
        .collect()
}

/// An optional text argument; blank counts as none.
fn text(arguments: &Value, name: &str) -> DomainResult<Option<String>> {
    match &arguments[name] {
        Value::Null => Ok(None),
        Value::String(value) => Ok(Some(value.trim().to_owned()).filter(|text| !text.is_empty())),
        _ => Err(DomainError::validation(format!("{name} must be text."))),
    }
}

fn query(arguments: &Value) -> DomainResult<Option<String>> {
    let query = text(arguments, "query")?;
    if query
        .as_ref()
        .is_some_and(|query| query.chars().count() > SEARCH_QUERY_CHARS)
    {
        return Err(DomainError::validation(format!(
            "query can have at most {SEARCH_QUERY_CHARS} characters."
        )));
    }
    Ok(query)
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
            "Search the {kinds} of this chat and your own ones that are not in the conversation. \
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

fn pages_spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(READ_PAGES),
        description: "Read on in a file from a passage that search_files found, or read another \
                      page of the same file."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "ref": {"type": "string", "description": "The ref of a passage."},
                "page": {"type": "integer", "description": "Start at this page of a PDF instead."}
            },
            "required": ["ref"],
            "additionalProperties": false
        }),
    }
}

fn chats_spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(SEARCH_CHATS),
        description:
            "Read messages of the user's other chats, and notes on older messages, also of \
                      this chat. With query, what matches best; without it, the latest. A note \
                      says what mattered from one time to another; where two disagree, the later \
                      one counts. The result says what time it is now, so call it once to work \
                      out today."
                .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Words the message or note contains."},
                "chat_id": {"type": "string", "description": "Only this chat, by the id of an earlier result."},
                "after": {"type": "string", "description": "Only what was written from this time on, for example 2026-01-31T00:00:00Z."},
                "before": {"type": "string", "description": "Only what was written before this time."}
            },
            "additionalProperties": false
        }),
    }
}
