//! Roles in a turn: an assistant knows its name, assistants and agents hand work over with
//! `ask_specialist`, and an assistant sets agents and experts up with the user's approval.

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::domains::chat::{Chat, FinishReason, Message, MessageStatus, Role, RunMode};
use crate::domains::conversation::{Delegation, Extension, ExtensionTurn, Offer};
use crate::domains::project::{NewProject, Project, ProjectUpdate};
use crate::domains::schedule::OnAsk;
use crate::domains::specialist::entities::{Specialist, Tier};
use crate::domains::specialist::service::{NewRole, SpecialistService, checked};
use crate::domains::tool::{ToolAlias, ToolServer, ToolSpec};
use crate::shared::actor::Actor;
use crate::shared::constants::SPECIALIST_ANSWER_CHARS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, ProjectId, ToolServerId};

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
        if !enabled && turn.chat.project_id().is_none() {
            return Ok(offer);
        }
        let (caller, reached) = self.around(turn.actor, turn.chat).await?;
        match &caller {
            // The name is the assistant's own, whether or not it may ask anyone.
            Some(assistant) if assistant.tier == Tier::Assistant => {
                offer
                    .notes
                    .push(format!("Your name is {}.", assistant.name));
            }
            Some(_) if enabled => offer.notes.push(SPECIALIST_NOTE.to_owned()),
            _ => {}
        }
        if !enabled || !turn.tools {
            return Ok(offer);
        }
        if !reached.is_empty() {
            offer.notes.push(ASSISTANT_NOTE.to_owned());
            offer.tools.extend([ask_spec(&reached), answer_spec()]);
        }
        if manages(turn, caller.as_ref()) {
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

/// Only an assistant changes specialists, and only while the user is there to approve it.
fn manages(turn: &ExtensionTurn<'_>, caller: Option<&Specialist>) -> bool {
    caller.is_none_or(|caller| caller.tier == Tier::Assistant) && turn.mode == RunMode::Interactive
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
            Some(chat) if chat.project_id() == Some(specialist.project_id) => chat,
            Some(_) => {
                return Err(DomainError::validation(
                    "That chat is with another specialist.",
                ));
            }
            None => {
                let project = self.projects.get(turn.actor, specialist.project_id).await?;
                turn.chat.delegated(&project, &task, self.clock.now())
            }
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
        Ok(report(&specialist.name, id, message))
    }

    /// The answer of a chat that `ask` started, for one that waited for the user.
    async fn answer(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let (_, reached) = self.around(turn.actor, turn.chat).await?;
        let id = required(arguments, "chat_id")?;
        let chat = self.asked(turn, &id, &reached).await?;
        let name = reached
            .iter()
            .find(|specialist| Some(specialist.project_id) == chat.project_id())
            .map(|specialist| specialist.name.as_str())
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
        reached: &[Specialist],
    ) -> DomainResult<Chat> {
        let chat = match id.parse::<ChatId>() {
            Ok(id) => self.chats.get(turn.actor.user_id, id).await?,
            Err(_) => None,
        };
        chat.filter(|chat| {
            chat.caller_chat_id() == Some(turn.chat.id())
                && reached
                    .iter()
                    .any(|specialist| Some(specialist.project_id) == chat.project_id())
        })
        .ok_or_else(|| {
            DomainError::validation("chat_id is not a specialist's chat that this chat started.")
        })
    }

    async fn set_up(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let (all, servers) = self.managed(turn).await?;
        let tier = match required(arguments, "kind")?.as_str() {
            "agent" => Tier::Agent,
            "expert" => Tier::Expert,
            _ => return Err(DomainError::validation("kind is agent or expert.")),
        };
        let parent = optional(arguments, "agent")?;
        let role = NewRole {
            tier,
            parent_id: parent
                .map(|name| find(&all, &name).map(|agent| agent.project_id))
                .transpose()?,
            purpose: required(arguments, "purpose")?,
        };
        // Checked first, so a role that does not fit leaves no project behind.
        checked(&all, ProjectId::generate(), &role)?;
        let project = NewProject {
            name: required(arguments, "name")?,
            instructions: required(arguments, "instructions")?,
            tool_server_ids: named(&servers, arguments, "tools")?,
            ..NewProject::default()
        };
        let project = self.projects.create(turn.actor, project).await?;
        self.save(&project, &all, role).await?;
        Ok(json!({ "created": summary(&project, &servers) }))
    }

    async fn change(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        let (all, servers) = self.managed(turn).await?;
        let specialist = find(&all, &required(arguments, "specialist")?)?;
        let id = specialist.project_id;
        let project = self.projects.get(turn.actor, id).await?;
        let added = named(&servers, arguments, "add_tools")?;
        let removed = named(&servers, arguments, "remove_tools")?;
        let kept = project.tool_server_ids().iter().chain(&added).copied();
        let update = ProjectUpdate {
            instructions: optional(arguments, "instructions")?,
            tool_server_ids: Some(kept.filter(|server| !removed.contains(server)).collect()),
            ..ProjectUpdate::default()
        };
        if let Some(purpose) = optional(arguments, "purpose")? {
            let role = NewRole {
                tier: specialist.tier,
                parent_id: specialist.parent_id,
                purpose,
            };
            self.assign(turn.actor, id, role).await?;
        }
        let project = self.projects.update(turn.actor, id, update).await?;
        Ok(json!({ "changed": summary(&project, &servers) }))
    }

    /// The agents and experts. What an assistant is, only the user changes.
    async fn changeable(&self, actor: &Actor) -> DomainResult<Vec<Specialist>> {
        let mut all = self.list(actor).await?;
        all.retain(|specialist| specialist.tier != Tier::Assistant);
        Ok(all)
    }

    /// Every agent, expert, and tool server, for an assistant only.
    async fn managed(
        &self,
        turn: &ExtensionTurn<'_>,
    ) -> DomainResult<(Vec<Specialist>, Vec<ToolServer>)> {
        let (caller, _) = self.around(turn.actor, turn.chat).await?;
        if !manages(turn, caller.as_ref()) {
            return Err(DomainError::validation(
                "Only an assistant changes specialists, in a chat with the user.",
            ));
        }
        Ok((
            self.changeable(turn.actor).await?,
            self.servers(turn.actor).await?,
        ))
    }

    async fn servers(&self, actor: &Actor) -> DomainResult<Vec<ToolServer>> {
        let mut servers = self.tools.list(actor).await?;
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

fn summary(project: &Project, servers: &[ToolServer]) -> Value {
    json!({
        "name": project.name(),
        "project_id": project.id().to_string(),
        "tools": servers
            .iter()
            .filter(|server| project.tool_server_ids().contains(&server.id()))
            .map(|server| server.slug().to_string())
            .collect::<Vec<_>>(),
    })
}

/// How a model names `specialist`: its name, or its id while another one has the same name.
fn label(all: &[Specialist], specialist: &Specialist) -> String {
    let same = |other: &&Specialist| other.name.to_lowercase() == specialist.name.to_lowercase();
    if all.iter().filter(same).count() > 1 {
        specialist.project_id.to_string()
    } else {
        specialist.name.clone()
    }
}

fn find<'a>(all: &'a [Specialist], name: &str) -> DomainResult<&'a Specialist> {
    all.iter()
        .find(|specialist| {
            label(all, specialist).to_lowercase() == name.to_lowercase()
                || specialist.project_id.to_string() == name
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

fn listed(specialists: &[Specialist]) -> String {
    specialists
        .iter()
        .map(|specialist| {
            let name = label(specialists, specialist);
            format!("\n- {name}: {}", specialist.purpose)
        })
        .collect()
}

fn labels(specialists: &[Specialist]) -> Vec<String> {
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

fn ask_spec(reached: &[Specialist]) -> ToolSpec {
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
                "kind": {"type": "string", "enum": ["agent", "expert"], "description": "An agent coordinates one area and asks experts. An expert does one narrow job."},
                "purpose": {"type": "string", "description": "One line on what it is for."},
                "instructions": {"type": "string", "description": "How it works, as its system prompt."},
                "agent": {"type": "string", "description": "For an expert that only this agent may ask."},
                "tools": tools_schema(servers, "The tool servers it needs, and no others.")
            },
            "required": ["name", "kind", "purpose", "instructions"],
            "additionalProperties": false
        }),
    }
}

fn change_spec(all: &[Specialist], servers: &[ToolServer]) -> ToolSpec {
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
