//! Turn preparation: validate, decrypt, build the turn's snapshot, save the user message or tail
//! change, and hand the engine a `PreparedTurn`.
//!
//! Every check, including the context and request budgets of the snapshot, runs before the
//! first write, so a failed `prepare` changes nothing (a stale tool list may still be refreshed).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use futures_util::future::{try_join3, try_join4};
use futures_util::stream::{self, StreamExt, TryStreamExt};

use crate::domains::chat::context::TurnContext;
use crate::domains::chat::entities::{ApprovedTool, Chat};
use crate::domains::chat::message::{
    CallDecision, Decision, DecisionScope, Message, MessageStatus, Part, Role, SKIPPED,
    skipped_results,
};
use crate::domains::chat::service::ChatService;
use crate::domains::chat::summary::HistorySummary;
use crate::domains::chat::turn::{
    MODEL_UNAVAILABLE, PreparedTurn, RunMode, ScheduledTurn, TurnInput,
};
use crate::domains::conversation::context::{self, ContextInputs, references};
use crate::domains::conversation::{Compaction, CompactionTrigger};
use crate::domains::file::{FileKind, FileOwner, MediaType, StoredFile};
use crate::domains::project::Project;
use crate::domains::provider::{Capabilities, Model, Provider};
use crate::domains::schedule::{Firing, MODEL_REMOVED, MODEL_TURNED_OFF, Schedule};
use crate::domains::settings::UserSettings;
use crate::domains::tool::{EffectiveTools, ToolServer};
use crate::ports::llm_gateway::ModelTarget;
use crate::shared::actor::Actor;
use crate::shared::constants::MAX_PARALLEL_READS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, MessageId, ModelId, ProjectId, ToolServerId};
use crate::shared::tags::Tags;

/// Code of a decision on a message that does not wait for one.
const NOT_AWAITING_APPROVAL: &str = "NOT_AWAITING_APPROVAL";
/// Code of a Retry when the turn's last answer did not fail.
const NOTHING_TO_RETRY: &str = "NOTHING_TO_RETRY";
/// Code of a compaction asked for while the user has summaries off.
const SUMMARIES_OFF: &str = "SUMMARIES_OFF";
/// Longest reason for a denial, in characters.
const REASON_MAX_CHARS: usize = 500;

/// Everything a turn reads before it writes.
struct Loaded {
    settings: UserSettings,
    project: Option<Project>,
    schedule: Option<Schedule>,
    model: Model,
    provider: Provider,
    capabilities: Capabilities,
    target: ModelTarget,
    files: Vec<StoredFile>,
    history: Vec<Message>,
    /// `None` while the user has summaries off.
    summary: Option<HistorySummary>,
}

/// A turn's snapshot and what it was built from, staged before the writes.
struct Staged {
    tools: EffectiveTools,
    servers: Vec<ToolServer>,
    references: HashMap<FileId, StoredFile>,
    context: TurnContext,
}

/// A paused round the user skips by sending a new message: its pending calls denied with
/// "Skipped by user." and a `tool` message with a result for every call.
struct Skip {
    paused: MessageId,
    decisions: Vec<CallDecision>,
    decided: Message,
    results: Message,
}

impl Skip {
    fn new(paused: &Message, now: DateTime<Utc>) -> Self {
        let decisions: Vec<CallDecision> = paused
            .pending_calls()
            .map(|call| CallDecision {
                call_id: call.id,
                decision: Decision::Deny,
                scope: DecisionScope::Once,
                reason: Some(SKIPPED.to_owned()),
            })
            .collect();
        Self {
            paused: paused.id(),
            decided: paused.clone().decided(&decisions, now),
            results: Message::tool(
                paused.user_id(),
                paused.chat_id(),
                skipped_results(paused),
                now,
            ),
            decisions,
        }
    }

    /// The history after the skip is written.
    fn plan(&self, history: &mut Vec<Message>) {
        for message in history.iter_mut() {
            if message.id() == self.paused {
                *message = self.decided.clone();
            }
        }
        history.push(self.results.clone());
    }
}

impl ChatService {
    /// Validates a turn of `chat` and saves its user message (or tail change). Loads the chat,
    /// settings, project, schedule, model, provider, project files, and history (at most 4 reads
    /// at once); requires a model that is enabled, available, and on an enabled connection;
    /// opens the key. Then, by input:
    ///
    /// - `Send`: attachments must be this chat's files. Without `edit_from`, a paused round is
    ///   closed first (pending calls denied with "Skipped by user.", a `tool` message written);
    ///   with it, the edited user message and everything after it are replaced.
    /// - `Regenerate`: deletes every message after the last user message.
    /// - `Retry`: the turn's last answer must have failed (`error`). Deletes it and the results
    ///   written for its calls; earlier rounds of the turn stay. With earlier rounds the turn
    ///   continues from the failed answer's snapshot (like a decision), else it gets a new one.
    /// - `Decide`: the decisions must cover exactly the pending calls of the chat's latest
    ///   assistant message while it awaits approval; "Approve for this chat" adds the alias to
    ///   the chat. The turn continues from the paused message's snapshot.
    pub async fn prepare(
        &self,
        actor: &Actor,
        id: ChatId,
        input: TurnInput,
    ) -> DomainResult<PreparedTurn> {
        let chat = self.get(actor, id).await?;
        let loaded = self.load(actor, &chat).await?;
        match input {
            TurnInput::Send {
                text,
                file_ids,
                edit_from,
            } => {
                self.send(actor, chat, loaded, &text, &file_ids, edit_from)
                    .await
            }
            TurnInput::Regenerate => self.regenerate(actor, chat, loaded).await,
            TurnInput::Retry => self.retry(actor, chat, loaded).await,
            TurnInput::Decide {
                message_id,
                decisions,
            } => {
                self.decide(actor, chat, loaded, message_id, decisions)
                    .await
            }
        }
    }

    /// What `trigger` folds into the summary of `chat`, with the chat's model to write it;
    /// `None` when there is nothing to fold. Without the tools a turn would list, so the idle
    /// check may count a little less than the next turn sends.
    pub async fn compaction(
        &self,
        actor: &Actor,
        id: ChatId,
        trigger: CompactionTrigger,
    ) -> DomainResult<Option<Compaction>> {
        let chat = self.get(actor, id).await?;
        let loaded = self.load(actor, &chat).await?;
        if !loaded.settings.summarize_chats() {
            return match trigger {
                CompactionTrigger::Manual => Err(DomainError::business_rule(
                    "Summaries of long chats are turned off in your settings.",
                    SUMMARIES_OFF,
                )),
                _ => Ok(None),
            };
        }
        let files = self
            .file_index(actor, &loaded.files, references(&loaded.history))
            .await?;
        let inputs = ContextInputs {
            settings: &loaded.settings,
            chat: &chat,
            project: loaded.project.as_ref(),
            schedule: loaded.schedule.as_ref(),
            model: &loaded.model,
            provider: &loaded.provider,
            capabilities: &loaded.capabilities,
            mode: RunMode::Interactive,
            project_files: &loaded.files,
            tools: &EffectiveTools::default(),
            files: &files,
            history: &loaded.history,
            summary: loaded.summary.as_ref(),
        };
        Ok(Compaction::plan(&inputs, &loaded.target, trigger))
    }

