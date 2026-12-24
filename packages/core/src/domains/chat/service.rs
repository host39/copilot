//! Chat use cases: settings, read state, search, save as persona, startup recovery, and turn
//! preparation (`prepare`, in the submodule).

#[cfg(test)]
mod fixture;
mod prepare;
mod report;
mod review;

use std::sync::Arc;

use futures_util::future::try_join;

use crate::domains::chat::entities::Chat;
use crate::domains::chat::fork::{ChatFork, forked_history, last_turn};
use crate::domains::chat::message::{Role, settled};
use crate::domains::chat::ports::{
    ChatQuery, ChatRepository, ChatSummary, HistorySummaryRepository, MessagePage, MessageRange,
    MessageRepository, Page, SearchHit, TurnContextRepository,
};
use crate::domains::chat::summary::HistorySummary;
use crate::domains::chat::threads::{closed, started};
use crate::domains::conversation::Extensions;
use crate::domains::file::{
    FileLimits, FileOwner, FileRepository, MEBIBYTE, StoredFile, storage_full,
};
use crate::domains::note::NoteRepository;
use crate::domains::persona::{Persona, PersonaRepository, with_persona};
use crate::domains::provider::{Connections, ModelRepository};
use crate::domains::schedule::ScheduleRepository;
use crate::domains::settings::SettingsRepository;
use crate::domains::tool::{ServerOverride, ToolServerRepository, ToolService};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::builtin_tool::BuiltinTool;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, MessageId, ModelId, PersonaId, ScheduleId};
use crate::shared::reasoning::ReasoningLevel;
use crate::shared::tags::Tags;

/// Largest page of the chat list.
const PAGE_MAX: u32 = 100;
/// Search results per request at most.
const SEARCH_LIMIT_MAX: u32 = 50;
/// Longest search text, in characters.
const SEARCH_MAX_CHARS: usize = 200;

/// The repositories a [`ChatService`] reads and writes.
#[derive(Clone)]
pub struct ChatRepositories {
    pub chats: Arc<dyn ChatRepository>,
    pub messages: Arc<dyn MessageRepository>,
    pub contexts: Arc<dyn TurnContextRepository>,
    pub summaries: Arc<dyn HistorySummaryRepository>,
    pub notes: Arc<dyn NoteRepository>,
    pub settings: Arc<dyn SettingsRepository>,
    pub personas: Arc<dyn PersonaRepository>,
    pub models: Arc<dyn ModelRepository>,
    pub files: Arc<dyn FileRepository>,
    pub schedules: Arc<dyn ScheduleRepository>,
    pub servers: Arc<dyn ToolServerRepository>,
}

impl ChatRepositories {
    /// Every repository from one store that implements them all (the database adapter, or
    /// `testing::MemoryStore`).
    pub fn shared<S>(store: Arc<S>) -> Self
    where
        S: ChatRepository
            + MessageRepository
            + TurnContextRepository
            + HistorySummaryRepository
            + NoteRepository
            + SettingsRepository
            + PersonaRepository
            + ModelRepository
            + FileRepository
            + ScheduleRepository
            + ToolServerRepository
            + 'static,
    {
        Self {
            chats: store.clone(),
            messages: store.clone(),
            contexts: store.clone(),
            summaries: store.clone(),
            notes: store.clone(),
            settings: store.clone(),
            personas: store.clone(),
            models: store.clone(),
            files: store.clone(),
            schedules: store.clone(),
            servers: store,
        }
    }
}

/// Input of [`ChatService::create`] (the new chat draft). The title comes from the first user
/// message.
#[derive(Clone, Debug, Default)]
pub struct NewChat {
    /// `None` for the oldest privileged assistant.
    pub persona_id: Option<PersonaId>,
    pub model_id: Option<ModelId>,
    pub instructions: String,
    pub reasoning: Option<ReasoningLevel>,
    /// `None` inherits the persona's.
    pub builtin_tools: Option<Vec<BuiltinTool>>,
    pub tool_overrides: Vec<ServerOverride>,
    pub voice_replies: bool,
    /// LiteLLM tags (`Tags::parse`); `None` uses the connection's.
    pub tags: Option<Vec<String>>,
}

/// Input of [`ChatService::update`]; `None` keeps a field, and an inner `None` clears it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatUpdate {
    pub title: Option<String>,
    pub model_id: Option<Option<ModelId>>,
    pub instructions: Option<String>,
    pub reasoning: Option<Option<ReasoningLevel>>,
    pub builtin_tools: Option<Option<Vec<BuiltinTool>>>,
    /// Replaces every override.
    pub tool_overrides: Option<Vec<ServerOverride>>,
    pub pinned: Option<bool>,
    pub voice_replies: Option<bool>,
    /// LiteLLM tags (`Tags::parse`); an inner `None` uses the connection's again, and an empty
    /// list sends none.
    pub tags: Option<Option<Vec<String>>>,
}

#[derive(Clone)]
pub struct ChatService {
    stores: ChatRepositories,
    tools: ToolService,
    clock: Arc<dyn Clock>,
    connections: Connections,
    max_storage_mb: u64,
    /// The optional features that are on.
    extensions: Extensions,
    /// Whether this server reads documents.
    documents: bool,
}

impl ChatService {
    /// `connections` answer the chats.
    pub fn new(
        stores: ChatRepositories,
        tools: ToolService,
        clock: Arc<dyn Clock>,
        connections: Connections,
    ) -> Self {
        Self {
            stores,
            tools,
            clock,
            connections,
            max_storage_mb: FileLimits::default().max_storage_mb,
            extensions: Extensions::default(),
            documents: false,
        }
    }

    /// The optional features that add to turns.
    #[must_use]
    pub fn with_extensions(mut self, extensions: Extensions) -> Self {
        self.extensions = extensions;
        self
    }

    /// Turns on reading documents, for the users who want it.
    #[must_use]
    pub fn with_documents(mut self, on: bool) -> Self {
        self.documents = on;
        self
    }

    /// The storage quota that the file copies of a fork count against.
    #[must_use]
    pub fn with_limits(mut self, limits: FileLimits) -> Self {
        self.max_storage_mb = limits.max_storage_mb;
        self
    }

