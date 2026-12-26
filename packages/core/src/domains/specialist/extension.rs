//! Roles in a turn: a privileged assistant knows its name, assistants hand work over with
//! `ask_specialist`, and a privileged one sets the others up with the user's approval.

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::domains::chat::{Chat, FinishReason, Message, MessageStatus, Role, RunMode};
use crate::domains::conversation::{Delegation, Extension, ExtensionTurn, Offer};
use crate::domains::persona::{NewPersona, Persona, PersonaUpdate, Role as PersonaRole};
use crate::domains::schedule::OnAsk;
use crate::domains::specialist::service::SpecialistService;
use crate::domains::tool::{ToolAlias, ToolServer, ToolSpec};
use crate::shared::actor::Actor;
use crate::shared::constants::SPECIALIST_ANSWER_CHARS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, ToolServerId};

pub const ASK_SPECIALIST: &str = "ask_specialist";
pub const SPECIALIST_ANSWER: &str = "specialist_answer";
pub const CREATE_SPECIALIST: &str = "create_specialist";
pub const CHANGE_SPECIALIST: &str = "change_specialist";

/// The note of a chat that may ask specialists, when there is one to ask.
pub const ASSISTANT_NOTE: &str = "You can hand work to a specialist with ask_specialist. It sees \
     only its own files, tools, and chats, and the task you write, so put in everything it \
     needs. When a specialist says that it needs something from another one, you decide: ask \
     that one yourself, and pass on only what the task needs. Say which specialist an answer \
     came from.";
/// The note of a specialist's own chats.
pub const SPECIALIST_NOTE: &str = "You are a specialist. You work with your own files, tools, \
     and chats, and cannot change your instructions or tools. When a task needs something from \
     another area, do not guess: end your answer with what you need and why, and whoever asked \
     you decides.";

#[async_trait]
impl Extension for SpecialistService {
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut offer = Offer::default();
        let enabled = turn.settings.switches().specialists;
        let (caller, reached) = self.around(turn.actor, turn.chat).await?;
        if caller.privileged() {
            // The name is the assistant's own, whether or not it may ask anyone.
            offer.notes.push(format!("Your name is {}.", caller.name()));
        } else if enabled {
            offer.notes.push(SPECIALIST_NOTE.to_owned());
        }
        if !enabled || !turn.tools {
            return Ok(offer);
        }
        if !reached.is_empty() {
            offer.notes.push(ASSISTANT_NOTE.to_owned());
            offer.tools.extend([ask_spec(&reached), answer_spec()]);
        }
        if manages(turn, &caller) {
            let servers = self.servers(turn.actor).await?;
            offer.tools.push(create_spec(&servers));
            let all = self.changeable(turn.actor).await?;
            if !all.is_empty() {
                offer.tools.push(change_spec(&all, &servers));
            }
        }
        Ok(offer)
    }

    fn asks(&self, name: &str) -> bool {
        name == CREATE_SPECIALIST || name == CHANGE_SPECIALIST
    }

    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        let known = [
            ASK_SPECIALIST,
            SPECIALIST_ANSWER,
            CREATE_SPECIALIST,
            CHANGE_SPECIALIST,
        ];
        if !known.contains(&name) {
            return None;
        }
        if !turn.settings.switches().specialists {
            return Some(Err(DomainError::validation(
                "The user turned specialists off.",
            )));
        }
        Some(match name {
            ASK_SPECIALIST => self.ask(turn, arguments).await,
            SPECIALIST_ANSWER => self.answer(turn, arguments).await,
            CREATE_SPECIALIST => self.set_up(turn, arguments).await,
            _ => self.change(turn, arguments).await,
        })
    }
}

/// Only a privileged assistant sets others up, and only while the user is there to approve it.
fn manages(turn: &ExtensionTurn<'_>, caller: &Persona) -> bool {
    caller.privileged() && turn.mode == RunMode::Interactive
}