    /// Starts the unattended run of a claimed schedule (or a Run now): the new chat
    /// `firing.chat_id`, titled `<schedule name> · <local date>`, with the schedule's project,
    /// model, and reasoning, and the prompt as its user message. A standalone schedule runs
    /// without tools. A schedule whose model was removed or turned off (or whose connection is
    /// off) writes nothing and gives [`ScheduledTurn::Paused`].
    pub async fn prepare_scheduled(&self, firing: Firing) -> DomainResult<ScheduledTurn> {
        let Firing {
            schedule,
            actor,
            at,
            chat_id,
        } = firing;
        let user = actor.user_id;
        let (settings, project, model) = try_join3(
            self.stores.settings.get(user),
            self.project(&actor, schedule.project_id()),
            self.model(&actor, schedule.model_id()),
        )
        .await?;
        if let (Some(id), None) = (schedule.project_id(), &project) {
            return Err(DomainError::not_found("Project", id.to_string()));
        }
        let Some(model) = model else {
            return Ok(ScheduledTurn::Paused {
                reason: MODEL_REMOVED,
                message: "This schedule's model was removed. Choose another model, then turn \
                          the schedule on again.",
            });
        };
        let provider = self
            .stores
            .providers
            .get(user, model.provider_id())
            .await?
            .ok_or_else(|| DomainError::not_found("Provider", model.provider_id().to_string()))?;
        if let Some(paused) = model_pause(&model, &provider) {
            return Ok(paused);
        }
        if self
            .owners
            .rights(&actor, provider.user_id())
            .await?
            .is_none()
        {
            return Ok(ScheduledTurn::Paused {
                reason: MODEL_TURNED_OFF,
                message: "This schedule's shared model is not available now. Choose another \
                          model, then turn the schedule on again.",
            });
        }
        // The run's chat is new, so its answers send the connection's tags.
        let (capabilities, target) = self.target(&actor, &model, &provider, None)?;
        let files = self.project_files(&actor, project.as_ref()).await?;

        let title = format!("{} · {}", schedule.name(), schedule.rule().local_date(at));
        // Created at the firing's time, which the schedule records as the run's start, so a
        // later turn in this chat can tell it is still the schedule's latest run.
        let chat = Chat::scheduled(chat_id, user, schedule.id(), title, at)
            .with_project(schedule.project_id())
            .with_model(schedule.model_id())
            .with_reasoning(schedule.reasoning());
        let prompt = Message::user(
            user,
            chat.id(),
            vec![Part::Text {
                text: schedule.prompt().to_owned(),
            }],
            self.clock.now(),
        );
        let mode = RunMode::Unattended {
            on_ask: schedule.on_ask(),
        };
        let loaded = Loaded {
            settings: settings.unwrap_or_else(|| UserSettings::empty(user, self.clock.now())),
            project,
            schedule: Some(schedule),
            model,
            provider,
            capabilities,
            target,
            files,
            history: Vec::new(),
            summary: None,
        };
        let staged = self
            .stage(
                &actor,
                &chat,
                &loaded,
                mode,
                std::slice::from_ref(&prompt),
                None,
            )
            .await?;

        self.stores.chats.insert(&chat).await?;
        self.stores.messages.append(user, &prompt).await?;
        let turn = self.finish(&actor, chat, loaded, staged, mode).await?;
        Ok(ScheduledTurn::Ready(Box::new(turn)))
    }

    async fn send(
        &self,
        actor: &Actor,
        chat: Chat,
        loaded: Loaded,
        text: &str,
        file_ids: &[FileId],
        edit_from: Option<MessageId>,
    ) -> DomainResult<PreparedTurn> {
        let user = actor.user_id;
        let text = text.trim();
        let mut parts = Vec::new();
        if !text.is_empty() {
            parts.push(Part::Text {
                text: text.to_owned(),
            });
        }
        let mut seen = HashSet::new();
        for id in file_ids.iter().filter(|id| seen.insert(**id)) {
            parts.push(self.attachment(actor, chat.id(), *id).await?);
        }
        if parts.is_empty() {
            return Err(
                DomainError::validation("Type a message or attach a file.").with_field("text")
            );
        }
        let edited = match edit_from {
            Some(from) => {
                let position = loaded
                    .history
                    .iter()
                    .position(|message| message.id() == from && message.role() == Role::User)
                    .ok_or_else(|| DomainError::not_found("Message", from.to_string()))?;
                Some((from, position))
            }
            None => None,
        };

        let now = self.clock.now();
        let message = Message::user(user, chat.id(), parts, now);
        let skipped = match edited {
            Some(_) => None,
            None => paused(&loaded.history).map(|paused| Skip::new(paused, now)),
        };
        let mut planned = match edited {
            Some((_, position)) => loaded.history[..position].to_vec(),
            None => loaded.history.clone(),
        };
        if let Some(skip) = &skipped {
            skip.plan(&mut planned);
        }
        planned.push(message.clone());
        let title_source = if text.is_empty() {
            message.parts().iter().find_map(|part| match part {
                Part::File { name, .. } => Some(name.as_str()),
                _ => None,
            })
        } else {
            Some(text)
        };
        let mut chat = chat;
        let titled = chat.title().is_empty() && title_source.is_some();
        if let (true, Some(source)) = (titled, title_source) {
            chat = chat.titled_by(source);
        }
        let staged = self
            .stage(actor, &chat, &loaded, RunMode::Interactive, &planned, None)
            .await?;

        match edited {
            Some((from, position)) => {
                let (kept, removed) = loaded.history.split_at(position);
                let orphans = orphans(removed, kept.iter().chain([&message]));
                self.stores
                    .messages
                    .replace_tail(user, chat.id(), from, &message, &orphans)
                    .await?;
            }
            None => {
                if let Some(skip) = skipped {
                    self.skip(actor, skip).await?;
                }
                self.stores.messages.append(user, &message).await?;
            }
        }
        if titled {
            // The title alone: settings saved while the turn was prepared stay.
            self.stores
                .chats
                .set_title(user, chat.id(), chat.title())
                .await?;
        }
        self.finish(actor, chat, loaded, staged, RunMode::Interactive)
            .await
    }

    async fn regenerate(
        &self,
        actor: &Actor,
        chat: Chat,
        loaded: Loaded,
    ) -> DomainResult<PreparedTurn> {
        let Some(last) = loaded
            .history
            .iter()
            .rposition(|message| message.role() == Role::User)
        else {
            return Err(DomainError::validation(
                "There is no message to answer yet.",
            ));
        };
        let (planned, removed) = loaded.history.split_at(last + 1);
        let staged = self
            .stage(actor, &chat, &loaded, RunMode::Interactive, planned, None)
            .await?;
        let orphans = orphans(removed, planned.iter());
        self.stores
            .messages
            .delete_after(
                actor.user_id,
                chat.id(),
                loaded.history[last].id(),
                &orphans,
            )
            .await?;
        self.finish(actor, chat, loaded, staged, RunMode::Interactive)
            .await
    }

    async fn retry(&self, actor: &Actor, chat: Chat, loaded: Loaded) -> DomainResult<PreparedTurn> {
        let history = &loaded.history;
        let user = history
            .iter()
            .rposition(|message| message.role() == Role::User);
        let answer = history
            .iter()
            .rposition(|message| message.role() == Role::Assistant);
        let (start, failed) = match (user, answer) {
            (Some(user), Some(answer))
                if answer > user
                    && history[answer].status() == MessageStatus::Error
                    && history[answer + 1..]
                        .iter()
                        .all(|message| message.role() == Role::Tool) =>
            {
                (user, answer)
            }
            _ => {
                return Err(DomainError::business_rule(
                    "There is no failed answer to retry.",
                    NOTHING_TO_RETRY,
                ));
            }
        };
        let planned = &history[..failed];
        let earlier = planned[start + 1..]
            .iter()
            .any(|message| message.role() == Role::Assistant);
        let snapshot = if earlier {
            let failed = &history[failed];
            let hash = failed
                .context_hash()
                .ok_or_else(|| missing_snapshot(failed.id()))?;
            let snapshot = self
                .stores
                .contexts
                .get(actor.user_id, chat.id(), hash)
                .await?
                .ok_or_else(|| missing_snapshot(failed.id()))?;
            Some(snapshot)
        } else {
            None
        };
        let staged = self
            .stage(
                actor,
                &chat,
                &loaded,
                RunMode::Interactive,
                planned,
                snapshot,
            )
            .await?;
        let orphans = orphans(&history[failed..], planned.iter());
        self.stores
            .messages
            .delete_after(actor.user_id, chat.id(), history[failed - 1].id(), &orphans)
            .await?;
        self.finish(actor, chat, loaded, staged, RunMode::Interactive)
            .await
    }