    /// The sidebar lists, most recently updated first, with unread and awaiting-approval flags.
    pub async fn list(
        &self,
        actor: &Actor,
        mut query: ChatQuery,
    ) -> DomainResult<Page<ChatSummary>> {
        if let Some(persona) = query.persona {
            self.check_persona(actor, persona).await?;
        }
        if let Some(schedule) = query.schedule {
            self.check_schedule(actor, schedule).await?;
        }
        query.limit = query.limit.clamp(1, PAGE_MAX);
        self.stores.chats.list(actor.user_id, query).await
    }

    pub async fn get(&self, actor: &Actor, id: ChatId) -> DomainResult<Chat> {
        self.stores
            .chats
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| not_found(id))
    }

    /// The part of the chat's messages that `range` names, in order.
    pub async fn messages(
        &self,
        actor: &Actor,
        id: ChatId,
        range: MessageRange,
    ) -> DomainResult<MessagePage> {
        self.get(actor, id).await?;
        self.stores.messages.page(actor.user_id, id, range).await
    }

    /// Creates the chat of a new chat draft on its first send, so empty chats never exist.
    pub async fn create(&self, actor: &Actor, input: NewChat) -> DomainResult<Chat> {
        let now = self.clock.now();
        let personas = self.stores.personas.as_ref();
        let persona = with_persona(personas, actor.user_id, input.persona_id, now).await?;
        self.check_model(actor, input.model_id).await?;
        self.check_servers(actor, &input.tool_overrides).await?;
        let tags = input.tags.as_deref().map(Tags::parse).transpose()?;
        let chat = Chat::create(actor.user_id, persona.id(), now)
            .with_model(input.model_id)
            .with_instructions(&input.instructions)
            .with_reasoning(input.reasoning)
            .with_builtin_tools(input.builtin_tools)
            .with_tool_overrides(input.tool_overrides)
            .with_voice_replies(input.voice_replies)
            .with_tags(tags);
        self.stores.chats.insert(&chat).await?;
        Ok(chat)
    }

    /// The main thread of an assistant with privileges, made when it is first opened.
    pub async fn main(&self, actor: &Actor, id: PersonaId) -> DomainResult<Chat> {
        let now = self.clock.now();
        let personas = self.stores.personas.as_ref();
        let persona = with_persona(personas, actor.user_id, Some(id), now).await?;
        if !persona.privileged() {
            return Err(DomainError::business_rule(
                "Only an assistant with privileges has a main thread.",
                "NO_MAIN_THREAD",
            ));
        }
        let main = Chat::main(&persona, now);
        if let Some(chat) = self.stores.chats.get(actor.user_id, main.id()).await? {
            return Ok(chat);
        }
        self.stores.chats.insert_main(&main).await?;
        self.get(actor, main.id()).await
    }

    /// Forks the chat: a new chat with its settings and a copy of its messages, files, and tool
    /// history up to and including `last` (all of them without it). A fork of a main thread starts a
    /// thread about one subject, so it takes only the turn that ends there, and the model that
    /// answers the main one. An answer still streaming is left out, and calls that wait for approval
    /// are skipped in the copy.
    pub async fn fork(
        &self,
        actor: &Actor,
        id: ChatId,
        last: Option<MessageId>,
    ) -> DomainResult<Chat> {
        let fork = self.forking(actor, id, last).await?;
        self.store_fork(fork).await
    }

    /// Starts the thread that the answer ending with `last` in the main thread `id` asked for
    /// (`start_thread`), with that answer and its question. They stay in the main thread too, so
    /// deleting the new one undoes it. `None` when the answer asked for none.
    pub async fn start_thread(
        &self,
        actor: &Actor,
        id: ChatId,
        last: MessageId,
    ) -> DomainResult<Option<Chat>> {
        let mut fork = self.forking(actor, id, Some(last)).await?;
        let Some(name) = started(&fork.messages) else {
            return Ok(None);
        };
        fork.chat = fork.chat.with_title(&name)?;
        self.store_fork(fork).await.map(Some)
    }

    async fn store_fork(&self, fork: ChatFork) -> DomainResult<Chat> {
        let quota = self.max_storage_mb * MEBIBYTE;
        if !self.stores.chats.insert_fork(&fork, quota).await? {
            return Err(storage_full(self.max_storage_mb));
        }
        Ok(fork.chat)
    }

    async fn forking(
        &self,
        actor: &Actor,
        id: ChatId,
        last: Option<MessageId>,
    ) -> DomainResult<ChatFork> {
        let user = actor.user_id;
        let source = self.get(actor, id).await?;
        let (history, files) = try_join(
            self.stores.messages.history(user, id),
            self.stores.files.list(user, FileOwner::Chat(id)),
        )
        .await?;
        let history = forked_history(settled(history), last).ok_or_else(|| {
            DomainError::not_found(
                "Message",
                last.map(|message| message.to_string()).unwrap_or_default(),
            )
        })?;
        let history = match source.is_main() {
            true => last_turn(history),
            false => history,
        };
        if history.is_empty() {
            return Err(DomainError::validation(
                "This chat has no messages to fork yet.",
            ));
        }
        let answer = history
            .iter()
            .rev()
            .find_map(|message| message.context_hash());
        let context = match answer {
            Some(hash) => self.stores.contexts.get(user, id, hash).await?,
            None => None,
        };
        let owned: Vec<FileId> = files.iter().map(StoredFile::id).collect();
        let now = self.clock.now();
        let chat = self
            .answered_by(actor, source)
            .await?
            .forked(now)
            .titled_by(&history[0].text_content());
        Ok(ChatFork::new(chat, &history, context, &owned, now))
    }

    /// The summary that stands in for the chat's earlier messages, if it has one.
    pub async fn summary(&self, actor: &Actor, id: ChatId) -> DomainResult<Option<HistorySummary>> {
        self.get(actor, id).await?;
        self.stores.summaries.get(actor.user_id, id).await
    }

    /// Deletes the summary: the next turns send the messages it covered again, as many as fit.
    /// Deleting one that is not there is fine.
    pub async fn delete_summary(&self, actor: &Actor, id: ChatId) -> DomainResult<()> {
        self.get(actor, id).await?;
        self.stores.summaries.delete(actor.user_id, id).await?;
        Ok(())
    }

    /// Renames or changes the chat's settings. It does not count as a change for the
    /// unread dot or the recent list.
    pub async fn update(
        &self,
        actor: &Actor,
        id: ChatId,
        changes: ChatUpdate,
    ) -> DomainResult<Chat> {
        let mut chat = self.get(actor, id).await?;
        let kept = ChatUpdate {
            voice_replies: changes.voice_replies,
            ..ChatUpdate::default()
        };
        if chat.is_main() && changes != kept {
            return Err(DomainError::business_rule(
                "The main thread uses the assistant's settings. Change them there.",
                "MAIN_THREAD",
            ));
        }
        // Checked before anything changes, so a refused update leaves the chat as it was.
        let tags = changes
            .tags
            .as_ref()
            .map(|tags| tags.as_deref().map(Tags::parse).transpose())
            .transpose()?;
        if let Some(title) = &changes.title {
            chat = chat.with_title(title)?;
        }
        if let Some(model) = changes.model_id {
            self.check_model(actor, model).await?;
            chat = chat.with_model(model);
        }
        if let Some(instructions) = &changes.instructions {
            chat = chat.with_instructions(instructions);
        }
        if let Some(reasoning) = changes.reasoning {
            chat = chat.with_reasoning(reasoning);
        }
        if let Some(tools) = changes.builtin_tools {
            chat = chat.with_builtin_tools(tools);
        }
        if let Some(overrides) = changes.tool_overrides {
            self.check_servers(actor, &overrides).await?;
            chat = chat.with_tool_overrides(overrides);
        }
        if let Some(pinned) = changes.pinned {
            chat = chat.with_pinned(pinned);
        }
        if let Some(voice_replies) = changes.voice_replies {
            chat = chat.with_voice_replies(voice_replies);
        }
        if let Some(tags) = tags {
            chat = chat.with_tags(tags);
        }
        self.stores.chats.update(&chat).await?;
        Ok(chat)
    }

    /// Closes a thread: its approvals end, and it leaves the lists of open ones. What it holds is
    /// written into notes afterwards (`CompactionTrigger::Close`).
    pub async fn close(&self, actor: &Actor, id: ChatId) -> DomainResult<()> {
        let chat = self.get(actor, id).await?;
        if chat.is_main() {
            return Err(DomainError::business_rule(
                "The main thread never closes. Clear it instead.",
                "MAIN_THREAD",
            ));
        }
        let now = self.clock.now();
        let closes = self.stores.chats.close(actor.user_id, id, now).await?;
        if !closes && chat.closed_at().is_none() {
            return Err(DomainError::business_rule(
                "This thread is still answering, or waits for your approval.",
                "CHAT_BUSY",
            ));
        }
        Ok(())
    }

    /// Closes the thread `id` when the answer ending with `last` asked for it (`close_thread`),
    /// and says whether it did.
    pub async fn close_asked(
        &self,
        actor: &Actor,
        id: ChatId,
        last: MessageId,
    ) -> DomainResult<bool> {
        let range = MessageRange {
            before: None,
            from: Some(last),
        };
        let turn = self.stores.messages.page(actor.user_id, id, range).await?;
        // Something the user wrote meanwhile keeps it open.
        let questions = turn.items.iter().filter(|item| item.role() == Role::User);
        if questions.count() != 1 || !closed(&turn.items) {
            return Ok(false);
        }
        let now = self.clock.now();
        self.stores.chats.close(actor.user_id, id, now).await
    }

    /// Opens a closed thread again. Its notes from closing go, because its messages are there.
    pub async fn reopen(&self, actor: &Actor, id: ChatId) -> DomainResult<Chat> {
        let chat = self.get(actor, id).await?;
        if chat.closed_at().is_none() {
            return Ok(chat);
        }
        let now = self.clock.now();
        self.stores.chats.reopen(actor.user_id, id, now).await?;
        self.get(actor, id).await
    }

    /// Deletes the chat with its messages and attachments. A main thread is there again, empty,
    /// when it is next opened. The API handler cancels a live run
    /// of the chat first.
    pub async fn delete(&self, actor: &Actor, id: ChatId) -> DomainResult<()> {
        if self.stores.chats.delete(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(not_found(id))
        }
    }

    /// The user opened the chat: it is no longer unread.
    pub async fn mark_read(&self, actor: &Actor, id: ChatId) -> DomainResult<()> {
        self.get(actor, id).await?;
        self.stores
            .chats
            .mark_read(actor.user_id, id, self.clock.now())
            .await
    }

    /// Chat titles and message text matching `text`.
    pub async fn search(
        &self,
        actor: &Actor,
        text: &str,
        limit: u32,
    ) -> DomainResult<Vec<SearchHit>> {
        let text = text.trim();
        if text.is_empty() {
            return Err(DomainError::validation("Enter text to search for.").with_field("q"));
        }
        if text.chars().count() > SEARCH_MAX_CHARS {
            return Err(DomainError::validation(format!(
                "Search text must be at most {SEARCH_MAX_CHARS} characters."
            ))
            .with_field("q"));
        }
        self.stores
            .messages
            .search(actor.user_id, text, limit.clamp(1, SEARCH_LIMIT_MAX))
            .await
    }

    /// Save instructions to persona: appends the chat's instructions to its persona's (after a
    /// blank line) and clears them on the chat.
    pub async fn save_instructions(&self, actor: &Actor, id: ChatId) -> DomainResult<Persona> {
        let chat = self.get(actor, id).await?;
        if chat.instructions().is_empty() {
            return Err(
                DomainError::validation("This chat has no instructions to save.")
                    .with_field("instructions"),
            );
        }
        let persona = self
            .stores
            .personas
            .get(actor.user_id, chat.persona_id())
            .await?
            .ok_or_else(|| {
                DomainError::not_found("Assistant or agent", chat.persona_id().to_string())
            })?;
        let combined = if persona.instructions().is_empty() {
            chat.instructions().to_owned()
        } else {
            format!("{}\n\n{}", persona.instructions(), chat.instructions())
        };
        let persona = persona
            .with_instructions(&combined)
            .touched(self.clock.now());
        self.stores.personas.update(&persona).await?;
        // The instructions alone, and only those saved: other settings stay.
        self.stores
            .chats
            .clear_instructions(actor.user_id, id, chat.instructions())
            .await?;
        Ok(persona)
    }

    /// At startup, before serving: messages that were streaming when the server stopped become
    /// errors ("Interrupted by a server restart."). Messages awaiting approval stay valid.
    pub async fn recover(&self) -> DomainResult<u64> {
        self.stores.messages.recover(self.clock.now()).await
    }

    async fn check_persona(&self, actor: &Actor, persona: PersonaId) -> DomainResult<()> {
        self.stores
            .personas
            .get(actor.user_id, persona)
            .await?
            .map(|_| ())
            .ok_or_else(|| DomainError::not_found("Assistant or agent", persona.to_string()))
    }

    async fn check_schedule(&self, actor: &Actor, schedule: ScheduleId) -> DomainResult<()> {
        self.stores
            .schedules
            .get(actor.user_id, schedule)
            .await?
            .map(|_| ())
            .ok_or_else(|| DomainError::not_found("Schedule", schedule.to_string()))
    }

    async fn check_model(&self, actor: &Actor, model: Option<ModelId>) -> DomainResult<()> {
        let Some(id) = model else {
            return Ok(());
        };
        self.stores
            .models
            .get(actor.user_id, id)
            .await?
            .map(|_| ())
            .ok_or_else(|| DomainError::not_found("Model", id.to_string()))
    }

    async fn check_servers(&self, actor: &Actor, overrides: &[ServerOverride]) -> DomainResult<()> {
        if overrides.is_empty() {
            return Ok(());
        }
        let owned = self.stores.servers.list(actor.user_id).await?;
        match overrides
            .iter()
            .find(|row| !owned.iter().any(|server| server.id() == row.server_id))
        {
            Some(row) => Err(DomainError::not_found(
                "Tool server",
                row.server_id.to_string(),
            )),
            None => Ok(()),
        }
    }
}

