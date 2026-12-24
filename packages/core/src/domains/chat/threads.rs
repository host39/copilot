//! The threads of an assistant, as its main thread sees them: their names, `show_thread` for the
//! card of one, and `start_thread` for a subject that needs room.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::domains::chat::message::{Message, Part, ToolStatus};
use crate::domains::chat::ports::{ChatQuery, ChatRepository};
use crate::domains::chat::turn::RunMode;
use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::constants::{NAME_MAX_CHARS, OPEN_THREADS};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::ChatId;
use crate::shared::text;

pub const START_THREAD: &str = "start_thread";
pub const SHOW_THREAD: &str = "show_thread";

/// Gives the main thread the names of the other ones. The thread that `start_thread` asks for
/// begins once the answer is written (`ChatService::start_thread`), so it holds that answer.
pub struct Threads {
    chats: Arc<dyn ChatRepository>,
}

/// An open thread the user could go on in.
struct Open {
    id: ChatId,
    name: String,
}

impl Threads {
    pub fn new(chats: Arc<dyn ChatRepository>) -> Self {
        Self { chats }
    }

    /// The threads used last, in the order they began, so that using one does not change the
    /// system text. Neither runs of schedules nor tasks are among them.
    async fn open(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Vec<Open>> {
        let query = ChatQuery {
            persona: Some(turn.chat.persona_id()),
            main: Some(false),
            scheduled: Some(false),
            delegated: Some(false),
            limit: OPEN_THREADS,
            ..ChatQuery::default()
        };
        let page = self.chats.list(turn.actor.user_id, query).await?;
        let mut open: Vec<Open> = page
            .items
            .iter()
            .map(|summary| Open {
                id: summary.chat.id(),
                name: summary.chat.title().to_owned(),
            })
            .filter(|thread| !thread.name.is_empty())
            .collect();
        open.sort_by_key(|thread| thread.id);
        Ok(open)
    }
}

#[async_trait]
impl Extension for Threads {
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut offer = Offer::default();
        if !with_user(turn) {
            return Ok(offer);
        }
        let open = self.open(turn).await?;
        if turn.tools {
            offer.spare.push(start_spec());
        }
        if !open.is_empty() {
            let names: Vec<&str> = open.iter().map(|thread| thread.name.as_str()).collect();
            offer.notes.push(format!(
                "This is your main thread with the user. The names of your other open threads: {}.",
                json!(names)
            ));
            if turn.tools {
                offer.spare.push(show_spec());
            }
        }
        Ok(offer)
    }

    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        if ![START_THREAD, SHOW_THREAD].contains(&name) {
            return None;
        }
        if !with_user(turn) {
            return Some(Err(DomainError::validation(
                "Only the main thread can do that, while the user is there.",
            )));
        }
        Some(match name {
            START_THREAD => self.start(turn, arguments).await,
            _ => self.show(turn, arguments).await,
        })
    }
}

impl Threads {
    async fn start(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let name = named(arguments)?;
        if let Some(thread) = find(self.open(turn).await?, &name) {
            return Err(DomainError::validation(format!(
                "The thread {} is open already. Offer it with show_thread.",
                json!(thread.name)
            )));
        }
        Ok(json!({ "starts": name }))
    }

    async fn show(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let name = named(arguments)?;
        let thread = find(self.open(turn).await?, &name)
            .ok_or_else(|| DomainError::validation("There is no open thread with that name."))?;
        Ok(json!({ "thread": { "id": thread.id.to_string(), "name": thread.name } }))
    }
}

/// The name of the thread that the answer in `turn` asked for, the last one when there are more.
pub(super) fn asked(turn: &[Message]) -> Option<String> {
    let parts = || turn.iter().flat_map(Message::parts);
    let done = |call| {
        parts().any(|part| {
            matches!(part, Part::ToolResult(result)
                if result.call_id == call && result.status == ToolStatus::Ok)
        })
    };
    parts().rev().find_map(|part| match part {
        Part::ToolCall(call)
            if call.server_id.is_none() && call.tool_name == START_THREAD && done(call.id) =>
        {
            named(call.arguments.as_ref()?).ok()
        }
        _ => None,
    })
}

fn with_user(turn: &ExtensionTurn<'_>) -> bool {
    turn.chat.is_main() && turn.mode == RunMode::Interactive
}

fn named(arguments: &Value) -> DomainResult<String> {
    let name = arguments["name"].as_str().unwrap_or_default();
    text::name(&text::visible(name), "Name", "name", NAME_MAX_CHARS)
}

fn find(open: Vec<Open>, name: &str) -> Option<Open> {
    open.into_iter()
        .find(|thread| thread.name.to_lowercase() == name.to_lowercase())
}

fn start_spec() -> ToolSpec {
    spec(
        START_THREAD,
        "Start a thread for a subject that needs room, such as a plan or a project that will take \
         many messages. Never use it for a quick question. Answer as usual: once your answer is \
         written, the thread begins with the user's message and your answer, and the user goes \
         on there or undoes it. One thread for each answer.",
        "A short name for the subject.",
    )
}

fn show_spec() -> ToolSpec {
    spec(
        SHOW_THREAD,
        "Show the user the card of one of your open threads, when they bring up its subject. You \
         see only its name here, and the user decides whether to go on there.",
        "The thread's name, as your instructions list it.",
    )
}

fn spec(tool: &'static str, description: &str, name: &str) -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(tool),
        description: description.to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {"name": {"type": "string", "description": name}},
            "required": ["name"],
            "additionalProperties": false
        }),
    }
}