    async fn decide(
        &self,
        actor: &Actor,
        chat: Chat,
        loaded: Loaded,
        message_id: MessageId,
        decisions: Vec<CallDecision>,
    ) -> DomainResult<PreparedTurn> {
        let user = actor.user_id;
        let Some(message) = loaded
            .history
            .iter()
            .find(|message| message.id() == message_id)
        else {
            return Err(DomainError::not_found("Message", message_id.to_string()));
        };
        if paused(&loaded.history).map(Message::id) != Some(message_id) {
            return Err(not_awaiting());
        }
        let decisions = checked(message, decisions)?;
        let hash = message
            .context_hash()
            .ok_or_else(|| missing_snapshot(message_id))?;
        let snapshot = self
            .stores
            .contexts
            .get(user, chat.id(), hash)
            .await?
            .ok_or_else(|| missing_snapshot(message_id))?;
        let approved: Vec<(ToolServerId, String)> = message
            .pending_calls()
            .filter(|call| {
                decisions.iter().any(|decision| {
                    decision.call_id == call.id
                        && decision.decision == Decision::Approve
                        && decision.scope == DecisionScope::Chat
                })
            })
            .filter_map(|call| Some((call.server_id?, call.tool_name.clone())))
            .collect();
        let decided = message.clone().decided(&decisions, self.clock.now());
        let planned: Vec<Message> = loaded
            .history
            .iter()
            .map(|stored| {
                if stored.id() == message_id {
                    decided.clone()
                } else {
                    stored.clone()
                }
            })
            .collect();
        let staged = self
            .stage(
                actor,
                &chat,
                &loaded,
                RunMode::Interactive,
                &planned,
                Some(snapshot),
            )
            .await?;

        if !self
            .stores
            .messages
            .decide(user, message_id, &decisions)
            .await?
        {
            return Err(not_awaiting());
        }
        // Only servers the snapshot still reaches: a removed server's calls fail anyway.
        let approved: Vec<ApprovedTool> = approved
            .into_iter()
            .filter(|(server_id, _)| {
                staged
                    .servers
                    .iter()
                    .any(|server| server.id() == *server_id)
            })
            .map(|(server_id, name)| ApprovedTool { server_id, name })
            .collect();
        // Approval rows only: a rename or pin saved since the chat was read stays.
        self.stores
            .chats
            .approve(user, chat.id(), &approved)
            .await?;
        let mut chat = chat;
        for tool in approved {
            chat = chat.approving(tool);
        }
        self.finish(actor, chat, loaded, staged, RunMode::Interactive)
            .await
    }

    /// Closes a paused round the user skipped: pending calls denied, and a `tool` message with a
    /// result for every call. A concurrent decision wins; then nothing is written.
    async fn skip(&self, actor: &Actor, skip: Skip) -> DomainResult<()> {
        let user = actor.user_id;
        if self
            .stores
            .messages
            .decide(user, skip.paused, &skip.decisions)
            .await?
        {
            self.stores.messages.append(user, &skip.results).await?;
        }
        Ok(())
    }

    /// What the turn reads once its input is valid, and its snapshot: the one a decision
    /// continues from, or a new one built from `planned` (the history as it will be after the
    /// writes), which checks the context and request budgets before anything is written.
    async fn stage(
        &self,
        actor: &Actor,
        chat: &Chat,
        loaded: &Loaded,
        mode: RunMode,
        planned: &[Message],
        snapshot: Option<TurnContext>,
    ) -> DomainResult<Staged> {
        let tools = if snapshot.is_none() && loaded.capabilities.tools {
            self.tools
                .effective_tools(actor, &chat.tool_selection(loaded.project.as_ref()))
                .await?
        } else {
            EffectiveTools::default()
        };
        let mut named = references(planned);
        if let Some(snapshot) = &snapshot {
            named.extend(snapshot.files.iter().map(|file| file.file_id));
        }
        // One after the other: `file_index` alone may use all 4 reads.
        let servers = self.stores.servers.list(actor.user_id).await?;
        let servers = self.tools.usable(actor, servers).await?;
        let files = self.file_index(actor, &loaded.files, named).await?;
        let context = match snapshot {
            Some(snapshot) => snapshot,
            None => context::build(&ContextInputs {
                settings: &loaded.settings,
                chat,
                project: loaded.project.as_ref(),
                schedule: loaded.schedule.as_ref(),
                model: &loaded.model,
                provider: &loaded.provider,
                capabilities: &loaded.capabilities,
                mode,
                project_files: &loaded.files,
                tools: &tools,
                files: &files,
                history: planned,
                summary: loaded.summary.as_ref(),
            })?,
        };
        let servers = servers
            .into_iter()
            .filter(|server| {
                context
                    .tools
                    .iter()
                    .any(|tool| tool.server_id == Some(server.id()))
            })
            .collect();
        Ok(Staged {
            tools,
            servers,
            references: files,
            context,
        })
    }

    /// The prepared turn after the writes: the snapshot saved (a no-op for a decision's) and the
    /// history read again.
    async fn finish(
        &self,
        actor: &Actor,
        chat: Chat,
        loaded: Loaded,
        staged: Staged,
        mode: RunMode,
    ) -> DomainResult<PreparedTurn> {
        let user = actor.user_id;
        self.stores
            .contexts
            .save(user, chat.id(), &staged.context)
            .await?;
        let history = self.stores.messages.history(user, chat.id()).await?;
        Ok(PreparedTurn {
            actor: *actor,
            chat,
            mode,
            settings: loaded.settings,
            project: loaded.project,
            schedule: loaded.schedule,
            model: loaded.model,
            provider: loaded.provider,
            capabilities: loaded.capabilities,
            target: loaded.target,
            files: loaded.files,
            references: staged.references,
            tools: staged.tools,
            servers: staged.servers,
            history,
            summary: loaded.summary,
            context: staged.context,
        })
    }

    /// Metadata of the project files and of every file in `named`, at most 4 reads at once.
    async fn file_index(
        &self,
        actor: &Actor,
        project_files: &[StoredFile],
        named: Vec<FileId>,
    ) -> DomainResult<HashMap<FileId, StoredFile>> {
        let mut index: HashMap<FileId, StoredFile> = project_files
            .iter()
            .map(|file| (file.id(), file.clone()))
            .collect();
        let missing: Vec<FileId> = named
            .into_iter()
            .filter(|id| !index.contains_key(id))
            .collect();
        let found: Vec<Option<StoredFile>> = stream::iter(missing)
            .map(|id| self.stores.files.get(actor.user_id, id))
            .buffered(MAX_PARALLEL_READS)
            .try_collect()
            .await?;
        index.extend(found.into_iter().flatten().map(|file| (file.id(), file)));
        Ok(index)
    }