fn not_found(id: ChatId) -> DomainError {
    DomainError::not_found("Chat", id.to_string())
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use chrono::Duration;

    use super::*;
    use crate::domains::chat::details::{AnswerDetails, Source};
    use crate::domains::chat::message::{
        INTERRUPTED, Message, MessageParts, MessageStatus, Part, Role,
    };
    use crate::domains::chat::ports::{ChatCursor, MessageRepository};
    use crate::domains::chat::service::fixture::{self, chat, fixture, model, pause, send, server};
    use crate::domains::chat::turn::TurnInput;
    use crate::domains::conversation::CompactionTrigger;
    use crate::domains::persona::{NewPersona, PersonaUpdate};
    use crate::domains::schedule::{NewSchedule, SchedulePrompt, ScheduleQuery};
    use crate::shared::ids::ProviderId;
    use crate::testing::actor;

    /// The chat's newest messages.
    async fn messages(f: &fixture::Fixture, caller: &Actor, id: ChatId) -> Vec<Message> {
        let newest = MessageRange::default();
        f.chats.messages(caller, id, newest).await.unwrap().items
    }

    fn is_not_found(error: &DomainError, entity: &str) -> bool {
        matches!(error, DomainError::EntityNotFound { entity_name, .. } if entity_name == entity)
    }

    async fn persona(f: &fixture::Fixture, caller: &Actor, name: &str) -> Persona {
        let input = NewPersona {
            name: name.to_owned(),
            ..NewPersona::default()
        };
        f.personas.create(caller, input).await.unwrap()
    }

    #[tokio::test]
    async fn creates_a_chat_from_the_draft() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let persona = persona(&f, &caller, "Work").await;
        let server = server(&f, &caller).await;
        let input = NewChat {
            persona_id: Some(persona.id()),
            model_id: Some(model),
            instructions: " Be brief. ".to_owned(),
            reasoning: Some(ReasoningLevel::Low),
            builtin_tools: Some(vec![BuiltinTool::Schedules]),
            tool_overrides: vec![ServerOverride {
                server_id: server,
                enabled: true,
            }],
            voice_replies: true,
            tags: Some(vec![" restricted ".to_owned()]),
        };
        let chat = f.chats.create(&caller, input).await.unwrap();
        assert_eq!(chat.title(), "", "titled by the first message");
        assert_eq!(chat.persona_id(), persona.id());
        assert_eq!(chat.model_id(), Some(model));
        assert_eq!(chat.instructions(), "Be brief.");
        assert_eq!(chat.builtin_tools(), Some(&[BuiltinTool::Schedules][..]));
        assert!(chat.voice_replies());
        assert_eq!(
            chat.tags().map(Tags::as_slice),
            Some(["restricted".to_owned()].as_slice())
        );
        assert!(!chat.unread());
        assert_eq!(f.chats.get(&caller, chat.id()).await.unwrap(), chat);
    }

    #[tokio::test]
    async fn forks_the_conversation_up_to_a_message_with_its_own_files() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let png = Bytes::from_static(b"\x89PNG\r\n\x1a\n....");
        let image = f
            .files
            .upload(&caller, FileOwner::Chat(chat.id()), "shot.png", png.clone())
            .await
            .unwrap();
        let first = TurnInput::Send {
            text: "What is this?".to_owned(),
            file_ids: vec![image.id()],
            edit_from: None,
        };
        f.chats.prepare(&caller, chat.id(), first).await.unwrap();
        f.clock.advance(Duration::minutes(1));
        f.chats
            .prepare(&caller, chat.id(), send("And now?"))
            .await
            .unwrap();
        let history = messages(&f, &caller, chat.id()).await;
        let source = Source {
            reference: "1a2b3c4d:1".to_owned(),
            file_id: image.id(),
            name: "shot.png".to_owned(),
            part: 1,
            page: None,
            heading: None,
            scanned: false,
        };
        let answer = Message::restore(MessageParts {
            id: MessageId::generate(),
            role: Role::Assistant,
            parts: Vec::new(),
            details: Some(AnswerDetails {
                sources: vec![source],
                ..AnswerDetails::default()
            }),
            created_at: history[1].created_at() + Duration::minutes(1),
            ..history[1].to_parts()
        });
        f.store.append(caller.user_id, &answer).await.unwrap();
        let whole = f.chats.fork(&caller, chat.id(), None).await.unwrap();
        let whole = messages(&f, &caller, whole.id()).await;
        let sources = &whole[2].details().unwrap().sources;
        assert_eq!(Some(sources[0].file_id), whole[0].files().next());

        let fork = f
            .chats
            .fork(&caller, chat.id(), Some(history[0].id()))
            .await
            .unwrap();
        assert_eq!(fork.title(), "What is this? (fork)");
        assert_eq!(fork.model_id(), chat.model_id());
        assert_eq!(fork.forked_from_id(), Some(chat.id()));
        assert!(!fork.unread());
        let copied = messages(&f, &caller, fork.id()).await;
        assert_eq!(copied.len(), 1, "up to the chosen message");
        assert_eq!(copied[0].text_content(), "What is this?");
        assert_ne!(copied[0].id(), history[0].id());
        let copy = copied[0].files().next().unwrap();
        assert_ne!(copy, image.id());

        f.chats.delete(&caller, chat.id()).await.unwrap();
        assert_eq!(f.files.content(&caller, copy).await.unwrap().1, png);
        let fork = f.chats.get(&caller, fork.id()).await.unwrap();
        assert_eq!(fork.forked_from_id(), None);
    }

    #[tokio::test]
    async fn a_privileged_assistant_has_one_main_thread_with_its_settings() {
        let f = fixture();
        let caller = actor();
        let usual = model(&f, &caller).await;
        let home = f.personas.list(&caller).await.unwrap().remove(0);
        let main = f.chats.main(&caller, home.id()).await.unwrap();
        assert!(main.is_main());
        assert_eq!(f.chats.main(&caller, home.id()).await.unwrap(), main);

        let helper = persona(&f, &caller, "Work").await;
        let refused = f.chats.main(&caller, helper.id()).await.unwrap_err();
        assert_eq!(refused.code(), "NO_MAIN_THREAD");
        let foreign = f.chats.main(&actor(), home.id()).await.unwrap_err();
        assert!(is_not_found(&foreign, "Assistant or agent"));

        let pin = ChatUpdate {
            pinned: Some(true),
            ..ChatUpdate::default()
        };
        let refused = f.chats.update(&caller, main.id(), pin).await.unwrap_err();
        assert_eq!(refused.code(), "MAIN_THREAD");
        let speak = ChatUpdate {
            voice_replies: Some(true),
            ..ChatUpdate::default()
        };
        let main = f.chats.update(&caller, main.id(), speak).await.unwrap();
        assert!(main.voice_replies());

        let renamed = PersonaUpdate {
            name: Some("Luna".to_owned()),
            ..PersonaUpdate::default()
        };
        f.personas
            .update(&caller, home.id(), renamed)
            .await
            .unwrap();
        let main = f.chats.get(&caller, main.id()).await.unwrap();
        assert_eq!(main.title(), "Luna");

        for text in ["Good morning", "Plan a trip to Lisbon"] {
            f.chats
                .prepare(&caller, main.id(), send(text))
                .await
                .unwrap();
        }
        let thread = f.chats.fork(&caller, main.id(), None).await.unwrap();
        assert_eq!(thread.title(), "Plan a trip to Lisbon");
        assert_eq!(thread.forked_from_id(), Some(main.id()));
        assert_eq!(thread.model_id(), Some(usual), "the one that answered");
        let copied = messages(&f, &caller, thread.id()).await;
        assert_eq!(copied.len(), 1, "only the last question");
        let threads = ChatQuery {
            persona: Some(home.id()),
            main: Some(false),
            ..ChatQuery::default()
        };
        let page = f.chats.list(&caller, threads).await.unwrap();
        assert_eq!(page.items.len(), 1);

        f.chats.delete(&caller, main.id()).await.unwrap();
        let cleared = f.chats.main(&caller, home.id()).await.unwrap();
        assert_eq!(cleared.id(), main.id());
        assert!(messages(&f, &caller, main.id()).await.is_empty());
    }

    #[tokio::test]
    async fn a_thread_closes_and_whoever_goes_on_in_it_opens_it() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let input = NewChat {
            model_id: Some(model),
            ..NewChat::default()
        };
        let chat = f.chats.create(&caller, input).await.unwrap().id();
        let is_closed = async || {
            let chat = f.chats.get(&caller, chat).await.unwrap();
            chat.closed_at().is_some()
        };
        let turn = f.chats.prepare(&caller, chat, send("Hi")).await.unwrap();
        let question = turn.last_message().expect("a question").id();
        let asked = f.chats.close_asked(&caller, chat, question).await.unwrap();
        assert!(!asked && !is_closed().await, "no answer asked for it");

        let foreign = f.chats.close(&actor(), chat).await.unwrap_err();
        assert!(is_not_found(&foreign, "Chat"));
        for _ in 0..2 {
            f.chats.close(&caller, chat).await.unwrap();
            assert!(is_closed().await);
        }
        let everything = f
            .chats
            .compaction(&caller, chat, CompactionTrigger::Close)
            .await
            .unwrap();
        assert!(everything.is_some(), "the only question too");
        f.chats.reopen(&caller, chat).await.unwrap();
        assert!(!is_closed().await);
        f.chats.close(&caller, chat).await.unwrap();
        f.chats.prepare(&caller, chat, send("More")).await.unwrap();
        assert!(!is_closed().await);

        let home = f.personas.list(&caller).await.unwrap().remove(0);
        let main = f.chats.main(&caller, home.id()).await.unwrap();
        let refused = f.chats.close(&caller, main.id()).await.unwrap_err();
        assert_eq!(refused.code(), "MAIN_THREAD");
    }

    #[tokio::test]
    async fn a_long_chat_is_read_in_parts_that_start_with_a_question() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let input = NewChat {
            model_id: Some(model),
            ..NewChat::default()
        };
        let chat = f.chats.create(&caller, input).await.unwrap();
        let (provider, now) = (ProviderId::new(uuid::Uuid::now_v7()), f.clock.now());
        for turn in 0..45 {
            let text = Part::Text {
                text: turn.to_string(),
            };
            let question = Message::user(caller.user_id, chat.id(), vec![text], now);
            let answer = Message::assistant(caller.user_id, chat.id(), model, provider, now);
            for message in [question, answer] {
                f.store.append(caller.user_id, &message).await.unwrap();
            }
        }
        let read = async |range| f.chats.messages(&caller, chat.id(), range).await.unwrap();
        let first = |page: &MessagePage| page.items[0].text_content();

        let newest = read(MessageRange::default()).await;
        assert_eq!((newest.items.len(), newest.earlier), (40, true));
        assert_eq!(first(&newest), "25");
        let before = Some(newest.items[0].id());
        let middle = read(MessageRange { before, from: None }).await;
        assert_eq!((middle.items.len(), middle.earlier), (40, true));
        assert_eq!(first(&middle), "5");
        let answer = Some(middle.items[21].id());
        let from = read(MessageRange {
            before,
            from: answer,
        })
        .await;
        assert_eq!((from.items.len(), from.earlier), (20, true));
        assert_eq!(first(&from), "15", "the question of the answer named");
        let before = Some(middle.items[0].id());
        let oldest = read(MessageRange { before, from: None }).await;
        assert_eq!((oldest.items.len(), oldest.earlier), (10, false));

        let gone = Some(MessageId::generate());
        let from_gone = read(MessageRange {
            before: None,
            from: gone,
        })
        .await;
        assert_eq!(from_gone, newest);
        let before_gone = read(MessageRange {
            before: gone,
            from: None,
        })
        .await;
        assert_eq!((before_gone.items.len(), before_gone.earlier), (0, false));
    }

    #[tokio::test]
    async fn a_fork_never_copies_a_pending_call_or_a_streaming_answer() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.chats
            .prepare(&caller, chat.id(), send("Search"))
            .await
            .unwrap();
        let paused = pause(&f, &caller, &chat).await;
        let fork = f.chats.fork(&caller, chat.id(), None).await.unwrap();
        let copied = messages(&f, &caller, fork.id()).await;
        assert_eq!(copied.len(), 3);
        assert_eq!(copied[1].status(), MessageStatus::Complete);
        assert_eq!(copied[1].pending_calls().count(), 0);
        assert_eq!(copied[2].role(), Role::Tool);
        assert_eq!(copied[2].parts().len(), paused.calls().count());
        let source = messages(&f, &caller, chat.id()).await;
        assert_eq!(source[1].status(), MessageStatus::AwaitingApproval);

        let live = Message::restore(MessageParts {
            status: MessageStatus::Streaming,
            parts: Vec::new(),
            ..paused.to_parts()
        });
        MessageRepository::update(f.store.as_ref(), caller.user_id, &live)
            .await
            .unwrap();
        let fork = f.chats.fork(&caller, chat.id(), None).await.unwrap();
        let copied = messages(&f, &caller, fork.id()).await;
        assert_eq!(copied.len(), 1, "only the finished messages");
    }

    #[tokio::test]
    async fn refuses_a_fork_of_another_user_an_unknown_message_or_a_full_storage() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let error = f.chats.fork(&caller, chat.id(), None).await.unwrap_err();
        assert_eq!(error.to_string(), "This chat has no messages to fork yet.");
        let image = f
            .files
            .upload(
                &caller,
                FileOwner::Chat(chat.id()),
                "shot.png",
                Bytes::from_static(b"\x89PNG\r\n\x1a\n...."),
            )
            .await
            .unwrap();
        let input = TurnInput::Send {
            text: String::new(),
            file_ids: vec![image.id()],
            edit_from: None,
        };
        f.chats.prepare(&caller, chat.id(), input).await.unwrap();
        let error = f.chats.fork(&actor(), chat.id(), None).await.unwrap_err();
        assert!(is_not_found(&error, "Chat"));
        let unknown = Some(MessageId::generate());
        let error = f.chats.fork(&caller, chat.id(), unknown).await.unwrap_err();
        assert!(is_not_found(&error, "Message"));
        let full = f.chats.clone().with_limits(FileLimits {
            max_storage_mb: 0,
            ..FileLimits::default()
        });
        let error = full.fork(&caller, chat.id(), None).await.unwrap_err();
        assert_eq!(error.code(), "STORAGE_FULL");
    }

    #[tokio::test]
    async fn rejects_other_users_references() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let model = model(&f, &alice).await;
        let persona = persona(&f, &alice, "Work").await;
        let server = server(&f, &alice).await;
        let cases = [
            (
                NewChat {
                    model_id: Some(model),
                    ..NewChat::default()
                },
                "Model",
            ),
            (
                NewChat {
                    persona_id: Some(persona.id()),
                    ..NewChat::default()
                },
                "Assistant or agent",
            ),
            (
                NewChat {
                    tool_overrides: vec![ServerOverride {
                        server_id: server,
                        enabled: true,
                    }],
                    ..NewChat::default()
                },
                "Tool server",
            ),
        ];
        for (input, entity) in cases {
            let error = f.chats.create(&bob, input).await.unwrap_err();
            assert!(is_not_found(&error, entity), "{error}");
        }
    }

    #[tokio::test]
    async fn settings_changes_do_not_mark_the_chat_unread() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.clock.advance(Duration::minutes(5));
        let changes = ChatUpdate {
            title: Some("Trip".to_owned()),
            model_id: Some(None),
            instructions: Some("Plan it.".to_owned()),
            reasoning: Some(Some(ReasoningLevel::High)),
            builtin_tools: Some(Some(vec![BuiltinTool::Schedules])),
            tool_overrides: Some(Vec::new()),
            pinned: Some(true),
            voice_replies: Some(true),
            tags: Some(Some(vec!["restricted".to_owned()])),
        };
        let updated = f.chats.update(&caller, chat.id(), changes).await.unwrap();
        assert_eq!(updated.title(), "Trip");
        assert_eq!(updated.model_id(), None);
        assert!(updated.pinned());
        let stored = f.chats.get(&caller, chat.id()).await.unwrap();
        assert_eq!(stored.updated_at(), chat.updated_at());
        assert!(!stored.unread());
        let error = f
            .chats
            .update(
                &caller,
                chat.id(),
                ChatUpdate {
                    title: Some(" ".to_owned()),
                    ..ChatUpdate::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Title is required.");
    }

    #[tokio::test]
    async fn sets_checks_and_clears_chat_tags() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        assert_eq!(chat.tags(), None);
        let update = |tags: Option<Vec<&str>>| ChatUpdate {
            tags: Some(tags.map(|tags| tags.into_iter().map(str::to_owned).collect())),
            ..ChatUpdate::default()
        };
        let tagged = f
            .chats
            .update(
                &caller,
                chat.id(),
                update(Some(vec!["restricted", "team:a", "restricted"])),
            )
            .await
            .unwrap();
        assert_eq!(
            tagged.tags().map(Tags::as_slice),
            Some(["restricted".to_owned(), "team:a".to_owned()].as_slice())
        );
        let stored = f.chats.get(&caller, chat.id()).await.unwrap();
        assert_eq!(stored.tags(), tagged.tags());

        let none = f
            .chats
            .update(&caller, chat.id(), update(Some(Vec::new())))
            .await
            .unwrap();
        assert_eq!(none.tags(), Some(&Tags::default()), "[] sends none");

        let error = f
            .chats
            .update(&caller, chat.id(), update(Some(vec!["a,b"])))
            .await
            .unwrap_err();
        assert!(
            matches!(error, DomainError::Validation { field: Some(ref field), .. } if field == "tags")
        );
        let kept = f.chats.get(&caller, chat.id()).await.unwrap();
        assert_eq!(
            kept.tags(),
            Some(&Tags::default()),
            "a refused update changes nothing"
        );

        let unknown = f
            .chats
            .update(&caller, ChatId::generate(), update(Some(vec!["a,b"])))
            .await
            .unwrap_err();
        assert!(
            matches!(unknown, DomainError::EntityNotFound { .. }),
            "an unknown chat is not found before its tags are checked: {unknown:?}"
        );
        let inherited = f
            .chats
            .update(&caller, chat.id(), update(None))
            .await
            .unwrap();
        assert_eq!(inherited.tags(), None);
    }

    #[tokio::test]
    async fn lists_recent_first_with_filters_flags_and_cursor() {
        let f = fixture();
        let caller = actor();
        let first = chat(&f, &caller).await;
        f.clock.advance(Duration::minutes(1));
        let persona = persona(&f, &caller, "Work").await;
        let second = f
            .chats
            .create(
                &caller,
                NewChat {
                    persona_id: Some(persona.id()),
                    model_id: first.model_id(),
                    ..NewChat::default()
                },
            )
            .await
            .unwrap();
        f.clock.advance(Duration::minutes(1));
        let third = f
            .chats
            .create(
                &caller,
                NewChat {
                    model_id: first.model_id(),
                    ..NewChat::default()
                },
            )
            .await
            .unwrap();
        f.clock.advance(Duration::minutes(1));
        pause(&f, &caller, &second).await;
        f.clock.advance(Duration::minutes(1));
        f.chats
            .prepare(&caller, first.id(), send("Hello"))
            .await
            .unwrap();

        let page = f.chats.list(&caller, ChatQuery::default()).await.unwrap();
        let ids: Vec<ChatId> = page.items.iter().map(|row| row.chat.id()).collect();
        assert_eq!(
            ids,
            [first.id(), second.id(), third.id()],
            "most recent first"
        );
        assert!(page.next.is_none());
        assert!(
            page.items[0].unread,
            "the new message counts until it is read"
        );
        assert!(page.items[1].awaiting_approval);
        assert!(!page.items[2].unread);
        assert!(!page.items[0].awaiting_approval);

        let first_page = f
            .chats
            .list(
                &caller,
                ChatQuery {
                    limit: 2,
                    ..ChatQuery::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(first_page.items.len(), 2);
        let cursor = first_page.next.expect("more chats follow");
        assert_eq!(
            cursor,
            ChatCursor {
                updated_at: first_page.items[1].chat.updated_at(),
                id: second.id(),
            }
        );
        let rest = f
            .chats
            .list(
                &caller,
                ChatQuery {
                    limit: 2,
                    cursor: Some(cursor),
                    ..ChatQuery::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(rest.items.len(), 1);
        assert_eq!(rest.items[0].chat.id(), third.id());

        let in_persona = ChatQuery {
            persona: Some(persona.id()),
            ..ChatQuery::default()
        };
        let page = f.chats.list(&caller, in_persona).await.unwrap();
        assert_eq!(page.items.len(), 1);
        let error = f.chats.list(&actor(), in_persona).await.unwrap_err();
        assert!(is_not_found(&error, "Assistant or agent"));

        f.chats.mark_read(&caller, first.id()).await.unwrap();
        let page = f.chats.list(&caller, ChatQuery::default()).await.unwrap();
        assert!(!page.items[0].unread);
    }

    #[tokio::test]
    async fn separates_schedule_runs_from_recent_chats() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let input = NewSchedule {
            name: "Digest".to_owned(),
            cron: "0 9 * * *".to_owned(),
            timezone: "UTC".to_owned(),
            prompt: "News?".to_owned(),
            model_id: chat.model_id(),
            ..NewSchedule::default()
        };
        let schedule = f.schedules.create(&caller, input).await.unwrap();
        let firing = f.schedules.run_now(&caller, schedule.id()).await.unwrap();
        let run = f
            .chats
            .prepare_scheduled(firing)
            .await
            .unwrap()
            .ready()
            .expect("the run starts")
            .chat;

        let scheduled = ChatQuery {
            scheduled: Some(true),
            ..ChatQuery::default()
        };
        let page = f.chats.list(&caller, scheduled).await.unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].chat.id(), run.id());
        assert!(page.items[0].unread, "an unopened run is unread");
        let recent = ChatQuery {
            scheduled: Some(false),
            ..ChatQuery::default()
        };
        let page = f.chats.list(&caller, recent).await.unwrap();
        assert_eq!(page.items[0].chat.id(), chat.id());
        let runs = ChatQuery {
            schedule: Some(schedule.id()),
            ..ChatQuery::default()
        };
        assert_eq!(f.chats.list(&caller, runs).await.unwrap().items.len(), 1);
        assert!(f.chats.list(&actor(), runs).await.is_err());

        f.schedules.delete(&caller, schedule.id()).await.unwrap();
        let kept = f.chats.get(&caller, run.id()).await.unwrap();
        assert_eq!(kept.schedule_id(), None, "the run's chat stays");
    }

    #[tokio::test]
    async fn hides_other_users_chats() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let chat = chat(&f, &alice).await;
        let errors = [
            f.chats.get(&bob, chat.id()).await.unwrap_err(),
            f.chats
                .messages(&bob, chat.id(), MessageRange::default())
                .await
                .unwrap_err(),
            f.chats
                .update(&bob, chat.id(), ChatUpdate::default())
                .await
                .unwrap_err(),
            f.chats.mark_read(&bob, chat.id()).await.unwrap_err(),
            f.chats
                .prepare(&bob, chat.id(), send("Hi"))
                .await
                .unwrap_err(),
            f.chats
                .save_instructions(&bob, chat.id())
                .await
                .unwrap_err(),
            f.chats.delete(&bob, chat.id()).await.unwrap_err(),
        ];
        for error in errors {
            assert!(is_not_found(&error, "Chat"), "{error}");
        }
        assert!(
            f.chats
                .list(&bob, ChatQuery::default())
                .await
                .unwrap()
                .items
                .is_empty()
        );
        assert!(f.chats.get(&alice, chat.id()).await.is_ok());
    }

    #[tokio::test]
    async fn deleting_a_chat_removes_messages_and_attachments() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let file = f
            .files
            .upload(
                &caller,
                FileOwner::Chat(chat.id()),
                "notes.txt",
                Bytes::from_static(b"hello"),
            )
            .await
            .unwrap();
        f.chats
            .prepare(&caller, chat.id(), send("Hi"))
            .await
            .unwrap();
        let origin = chat.origin();
        let input = SchedulePrompt {
            name: "Digest".to_owned(),
            cron: "0 9 * * *".to_owned(),
            timezone: "UTC".to_owned(),
            prompt: "News?".to_owned(),
        };
        let schedule = f
            .schedules
            .schedule_prompt(&caller, &origin, input)
            .await
            .unwrap();

        f.chats.delete(&caller, chat.id()).await.unwrap();
        assert!(f.chats.get(&caller, chat.id()).await.is_err());
        assert!(
            f.store
                .history(caller.user_id, chat.id())
                .await
                .unwrap()
                .is_empty()
        );
        assert!(f.files.get(&caller, file.id()).await.is_err());
        let kept = f.schedules.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(kept.source_chat_id(), None, "ON DELETE SET NULL");
        let listed = f
            .schedules
            .list(&caller, ScheduleQuery::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
    }

    #[tokio::test]
    async fn searches_titles_and_messages() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        f.chats
            .prepare(&caller, chat.id(), send("Plan a trip to Lisbon"))
            .await
            .unwrap();
        let hits = f.chats.search(&caller, "  lisbon ", 10).await.unwrap();
        assert_eq!(hits.len(), 2, "the title and the message");
        assert_eq!(hits[0].message_id, None);
        assert_eq!(hits[0].chat_title, "Plan a trip to Lisbon");
        assert!(hits[1].message_id.is_some());
        assert!(
            f.chats
                .search(&actor(), "lisbon", 10)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(f.chats.search(&caller, "lisbon", 1).await.unwrap().len(), 1);
        let error = f.chats.search(&caller, "  ", 10).await.unwrap_err();
        assert_eq!(error.to_string(), "Enter text to search for.");
        let error = f
            .chats
            .search(&caller, &"x".repeat(201), 10)
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Search text must be at most 200 characters."
        );
    }

    #[tokio::test]
    async fn saves_chat_instructions_to_the_persona() {
        let f = fixture();
        let caller = actor();
        let persona = persona(&f, &caller, "Work").await;
        let chat = f
            .chats
            .create(
                &caller,
                NewChat {
                    persona_id: Some(persona.id()),
                    instructions: "Cite sources.".to_owned(),
                    ..NewChat::default()
                },
            )
            .await
            .unwrap();
        let saved = f.chats.save_instructions(&caller, chat.id()).await.unwrap();
        assert_eq!(saved.instructions(), "Cite sources.");
        let chat = f
            .chats
            .update(
                &caller,
                chat.id(),
                ChatUpdate {
                    instructions: Some("Answer in French.".to_owned()),
                    ..ChatUpdate::default()
                },
            )
            .await
            .unwrap();
        let saved = f.chats.save_instructions(&caller, chat.id()).await.unwrap();
        assert_eq!(saved.instructions(), "Cite sources.\n\nAnswer in French.");
        assert_eq!(
            f.chats
                .get(&caller, chat.id())
                .await
                .unwrap()
                .instructions(),
            ""
        );
        let error = f
            .chats
            .save_instructions(&caller, chat.id())
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "This chat has no instructions to save.");
    }

    #[tokio::test]
    async fn recovers_streaming_messages_only() {
        let f = fixture();
        let caller = actor();
        let chat = chat(&f, &caller).await;
        let paused = pause(&f, &caller, &chat).await;
        let streaming = Message::assistant(
            caller.user_id,
            chat.id(),
            chat.model_id().unwrap(),
            ProviderId::of_key("other"),
            f.clock.now(),
        );
        let streaming = Message::restore(MessageParts {
            provider_id: None,
            parts: vec![Part::Text {
                text: "Half an ans".to_owned(),
            }],
            ..streaming.to_parts()
        });
        f.store.append(caller.user_id, &streaming).await.unwrap();
        assert_eq!(f.chats.recover().await.unwrap(), 1);
        let history = messages(&f, &caller, chat.id()).await;
        assert_eq!(history[0].id(), paused.id());
        assert_eq!(history[0].status(), MessageStatus::AwaitingApproval);
        assert_eq!(history[1].status(), MessageStatus::Error);
        assert_eq!(history[1].error(), Some(INTERRUPTED));
        assert_eq!(
            history[1].text_content(),
            "Half an ans",
            "partial text stays"
        );
        assert_eq!(f.chats.recover().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn deletes_follow_the_database_cascades() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let persona = persona(&f, &caller, "Work").await;
        let server = server(&f, &caller).await;
        let in_persona = f
            .chats
            .create(
                &caller,
                NewChat {
                    persona_id: Some(persona.id()),
                    model_id: Some(model),
                    tool_overrides: vec![ServerOverride {
                        server_id: server,
                        enabled: true,
                    }],
                    ..NewChat::default()
                },
            )
            .await
            .unwrap();
        let other = f
            .chats
            .create(
                &caller,
                NewChat {
                    model_id: Some(model),
                    tool_overrides: vec![ServerOverride {
                        server_id: server,
                        enabled: true,
                    }],
                    ..NewChat::default()
                },
            )
            .await
            .unwrap();
        f.chats
            .prepare(&caller, other.id(), send("Hi"))
            .await
            .unwrap();

        f.tools.delete(&caller, server).await.unwrap();
        let chat = f.chats.get(&caller, other.id()).await.unwrap();
        assert!(
            chat.tool_overrides().is_empty(),
            "chat_tool_servers cascade"
        );

        f.personas.delete(&caller, persona.id()).await.unwrap();
        assert!(f.chats.get(&caller, in_persona.id()).await.is_err());
        assert!(f.chats.get(&caller, other.id()).await.is_ok());
    }
}