impl SpecialistService {
    async fn ask(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let runs = turn
            .runs
            .ok_or_else(|| DomainError::internal("core.specialists.runs.missing", "no run"))?;
        let (_, reached) = self.around(turn.actor, turn.chat).await?;
        let specialist = find(&reached, &required(arguments, "specialist")?)?;
        let task = required(arguments, "task")?;
        let earlier = match optional(arguments, "chat_id")? {
            Some(id) => Some(self.asked(turn, &id, &reached).await?),
            None => None,
        };
        let new = earlier.is_none();
        let chat = match earlier {
            Some(chat) if chat.persona_id() == specialist.id() => chat,
            Some(_) => {
                return Err(DomainError::validation(
                    "That chat is with another specialist.",
                ));
            }
            None => turn.chat.delegated(specialist, &task, self.clock.now()),
        };
        let id = chat.id();
        let delegation = Delegation {
            chat,
            new,
            task,
            mode: match turn.mode {
                // The specialist's chat shows the approval card, and goes on from there.
                RunMode::Interactive => RunMode::Unattended {
                    on_ask: OnAsk::Pause,
                },
                unattended => unattended,
            },
        };
        let outcome = runs.run(turn.actor, delegation).await?;
        let history = self.messages.history(turn.actor.user_id, id).await?;
        let message = history
            .iter()
            .find(|message| Some(message.id()) == outcome.message_id);
        Ok(report(specialist.name(), id, message))
    }

    /// The answer of a chat that `ask` started, for one that waited for the user.
    async fn answer(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let (_, reached) = self.around(turn.actor, turn.chat).await?;
        let id = required(arguments, "chat_id")?;
        let chat = self.asked(turn, &id, &reached).await?;
        let name = reached
            .iter()
            .find(|specialist| specialist.id() == chat.persona_id())
            .map(Persona::name)
            .unwrap_or_default();
        let history = self.messages.history(turn.actor.user_id, chat.id()).await?;
        let message = history
            .last()
            .filter(|message| message.role() == Role::Assistant);
        Ok(report(name, chat.id(), message))
    }

    /// A chat this one started with a specialist it may still ask.
    async fn asked(
        &self,
        turn: &ExtensionTurn<'_>,
        id: &str,
        reached: &[Persona],
    ) -> DomainResult<Chat> {
        let chat = match id.parse::<ChatId>() {
            Ok(id) => self.chats.get(turn.actor.user_id, id).await?,
            Err(_) => None,
        };
        chat.filter(|chat| {
            chat.caller_chat_id() == Some(turn.chat.id())
                && reached
                    .iter()
                    .any(|specialist| specialist.id() == chat.persona_id())
        })
        .ok_or_else(|| {
            DomainError::validation("chat_id is not a specialist's chat that this chat started.")
        })
    }

    async fn set_up(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let (all, servers) = self.managed(turn).await?;
        let kind = required(arguments, "kind")?;
        let kind = kind
            .parse()
            .map_err(|_| DomainError::validation("kind is assistant or agent."))?;
        let parent = optional(arguments, "assistant")?;
        let persona = NewPersona {
            name: required(arguments, "name")?,
            instructions: required(arguments, "instructions")?,
            tool_server_ids: named(&servers, arguments, "tools")?,
            // Privileges are never a model's to give.
            role: PersonaRole {
                kind,
                privileged: false,
                parent_id: parent
                    .map(|name| find(&all, &name).map(Persona::id))
                    .transpose()?,
                purpose: required(arguments, "purpose")?,
            },
            ..NewPersona::default()
        };
        let persona = self.personas.create(turn.actor, persona).await?;
        Ok(json!({ "created": summary(&persona, &servers) }))
    }

    async fn change(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let (all, servers) = self.managed(turn).await?;
        let persona = find(&all, &required(arguments, "specialist")?)?;
        let id = persona.id();
        let added = named(&servers, arguments, "add_tools")?;
        let removed = named(&servers, arguments, "remove_tools")?;
        let kept = persona.tool_server_ids().iter().chain(&added).copied();
        let update = PersonaUpdate {
            instructions: optional(arguments, "instructions")?,
            tool_server_ids: Some(kept.filter(|server| !removed.contains(server)).collect()),
            purpose: optional(arguments, "purpose")?,
            ..PersonaUpdate::default()
        };
        let persona = self.personas.update(turn.actor, id, update).await?;
        Ok(json!({ "changed": summary(&persona, &servers) }))
    }