    async fn load(&self, actor: &Actor, chat: &Chat) -> DomainResult<Loaded> {
        let user = actor.user_id;
        let schedule = async {
            match chat.schedule_id() {
                Some(id) => self.stores.schedules.get(user, id).await,
                None => Ok(None),
            }
        };
        let (settings, project, schedule, history) = try_join4(
            self.stores.settings.get(user),
            self.project(actor, chat.project_id()),
            schedule,
            self.stores.messages.history(user, chat.id()),
        )
        .await?;
        let settings = settings.unwrap_or_else(|| UserSettings::empty(user, self.clock.now()));
        let summary = async {
            if settings.summarize_chats() {
                self.stores.summaries.get(user, chat.id()).await
            } else {
                Ok(None)
            }
        };
        let (model, files, summary) = try_join3(
            self.model(actor, chat.model_id()),
            self.project_files(actor, project.as_ref()),
            summary,
        )
        .await?;
        let Some(model) = model else {
            return Err(
                DomainError::validation("Choose a model for this chat.").with_field("modelId")
            );
        };
        let provider = self.provider(actor, &model).await?;
        let (capabilities, target) = self.target(actor, &model, &provider, Some(chat))?;
        Ok(Loaded {
            settings,
            project,
            schedule,
            model,
            provider,
            capabilities,
            target,
            files,
            history,
            summary,
        })
    }

    async fn project(&self, actor: &Actor, id: Option<ProjectId>) -> DomainResult<Option<Project>> {
        match id {
            Some(id) => self.stores.projects.get(actor.user_id, id).await,
            None => Ok(None),
        }
    }

    async fn model(&self, actor: &Actor, id: Option<ModelId>) -> DomainResult<Option<Model>> {
        match id {
            Some(id) => self.stores.models.get(actor.user_id, id).await,
            None => Ok(None),
        }
    }

    /// The model's connection; the model must be enabled and available and the connection
    /// enabled.
    async fn provider(&self, actor: &Actor, model: &Model) -> DomainResult<Provider> {
        if !model.enabled() {
            return Err(DomainError::business_rule(
                "This model is turned off. Turn it on in the provider settings or choose another model.",
                MODEL_UNAVAILABLE,
            ));
        }
        if !model.available() {
            return Err(DomainError::business_rule(
                "This model is no longer offered by its provider. Choose another model.",
                MODEL_UNAVAILABLE,
            ));
        }
        let provider = self
            .stores
            .providers
            .get(actor.user_id, model.provider_id())
            .await?
            .ok_or_else(|| DomainError::not_found("Provider", model.provider_id().to_string()))?;
        if !provider.enabled() {
            return Err(DomainError::business_rule(
                "This model's provider connection is turned off.",
                MODEL_UNAVAILABLE,
            ));
        }
        if self
            .owners
            .rights(actor, provider.user_id())
            .await?
            .is_none()
        {
            return Err(DomainError::business_rule(
                "This shared model is not available now. Choose another model.",
                MODEL_UNAVAILABLE,
            ));
        }
        Ok(provider)
    }

    /// What the model can do and the adapter's target with the opened key and custom headers
    /// (`SECRET_UNREADABLE` when either no longer opens), and the LiteLLM tags `chat` sends (the
    /// connection's when it names none, or for a run whose chat does not exist yet).
    fn target(
        &self,
        actor: &Actor,
        model: &Model,
        provider: &Provider,
        chat: Option<&Chat>,
    ) -> DomainResult<(Capabilities, ModelTarget)> {
        // Another user's shared connection runs on its owner's rights, an administrator's
        // (checked in `provider`), whatever the caller's.
        let rights = if provider.user_id() == actor.user_id {
            *actor
        } else {
            Actor::admin(provider.user_id())
        };
        let target = ModelTarget {
            tags: Tags::effective(chat.and_then(Chat::tags), provider.tags()),
            ..model.target(
                provider.open(&*self.cipher, self.network.scope(&rights))?,
                provider.dialect(),
            )
        };
        Ok((model.effective(provider), target))
    }

    /// The project's included files, oldest first.
    async fn project_files(
        &self,
        actor: &Actor,
        project: Option<&Project>,
    ) -> DomainResult<Vec<StoredFile>> {
        let Some(project) = project else {
            return Ok(Vec::new());
        };
        let mut files = self
            .stores
            .files
            .list(actor.user_id, FileOwner::Project(project.id()))
            .await?;
        files.retain(StoredFile::included);
        Ok(files)
    }

    /// An attachment part for one of this chat's files.
    async fn attachment(&self, actor: &Actor, chat: ChatId, id: FileId) -> DomainResult<Part> {
        let file = self
            .stores
            .files
            .get(actor.user_id, id)
            .await?
            .filter(|file| file.owner() == FileOwner::Chat(chat))
            .ok_or_else(|| DomainError::not_found("File", id.to_string()))?;
        Ok(match file.media() {
            Some(media) if media.kind() == FileKind::Audio => Part::Audio {
                file_id: file.id(),
                format: audio_format(media).to_owned(),
                transcript: None,
                duration_ms: None,
            },
            _ => Part::File {
                file_id: file.id(),
                name: file.name().to_owned(),
                media_type: file.media_type().to_owned(),
            },
        })
    }
}

/// The `format` of an audio part (`input_audio` names).
fn audio_format(media: MediaType) -> &'static str {
    match media {
        MediaType::Mpeg => "mp3",
        _ => "wav",
    }
}

/// The chat's latest assistant message when it waits for decisions.
fn paused(history: &[Message]) -> Option<&Message> {
    history
        .iter()
        .rev()
        .find(|message| message.role() == Role::Assistant)
        .filter(|message| message.status() == MessageStatus::AwaitingApproval)
}

/// The decisions with trimmed reasons, when they cover each pending call of `message` exactly
/// once.
fn checked(message: &Message, decisions: Vec<CallDecision>) -> DomainResult<Vec<CallDecision>> {
    let pending: HashSet<_> = message.pending_calls().map(|call| call.id).collect();
    let mut decided = HashSet::new();
    let exact = decisions
        .iter()
        .all(|decision| pending.contains(&decision.call_id) && decided.insert(decision.call_id))
        && decided.len() == pending.len();
    if !exact {
        return Err(DomainError::validation(
            "Decide each pending tool call of this message exactly once.",
        )
        .with_field("decisions"));
    }
    decisions
        .into_iter()
        .map(|mut decision| {
            decision.reason = decision
                .reason
                .map(|reason| reason.trim().to_owned())
                .filter(|reason| !reason.is_empty() && decision.decision == Decision::Deny);
            if decision
                .reason
                .as_ref()
                .is_some_and(|reason| reason.chars().count() > REASON_MAX_CHARS)
            {
                return Err(DomainError::validation(format!(
                    "A reason must be at most {REASON_MAX_CHARS} characters."
                ))
                .with_field("reason"));
            }
            Ok(decision)
        })
        .collect()
}

fn not_awaiting() -> DomainError {
    DomainError::business_rule(
        "This message is not waiting for a decision.",
        NOT_AWAITING_APPROVAL,
    )
}

fn missing_snapshot(message: MessageId) -> DomainError {
    DomainError::Internal {
        key: "core.chat.snapshot.missing".to_owned(),
        source: Some(format!("message {message}").into()),
    }
}

/// Why a schedule cannot run on `model` and pauses: the model is no longer offered, or it or its
/// connection is turned off. `None` when it can run.
fn model_pause(model: &Model, provider: &Provider) -> Option<ScheduledTurn> {
    let (reason, message) = if !model.available() {
        (
            MODEL_REMOVED,
            "This schedule's model is no longer offered by its provider. Choose another model, \
             then turn the schedule on again.",
        )
    } else if !model.enabled() {
        (
            MODEL_TURNED_OFF,
            "This schedule's model is turned off. Turn it on or choose another model, then turn \
             the schedule on again.",
        )
    } else if !provider.enabled() {
        (
            MODEL_TURNED_OFF,
            "This schedule's provider connection is turned off. Turn it on or choose another \
             model, then turn the schedule on again.",
        )
    } else {
        return None;
    };
    Some(ScheduledTurn::Paused { reason, message })
}

/// The files that only `removed` name (attachments, spoken replies, tool images): none of
/// `kept` names them. Regenerate, Retry, and Edit delete them with the messages, so they no
/// longer count toward the storage quota. Unsent uploads are named by no message and stay.
fn orphans<'a>(removed: &[Message], kept: impl Iterator<Item = &'a Message>) -> Vec<FileId> {
    let kept: HashSet<FileId> = kept.flat_map(Message::named_files).collect();
    let mut seen = HashSet::new();
    removed
        .iter()
        .flat_map(Message::named_files)
        .filter(|id| !kept.contains(id) && seen.insert(*id))
        .collect()
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use chrono::Duration;

    use super::*;
    use crate::domains::chat::message::{
        Approval, ResultContent, ToolCallPart, ToolResultPart, ToolStatus,
    };
    use crate::domains::chat::ports::{ChatQuery, MessageRepository};
    use crate::domains::chat::service::NewChat;
    use crate::domains::chat::service::fixture::{
        Fixture, chat, fixture, model, pause, send, server,
    };
    use crate::domains::file::FileUpdate;
    use crate::domains::project::NewProject;
    use crate::domains::provider::{ModelRepository, ModelUpdate, ProviderUpdate};
    use crate::domains::schedule::{NewSchedule, OnAsk};
    use crate::domains::settings::SettingsRepository;
    use crate::ports::clock::Clock;
    use crate::ports::secret_cipher::SECRET_UNREADABLE;
    use crate::shared::reasoning::ReasoningLevel;
    use crate::testing::{actor, remote_model};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n....";

    fn is_not_found(error: &DomainError, entity: &str) -> bool {
        matches!(error, DomainError::EntityNotFound { entity_name, .. } if entity_name == entity)
    }

    async fn history(f: &Fixture, caller: &Actor, chat: &Chat) -> Vec<Message> {
        f.store.history(caller.user_id, chat.id()).await.unwrap()
    }

    fn texts(history: &[Message]) -> Vec<(Role, String)> {
        history
            .iter()
            .map(|message| (message.role(), message.text_content()))
            .collect()
    }

    fn decide(message: &Message, decision: Decision, scope: DecisionScope) -> TurnInput {
        TurnInput::Decide {
            message_id: message.id(),
            decisions: message
                .pending_calls()
                .map(|call| CallDecision {
                    call_id: call.id,
                    decision,
                    scope,
                    reason: None,
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn send_saves_the_message_and_prepares_the_turn() {
        let f = fixture();
        let caller = actor();
        let (model, _) = model(&f, &caller).await;
        let server = server(&f, &caller).await;
        let input = NewProject {
            name: "Work".to_owned(),
            default_model_id: Some(model),
            tool_server_ids: vec![server],
            ..NewProject::default()
        };
        let project = f.projects.create(&caller, input).await.unwrap();
        let spec = Bytes::from_static(b"# Spec");
        let included = f
            .files
            .upload(&caller, FileOwner::Project(project.id()), "spec.md", spec)
            .await
            .unwrap();
        let old = Bytes::from_static(b"# Old");
        let left_out = f
            .files
            .upload(&caller, FileOwner::Project(project.id()), "old.md", old)
            .await
            .unwrap();
        let exclude = FileUpdate {
            included: Some(false),
            ..FileUpdate::default()
        };
        f.files
            .update(&caller, left_out.id(), exclude)
            .await
            .unwrap();
        let draft = NewChat {
            project_id: Some(project.id()),
            model_id: Some(model),
            reasoning: Some(ReasoningLevel::Low),
            ..NewChat::default()
        };
        let chat = f.chats.create(&caller, draft).await.unwrap();
        let png = Bytes::from_static(PNG);
        let image = f
            .files
            .upload(&caller, FileOwner::Chat(chat.id()), "shot.png", png)
            .await
            .unwrap();
        // A tenth of a second of 16 kHz push-to-talk audio.
        let wav = crate::domains::file::wav(&[0; 3_200], 16_000);
        let clip = f
            .files
            .upload(&caller, FileOwner::Chat(chat.id()), "clip.wav", wav)
            .await
            .unwrap();
        let settings = UserSettings::empty(caller.user_id, f.clock.now())
            .with_instructions("Call me Sam.", f.clock.now());
        f.store.save(&settings).await.unwrap();

        let input = TurnInput::Send {
            text: "  What changed\nin the spec?  ".to_owned(),
            file_ids: vec![image.id(), clip.id(), image.id()],
            edit_from: None,
        };
        let turn = f.chats.prepare(&caller, chat.id(), input).await.unwrap();
        assert_eq!(turn.actor, caller);
        assert_eq!(turn.mode, RunMode::Interactive);
        assert_eq!(turn.chat.title(), "What changed in the spec?");
        let stored = f.chats.get(&caller, chat.id()).await.unwrap();
        assert_eq!(stored.title(), turn.chat.title());
        assert_eq!(turn.settings.instructions(), "Call me Sam.");
        assert_eq!(turn.project.as_ref().map(Project::id), Some(project.id()));
        assert_eq!(turn.model.id(), model);
        assert!(turn.capabilities.tools);
        let key = turn
            .target
            .provider
            .api_key
            .as_ref()
            .expect("the opened key");
        assert_eq!(key.expose(), b"sk-1");
        assert_eq!(turn.target.remote_id, "gpt-5.6-terra");
        let files: Vec<FileId> = turn.files.iter().map(StoredFile::id).collect();
        assert_eq!(files, [included.id()], "included project files only");
        let aliases: Vec<&str> = turn
            .tools
            .tools
            .iter()
            .map(|tool| tool.alias.as_str())
            .collect();
        assert_eq!(aliases, ["github__search"]);
        let snapshot_aliases: Vec<&str> = turn
            .context
            .tools
            .iter()
            .map(|tool| tool.alias.as_str())
            .collect();
        assert_eq!(snapshot_aliases, ["github__search"]);
        assert_eq!(
            turn.servers
                .iter()
                .map(ToolServer::name)
                .collect::<Vec<_>>(),
            ["GitHub"],
            "the servers the snapshot offers tools from"
        );
        assert!(turn.context.system.starts_with("Call me Sam."));
        let files: Vec<FileId> = turn.context.files.iter().map(|file| file.file_id).collect();
        assert_eq!(files, [included.id()], "the preamble");
        for id in [included.id(), image.id(), clip.id()] {
            assert!(turn.references.contains_key(&id), "metadata of {id}");
        }
        let saved = crate::domains::chat::TurnContextRepository::get(
            f.store.as_ref(),
            caller.user_id,
            chat.id(),
            &turn.context.hash,
        )
        .await
        .unwrap();
        assert_eq!(saved.as_ref(), Some(&turn.context), "the snapshot is saved");

        let message = turn.last_message().expect("the user message");
        assert_eq!(message.role(), Role::User);
        assert_eq!(
            message.parts(),
            [
                Part::Text {
                    text: "What changed\nin the spec?".to_owned()
                },
                Part::File {
                    file_id: image.id(),
                    name: "shot.png".to_owned(),
                    media_type: "image/png".to_owned(),
                },
                Part::Audio {
                    file_id: clip.id(),
                    format: "wav".to_owned(),
                    transcript: None,
                    duration_ms: None,
                },
            ],
            "trimmed text, each attachment once, audio as an audio part"
        );
        assert_eq!(turn.history, history(&f, &caller, &chat).await);

        let turn = f
            .chats
            .prepare(&caller, chat.id(), send("And now?"))
            .await
            .unwrap();
        assert_eq!(
            turn.chat.title(),
            "What changed in the spec?",
            "titled once"
        );
        assert_eq!(turn.history.len(), 2);
    }

    #[tokio::test]
    async fn an_attachment_only_message_is_titled_by_the_file_name() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let png = Bytes::from_static(PNG);
        let image = f
            .files
            .upload(&caller, FileOwner::Chat(chat.id()), "receipt.png", png)
            .await
            .unwrap();
        let input = TurnInput::Send {
            text: " ".to_owned(),
            file_ids: vec![image.id()],
            edit_from: None,
        };
        let turn = f.chats.prepare(&caller, chat.id(), input).await.unwrap();
        assert_eq!(turn.chat.title(), "receipt.png");
    }

    #[tokio::test]
    async fn validates_before_writing_anything() {
        let f = fixture();
        let caller = actor();
        let other = chat(&f, &caller).await;
        let chat = chat(&f, &caller).await;
        let png = Bytes::from_static(PNG);
        let foreign = f
            .files
            .upload(&caller, FileOwner::Chat(other.id()), "a.png", png)
            .await
            .unwrap();

        let error = f
            .chats
            .prepare(&caller, chat.id(), send("  \n "))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Type a message or attach a file.");
        let input = TurnInput::Send {
            text: "Look".to_owned(),
            file_ids: vec![foreign.id()],
            edit_from: None,
        };
        let error = f
            .chats
            .prepare(&caller, chat.id(), input)
            .await
            .unwrap_err();
        assert!(is_not_found(&error, "File"), "another chat's file");
        let input = TurnInput::Send {
            text: "Edit".to_owned(),
            file_ids: Vec::new(),
            edit_from: Some(MessageId::generate()),
        };
        let error = f
            .chats
            .prepare(&caller, chat.id(), input)
            .await
            .unwrap_err();
        assert!(is_not_found(&error, "Message"));
        let error = f
            .chats
            .prepare(&caller, chat.id(), TurnInput::Regenerate)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "There is no message to answer yet.");
        assert!(history(&f, &caller, &chat).await.is_empty());
        assert_eq!(f.chats.get(&caller, chat.id()).await.unwrap().title(), "");
    }

    #[tokio::test]
    async fn a_turn_over_the_context_window_writes_nothing() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let model = chat.model_id().unwrap();
        let limits = ModelUpdate {
            context_window: Some(Some(1_000)),
            max_output_tokens: Some(Some(200)),
            ..ModelUpdate::default()
        };
        f.models.update(&caller, model, limits).await.unwrap();
        let error = f
            .chats
            .prepare(&caller, chat.id(), send(&"x".repeat(4_000)))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "This message does not fit in the model's context window."
        );
        assert!(history(&f, &caller, &chat).await.is_empty());
        assert_eq!(f.chats.get(&caller, chat.id()).await.unwrap().title(), "");

        let paused = {
            f.chats
                .prepare(&caller, chat.id(), send("Short"))
                .await
                .unwrap();
            pause(&f, &caller, &chat).await
        };
        f.chats
            .prepare(&caller, chat.id(), send(&"y".repeat(4_000)))
            .await
            .unwrap_err();
        let stored = history(&f, &caller, &chat).await;
        assert_eq!(stored.len(), 2, "the paused round was not skipped");
        assert_eq!(stored[1].id(), paused.id());
        assert_eq!(stored[1].status(), MessageStatus::AwaitingApproval);
    }

    #[tokio::test]
    async fn requires_a_usable_model_and_a_readable_key() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let model = chat.model_id().unwrap();
        let provider = f
            .chats
            .prepare(&caller, chat.id(), send("Hi"))
            .await
            .unwrap();
        let provider = provider.provider.id();

        let off = ModelUpdate {
            enabled: Some(false),
            ..ModelUpdate::default()
        };
        f.models.update(&caller, model, off).await.unwrap();
        let error = f
            .chats
            .prepare(&caller, chat.id(), send("Hi"))
            .await
            .unwrap_err();
        assert_eq!(error.code(), MODEL_UNAVAILABLE);
        assert_eq!(
            error.to_string(),
            "This model is turned off. Turn it on in the provider settings or choose another model."
        );
        let on = ModelUpdate {
            enabled: Some(true),
            ..ModelUpdate::default()
        };
        f.models.update(&caller, model, on).await.unwrap();

        f.gateway.push_models(Vec::new());
        f.providers.refresh(&caller, provider).await.unwrap();
        let error = f
            .chats
            .prepare(&caller, chat.id(), send("Hi"))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "This model is no longer offered by its provider. Choose another model."
        );
        f.gateway.push_models(vec![remote_model("gpt-5.6-terra")]);
        f.providers.refresh(&caller, provider).await.unwrap();

        let disabled = ProviderUpdate {
            enabled: Some(false),
            ..ProviderUpdate::default()
        };
        f.providers
            .update(&caller, provider, disabled)
            .await
            .unwrap();
        let error = f
            .chats
            .prepare(&caller, chat.id(), send("Hi"))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "This model's provider connection is turned off."
        );
        let enabled = ProviderUpdate {
            enabled: Some(true),
            ..ProviderUpdate::default()
        };
        f.providers
            .update(&caller, provider, enabled)
            .await
            .unwrap();

        f.cipher.rotate();
        let error = f
            .chats
            .prepare(&caller, chat.id(), send("Hi"))
            .await
            .unwrap_err();
        assert_eq!(error.code(), SECRET_UNREADABLE);
        assert_eq!(
            history(&f, &caller, &chat).await.len(),
            1,
            "nothing saved on failure"
        );

        let no_model = f.chats.create(&caller, NewChat::default()).await.unwrap();
        let error = f
            .chats
            .prepare(&caller, no_model.id(), send("Hi"))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Choose a model for this chat.");
    }

    #[tokio::test]
    async fn a_new_message_skips_pending_calls() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.chats
            .prepare(&caller, chat.id(), send("Find it"))
            .await
            .unwrap();
        let paused = pause(&f, &caller, &chat).await;

        let turn = f
            .chats
            .prepare(&caller, chat.id(), send("Never mind"))
            .await
            .unwrap();
        let roles: Vec<Role> = turn.history.iter().map(Message::role).collect();
        assert_eq!(roles, [Role::User, Role::Assistant, Role::Tool, Role::User]);
        let assistant = &turn.history[1];
        assert_eq!(assistant.status(), MessageStatus::Complete);
        let approvals: Vec<(Approval, Option<&str>)> = assistant
            .calls()
            .map(|call| (call.approval, call.deny_reason.as_deref()))
            .collect();
        assert_eq!(
            approvals,
            [
                (Approval::Denied, Some(SKIPPED)),
                (Approval::Denied, Some(SKIPPED)),
                (Approval::Auto, None),
            ]
        );
        let ids: Vec<_> = paused.calls().map(|call| call.id).collect();
        assert_eq!(
            turn.history[2].parts(),
            [
                Part::ToolResult(ToolResultPart::skipped(ids[0], ToolStatus::Denied, SKIPPED)),
                Part::ToolResult(ToolResultPart::skipped(ids[1], ToolStatus::Denied, SKIPPED)),
                Part::ToolResult(ToolResultPart::skipped(
                    ids[2],
                    ToolStatus::Cancelled,
                    SKIPPED
                )),
            ],
            "every call has a result before the next request"
        );
        assert_eq!(turn.history[3].text_content(), "Never mind");
    }

    #[test]
    fn orphans_are_files_only_the_removed_messages_name() {
        let (user, chat, now) = (actor().user_id, ChatId::generate(), chrono::Utc::now());
        let file = |file_id| Part::File {
            file_id,
            name: "a.txt".to_owned(),
            media_type: "text/plain".to_owned(),
        };
        let audio = |file_id| Part::Audio {
            file_id,
            format: "wav".to_owned(),
            transcript: None,
            duration_ms: Some(1_000),
        };
        let [kept, replaced, spoken, image] = [(); 4].map(|()| FileId::generate());
        let earlier = Message::user(user, chat, vec![file(kept)], now);
        let edited = Message::user(user, chat, vec![file(kept), file(replaced)], now);
        let answer = Message::user(user, chat, vec![audio(spoken)], now);
        let tools = Message::tool(
            user,
            chat,
            vec![ToolResultPart {
                call_id: crate::shared::ids::CallId::generate(),
                status: ToolStatus::Ok,
                is_error: false,
                content: vec![
                    ResultContent::Image { file_id: image },
                    ResultContent::Image { file_id: image },
                ],
                truncated: false,
            }],
            now,
        );
        let removed = [edited, answer, tools];
        assert_eq!(
            orphans(&removed, [&earlier].into_iter()),
            [replaced, spoken, image],
            "each once, without the file an earlier message still names"
        );
        let resent = Message::user(user, chat, vec![file(replaced)], now);
        assert_eq!(
            orphans(&removed, [&earlier, &resent].into_iter()),
            [spoken, image],
            "an edit that keeps an attachment keeps its file"
        );
    }

    #[tokio::test]
    async fn edit_replaces_the_tail_and_regenerate_drops_the_answer() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.chats
            .prepare(&caller, chat.id(), send("First"))
            .await
            .unwrap();
        let second = f
            .chats
            .prepare(&caller, chat.id(), send("Second"))
            .await
            .unwrap();
        let second = second.last_message().unwrap().id();
        pause(&f, &caller, &chat).await;

        let error = f
            .chats
            .prepare(
                &caller,
                chat.id(),
                TurnInput::Send {
                    text: "x".to_owned(),
                    file_ids: Vec::new(),
                    edit_from: Some(history(&f, &caller, &chat).await[2].id()),
                },
            )
            .await
            .unwrap_err();
        assert!(
            is_not_found(&error, "Message"),
            "only user messages can be edited"
        );

        let edit = TurnInput::Send {
            text: "Second, edited".to_owned(),
            file_ids: Vec::new(),
            edit_from: Some(second),
        };
        let turn = f.chats.prepare(&caller, chat.id(), edit).await.unwrap();
        assert_eq!(
            texts(&turn.history),
            [
                (Role::User, "First".to_owned()),
                (Role::User, "Second, edited".to_owned()),
            ]
        );

        pause(&f, &caller, &chat).await;
        let turn = f
            .chats
            .prepare(&caller, chat.id(), TurnInput::Regenerate)
            .await
            .unwrap();
        assert_eq!(
            turn.history.len(),
            2,
            "the answer after the last user message is gone"
        );
        assert_eq!(
            turn.last_message().unwrap().text_content(),
            "Second, edited"
        );
    }

    #[tokio::test]
    async fn decisions_continue_from_the_snapshot() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.chats
            .prepare(&caller, chat.id(), send("Clean up"))
            .await
            .unwrap();
        let paused = pause(&f, &caller, &chat).await;
        let calls: Vec<_> = paused.pending_calls().cloned().collect();
        let input = TurnInput::Decide {
            message_id: paused.id(),
            decisions: vec![
                CallDecision {
                    call_id: calls[0].id,
                    decision: Decision::Approve,
                    scope: DecisionScope::Chat,
                    reason: Some("ignored for approvals".to_owned()),
                },
                CallDecision {
                    call_id: calls[1].id,
                    decision: Decision::Deny,
                    scope: DecisionScope::Once,
                    reason: Some("  Not that one.  ".to_owned()),
                },
            ],
        };
        let turn = f.chats.prepare(&caller, chat.id(), input).await.unwrap();
        assert_eq!(turn.mode, RunMode::Interactive);
        let snapshot = &turn.context;
        assert_eq!(snapshot.system, "Be brief.");
        assert!(
            turn.tools.tools.is_empty(),
            "the snapshot's tools, not today's"
        );
        assert!(
            turn.chat.approved_tools().is_empty(),
            "the fixture's calls name no stored server, so there is nothing to approve"
        );

        let decided = turn.last_message().unwrap();
        assert_eq!(decided.id(), paused.id());
        assert_eq!(decided.status(), MessageStatus::Complete);
        let approvals: Vec<(Approval, Option<&str>)> = decided
            .calls()
            .map(|call| (call.approval, call.deny_reason.as_deref()))
            .collect();
        assert_eq!(
            approvals,
            [
                (Approval::Approved, None),
                (Approval::Denied, Some("Not that one.")),
                (Approval::Auto, None),
            ]
        );

        let again = decide(&paused, Decision::Approve, DecisionScope::Once);
        let error = f
            .chats
            .prepare(&caller, chat.id(), again)
            .await
            .unwrap_err();
        assert_eq!(
            error.code(),
            NOT_AWAITING_APPROVAL,
            "each decision applies once"
        );
    }

    #[tokio::test]
    async fn decisions_must_cover_exactly_the_pending_calls() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.chats
            .prepare(&caller, chat.id(), send("Go"))
            .await
            .unwrap();
        let paused = pause(&f, &caller, &chat).await;
        let calls: Vec<_> = paused.calls().cloned().collect();
        let one = |call: &ToolCallPart| CallDecision {
            call_id: call.id,
            decision: Decision::Approve,
            scope: DecisionScope::Once,
            reason: None,
        };
        let cases = [
            vec![one(&calls[0])],
            vec![one(&calls[0]), one(&calls[0]), one(&calls[1])],
            vec![one(&calls[0]), one(&calls[1]), one(&calls[2])],
            Vec::new(),
        ];
        for decisions in cases {
            let input = TurnInput::Decide {
                message_id: paused.id(),
                decisions,
            };
            let error = f
                .chats
                .prepare(&caller, chat.id(), input)
                .await
                .unwrap_err();
            assert_eq!(
                error.to_string(),
                "Decide each pending tool call of this message exactly once."
            );
        }
        let mut long = one(&calls[1]);
        long.decision = Decision::Deny;
        long.reason = Some("x".repeat(501));
        let input = TurnInput::Decide {
            message_id: paused.id(),
            decisions: vec![one(&calls[0]), long],
        };
        let error = f
            .chats
            .prepare(&caller, chat.id(), input)
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "A reason must be at most 500 characters."
        );
        let stored = history(&f, &caller, &chat).await;
        assert_eq!(
            stored[1].status(),
            MessageStatus::AwaitingApproval,
            "nothing applied"
        );

        let unknown = TurnInput::Decide {
            message_id: MessageId::generate(),
            decisions: Vec::new(),
        };
        let error = f
            .chats
            .prepare(&caller, chat.id(), unknown)
            .await
            .unwrap_err();
        assert!(is_not_found(&error, "Message"));
        let user_message = TurnInput::Decide {
            message_id: stored[0].id(),
            decisions: Vec::new(),
        };
        let error = f
            .chats
            .prepare(&caller, chat.id(), user_message)
            .await
            .unwrap_err();
        assert_eq!(error.code(), NOT_AWAITING_APPROVAL);
    }

    #[tokio::test]
    async fn a_scheduled_run_starts_an_unread_chat_with_the_prompt() {
        let f = fixture();
        let caller = actor();
        let (model, _) = model(&f, &caller).await;
        let server = server(&f, &caller).await;
        let project = NewProject {
            name: "Ops".to_owned(),
            tool_server_ids: vec![server],
            ..NewProject::default()
        };
        let project = f.projects.create(&caller, project).await.unwrap();
        let input = NewSchedule {
            name: "Digest".to_owned(),
            cron: "0 9 * * *".to_owned(),
            timezone: "Pacific/Auckland".to_owned(),
            prompt: "Summarize the incidents.".to_owned(),
            project_id: Some(project.id()),
            model_id: Some(model),
            reasoning: Some(ReasoningLevel::High),
            on_ask: OnAsk::Pause,
            ..NewSchedule::default()
        };
        let schedule = f.schedules.create(&caller, input).await.unwrap();
        f.clock.advance(Duration::hours(12));
        let firing = f.schedules.run_now(&caller, schedule.id()).await.unwrap();
        let chat_id = firing.chat_id;

        let turn = scheduled(&f, firing).await;
        assert_eq!(turn.chat.id(), chat_id, "the chat the run reserved");
        assert_eq!(
            turn.mode,
            RunMode::Unattended {
                on_ask: OnAsk::Pause
            }
        );
        assert_eq!(
            turn.chat.title(),
            "Digest · 2026-01-02",
            "the date in the schedule's zone"
        );
        assert_eq!(turn.chat.schedule_id(), Some(schedule.id()));
        assert_eq!(turn.chat.project_id(), Some(project.id()));
        assert_eq!(turn.chat.model_id(), Some(model));
        assert_eq!(turn.chat.reasoning(), Some(ReasoningLevel::High));
        assert!(turn.chat.unread());
        assert_eq!(
            turn.schedule.as_ref().map(Schedule::id),
            Some(schedule.id())
        );
        assert_eq!(
            texts(&turn.history),
            [(Role::User, "Summarize the incidents.".to_owned())]
        );
        assert_eq!(turn.tools.tools.len(), 1, "the project's tools");
        assert_eq!(history(&f, &caller, &turn.chat).await, turn.history);
        let stored = f.chats.get(&caller, turn.chat.id()).await.unwrap();
        assert!(stored.unread());
    }

    #[tokio::test]
    async fn a_standalone_schedule_runs_without_tools_and_needs_its_model() {
        let f = fixture();
        let caller = actor();
        let (model, provider) = model(&f, &caller).await;
        server(&f, &caller).await;
        let input = NewSchedule {
            name: "Joke".to_owned(),
            cron: "0 9 * * *".to_owned(),
            timezone: "UTC".to_owned(),
            prompt: "Tell a joke.".to_owned(),
            instructions: "Keep it clean.".to_owned(),
            model_id: Some(model),
            ..NewSchedule::default()
        };
        let schedule = f.schedules.create(&caller, input).await.unwrap();
        let firing = f.schedules.run_now(&caller, schedule.id()).await.unwrap();
        let turn = scheduled(&f, firing).await;
        assert!(turn.tools.tools.is_empty());
        assert!(turn.project.is_none());
        assert_eq!(
            turn.schedule.as_ref().map(Schedule::instructions),
            Some("Keep it clean."),
            "the standalone schedule's instructions travel with the turn"
        );
        assert_eq!(
            turn.mode,
            RunMode::Unattended {
                on_ask: OnAsk::Deny
            }
        );

        f.providers.delete(&caller, provider).await.unwrap();
        let firing = f.schedules.run_now(&caller, schedule.id()).await.unwrap();
        let chats_before = chat_count(&f, &caller).await;
        let paused = f.chats.prepare_scheduled(firing).await.unwrap();
        assert!(
            matches!(paused, ScheduledTurn::Paused { reason, .. } if reason == MODEL_REMOVED),
            "{paused:?}"
        );
        assert_eq!(
            chats_before,
            chat_count(&f, &caller).await,
            "no empty chat for a run that cannot start"
        );
    }

    #[tokio::test]
    async fn a_schedule_pauses_when_its_model_or_connection_cannot_answer() {
        let f = fixture();
        let caller = actor();
        let (model, provider) = model(&f, &caller).await;
        let input = NewSchedule {
            name: "Joke".to_owned(),
            cron: "0 9 * * *".to_owned(),
            timezone: "UTC".to_owned(),
            prompt: "Tell a joke.".to_owned(),
            model_id: Some(model),
            ..NewSchedule::default()
        };
        let schedule = f.schedules.create(&caller, input).await.unwrap();
        let reason = |turn: ScheduledTurn| match turn {
            ScheduledTurn::Paused { reason, message } => {
                assert!(
                    message.ends_with("turn the schedule on again."),
                    "{message}"
                );
                Some(reason)
            }
            ScheduledTurn::Ready(_) => None,
        };
        let start = || async {
            let firing = f.schedules.run_now(&caller, schedule.id()).await.unwrap();
            reason(f.chats.prepare_scheduled(firing).await.unwrap())
        };

        // The connection turned off: the model cannot answer.
        let off = ProviderUpdate {
            enabled: Some(false),
            ..ProviderUpdate::default()
        };
        f.providers.update(&caller, provider, off).await.unwrap();
        assert_eq!(start().await, Some(MODEL_TURNED_OFF));
        let on = ProviderUpdate {
            enabled: Some(true),
            ..ProviderUpdate::default()
        };
        f.providers.update(&caller, provider, on).await.unwrap();

        // The provider no longer lists the model.
        f.gateway.push_models(vec![remote_model("another-model")]);
        f.providers.refresh(&caller, provider).await.unwrap();
        assert_eq!(start().await, Some(MODEL_REMOVED));
        f.gateway.push_models(vec![remote_model("gpt-5.6-terra")]);
        f.providers.refresh(&caller, provider).await.unwrap();
        assert_eq!(start().await, None, "listed again");

        // The model is turned off (stored directly: the model service would pause the schedule
        // itself, and a schedule paused before its run still reaches the scheduler through Run now).
        let stored = ModelRepository::get(f.store.as_ref(), caller.user_id, model)
            .await
            .unwrap()
            .unwrap();
        let off = stored.with_enabled(false);
        ModelRepository::update(f.store.as_ref(), &off)
            .await
            .unwrap();
        assert_eq!(start().await, Some(MODEL_TURNED_OFF));
        assert_eq!(
            chat_count(&f, &caller).await,
            1,
            "only the run that started wrote a chat"
        );
    }

    async fn scheduled(f: &Fixture, firing: Firing) -> PreparedTurn {
        f.chats
            .prepare_scheduled(firing)
            .await
            .unwrap()
            .ready()
            .expect("the run starts")
    }

    async fn chat_count(f: &Fixture, caller: &Actor) -> usize {
        f.chats
            .list(caller, ChatQuery::default())
            .await
            .unwrap()
            .items
            .len()
    }

    #[tokio::test]
    async fn chat_uploads_need_the_callers_chat() {
        let f = fixture();
        let alice = actor();
        let chat = chat(&f, &alice).await;
        let error = f
            .files
            .upload(
                &actor(),
                FileOwner::Chat(chat.id()),
                "a.png",
                Bytes::from_static(PNG),
            )
            .await
            .unwrap_err();
        assert!(is_not_found(&error, "Chat"));
        assert!(
            f.files
                .upload(
                    &alice,
                    FileOwner::Chat(chat.id()),
                    "a.png",
                    Bytes::from_static(PNG)
                )
                .await
                .is_ok()
        );
    }
}