    /// Everyone without privileges. What a privileged assistant is, only the user changes.
    async fn changeable(&self, actor: &Actor) -> DomainResult<Vec<Persona>> {
        let mut all = self.personas.list(actor).await?;
        all.retain(|persona| !persona.privileged());
        all.sort_by(|one, other| (one.name(), one.id()).cmp(&(other.name(), other.id())));
        Ok(all)
    }

    /// Everyone it may change and every tool server, for a privileged assistant only.
    async fn managed(
        &self,
        turn: &ExtensionTurn<'_>,
    ) -> DomainResult<(Vec<Persona>, Vec<ToolServer>)> {
        let (caller, _) = self.around(turn.actor, turn.chat).await?;
        if !manages(turn, &caller) {
            return Err(DomainError::validation(
                "Only a privileged assistant changes specialists, in a chat with the user.",
            ));
        }
        Ok((
            self.changeable(turn.actor).await?,
            self.servers(turn.actor).await?,
        ))
    }

    async fn servers(&self, actor: &Actor) -> DomainResult<Vec<ToolServer>> {
        let mut servers = self.tools.list_usable(actor).await?;
        servers.retain(ToolServer::enabled);
        Ok(servers)
    }
}

/// What the caller learns about a specialist's chat. The chat itself keeps every step.
fn report(name: &str, chat: ChatId, message: Option<&Message>) -> Value {
    let mut report = json!({ "specialist": name, "chat_id": chat.to_string() });
    let working = message.is_none_or(|message| {
        // An answer with calls goes on after their results, unless the turn ran out of rounds.
        message.status() == MessageStatus::Streaming
            || (message.status() == MessageStatus::Complete
                && message.calls().next().is_some()
                && message.finish_reason() != Some(FinishReason::ToolLimit))
    });
    let Some(message) = message.filter(|_| !working) else {
        report["status"] = json!("working");
        return report;
    };
    let status = match message.status() {
        MessageStatus::Complete | MessageStatus::Streaming => "answered",
        MessageStatus::AwaitingApproval => {
            report["next"] = json!(
                "The user has to approve a step in the specialist's chat. Tell them so. Once \
                 they have, read the answer with specialist_answer."
            );
            "waiting_for_approval"
        }
        MessageStatus::Cancelled => "stopped",
        MessageStatus::Error | MessageStatus::Refused => "failed",
    };
    report["status"] = json!(status);
    if let Some(error) = message.error() {
        report["error"] = json!(error);
    }
    let text = message.text_content();
    if !text.is_empty() {
        let cut: String = text.chars().take(SPECIALIST_ANSWER_CHARS).collect();
        report["truncated"] = json!(cut.len() < text.len());
        report["answer"] = json!(cut);
    }
    report
}

fn summary(persona: &Persona, servers: &[ToolServer]) -> Value {
    json!({
        "name": persona.name(),
        "id": persona.id().to_string(),
        "tools": servers
            .iter()
            .filter(|server| persona.tool_server_ids().contains(&server.id()))
            .map(|server| server.slug().to_string())
            .collect::<Vec<_>>(),
    })
}

/// How a model names `specialist`: its name, or its id while another one has the same name.
fn label(all: &[Persona], specialist: &Persona) -> String {
    let same = |other: &&Persona| other.name().to_lowercase() == specialist.name().to_lowercase();
    if all.iter().filter(same).count() > 1 {
        specialist.id().to_string()
    } else {
        specialist.name().to_owned()
    }
}

fn find<'a>(all: &'a [Persona], name: &str) -> DomainResult<&'a Persona> {
    all.iter()
        .find(|specialist| {
            label(all, specialist).to_lowercase() == name.to_lowercase()
                || specialist.id().to_string() == name
        })
        .ok_or_else(|| DomainError::validation(format!("You cannot reach a specialist {name}.")))
}

/// The servers whose short names `arguments[name]` lists.
fn named(servers: &[ToolServer], arguments: &Value, name: &str) -> DomainResult<Vec<ToolServerId>> {
    let list = match &arguments[name] {
        Value::Null => return Ok(Vec::new()),
        Value::Array(list) => list,
        _ => return Err(DomainError::validation(format!("{name} must be a list."))),
    };
    list.iter()
        .map(|slug| {
            servers
                .iter()
                .find(|server| Some(server.slug().as_str()) == slug.as_str())
                .map(ToolServer::id)
                .ok_or_else(|| {
                    DomainError::validation(format!("The user has no tool server {slug}."))
                })
        })
        .collect()
}

/// An optional text argument; blank counts as none.
fn optional(arguments: &Value, name: &str) -> DomainResult<Option<String>> {
    match &arguments[name] {
        Value::Null => Ok(None),
        Value::String(value) => Ok(Some(value.trim().to_owned()).filter(|text| !text.is_empty())),
        _ => Err(DomainError::validation(format!("{name} must be text."))),
    }
}

fn required(arguments: &Value, name: &str) -> DomainResult<String> {
    optional(arguments, name)?
        .ok_or_else(|| DomainError::validation(format!("{name} is required.")))
}

fn listed(specialists: &[Persona]) -> String {
    specialists
        .iter()
        .map(|specialist| {
            let name = label(specialists, specialist);
            match specialist.role().purpose.as_str() {
                "" => format!("\n- {name}"),
                purpose => format!("\n- {name}: {purpose}"),
            }
        })
        .collect()
}

fn labels(specialists: &[Persona]) -> Vec<String> {
    specialists
        .iter()
        .map(|specialist| label(specialists, specialist))
        .collect()
}

/// A list of tool servers by short name; a schema cannot offer a choice of nothing.
fn tools_schema(servers: &[ToolServer], description: &str) -> Value {
    let slugs: Vec<_> = servers
        .iter()
        .map(|server| server.slug().as_str())
        .collect();
    if slugs.is_empty() {
        json!({"type": "array", "items": {"type": "string"}, "maxItems": 0, "description": "The user has no tool servers."})
    } else {
        json!({"type": "array", "items": {"type": "string", "enum": slugs}, "description": description})
    }
}

fn ask_spec(reached: &[Persona]) -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(ASK_SPECIALIST),
        description: format!(
            "Give a specialist a task and wait for its answer. The specialists:{}",
            listed(reached)
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "specialist": {"type": "string", "enum": labels(reached)},
                "task": {"type": "string", "description": "What to do, with everything the specialist needs to know."},
                "chat_id": {"type": "string", "description": "Goes on with an earlier chat, by the id of its result."}
            },
            "required": ["specialist", "task"],
            "additionalProperties": false
        }),
    }
}

fn answer_spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(SPECIALIST_ANSWER),
        description: "Read where a specialist's chat stands, after it waited for the user's \
                      approval."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "chat_id": {"type": "string", "description": "The id in the result of ask_specialist."}
            },
            "required": ["chat_id"],
            "additionalProperties": false
        }),
    }
}

fn create_spec(servers: &[ToolServer]) -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(CREATE_SPECIALIST),
        description: "Set up a new specialist when the user wants one. The user approves it."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "kind": {"type": "string", "enum": ["assistant", "agent"], "description": "An assistant looks after one area and may have agents of its own. An agent does one narrow job."},
                "purpose": {"type": "string", "description": "One line on what it is for."},
                "instructions": {"type": "string", "description": "How it works, as its system prompt."},
                "assistant": {"type": "string", "description": "For an agent that only this assistant may ask."},
                "tools": tools_schema(servers, "The tool servers it needs, and no others.")
            },
            "required": ["name", "kind", "purpose", "instructions"],
            "additionalProperties": false
        }),
    }
}

fn change_spec(all: &[Persona], servers: &[ToolServer]) -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(CHANGE_SPECIALIST),
        description: "Change a specialist when the user wants it. Fields left out stay as they \
                      are. The user approves it."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "specialist": {"type": "string", "enum": labels(all)},
                "purpose": {"type": "string"},
                "instructions": {"type": "string", "description": "Replaces its instructions."},
                "add_tools": tools_schema(servers, "Tool servers to give it."),
                "remove_tools": tools_schema(servers, "Tool servers to take away.")
            },
            "required": ["specialist"],
            "additionalProperties": false
        }),
    }
}
