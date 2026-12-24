//! Chats: a conversation with one model, with an assistant or an agent.

use chrono::{DateTime, Utc};

use crate::domains::persona::Persona;
use crate::domains::schedule::{Schedule, ToolOrigin};
use crate::domains::tool::{ServerOverride, ToolSelection};
use crate::shared::builtin_tool::BuiltinTool;
use crate::shared::constants::{NAME_MAX_CHARS, TITLE_MAX_CHARS};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, ModelId, PersonaId, ScheduleId, ToolServerId, UserId};
use crate::shared::reasoning::ReasoningLevel;
use crate::shared::tags::Tags;
use crate::shared::text;

/// What a fork's title adds to the original's.
const FORK_SUFFIX: &str = " (fork)";

/// A tool server's tool approved for the rest of a chat ("Approve for this chat"), by server id
/// and original name (`chat_tool_approvals`). An alias is not enough: after a tool list change it
/// can name another tool, and a server added again under the same slug reuses it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovedTool {
    pub server_id: ToolServerId,
    pub name: String,
}

/// A chat (`chats` plus its `chat_tool_servers` and `chat_tool_approvals` rows). It never loads
/// its messages.
///
/// `updated_at` moves with every message write, not with settings changes, so renaming or
/// pinning a chat neither reorders the list nor marks it unread.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chat {
    id: ChatId,
    user_id: UserId,
    persona_id: PersonaId,
    model_id: Option<ModelId>,
    schedule_id: Option<ScheduleId>,
    forked_from_id: Option<ChatId>,
    caller_chat_id: Option<ChatId>,
    title: String,
    instructions: String,
    reasoning: Option<ReasoningLevel>,
    builtin_tools: Option<Vec<BuiltinTool>>,
    approved_tools: Vec<ApprovedTool>,
    tool_overrides: Vec<ServerOverride>,
    /// LiteLLM tags; `None` uses the connection's defaults, and an empty list sends none.
    tags: Option<Tags>,
    pinned: bool,
    voice_replies: bool,
    last_read_at: Option<DateTime<Utc>>,
    closed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Every field of a stored chat, for [`Chat::restore`].
#[derive(Clone, Debug)]
pub struct ChatParts {
    pub id: ChatId,
    pub user_id: UserId,
    pub persona_id: PersonaId,
    pub model_id: Option<ModelId>,
    pub schedule_id: Option<ScheduleId>,
    pub forked_from_id: Option<ChatId>,
    pub caller_chat_id: Option<ChatId>,
    pub title: String,
    pub instructions: String,
    pub reasoning: Option<ReasoningLevel>,
    pub builtin_tools: Option<Vec<BuiltinTool>>,
    pub approved_tools: Vec<ApprovedTool>,
    pub tool_overrides: Vec<ServerOverride>,
    pub tags: Option<Tags>,
    pub pinned: bool,
    pub voice_replies: bool,
    pub last_read_at: Option<DateTime<Utc>>,
    /// Since when the thread is closed.
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Chat {
    /// A new, untitled chat with `persona`, read at `now` (the user is looking at it). The first
    /// user message gives it a title.
    pub fn create(user_id: UserId, persona_id: PersonaId, now: DateTime<Utc>) -> Self {
        Self {
            id: ChatId::generate(),
            user_id,
            persona_id,
            model_id: None,
            schedule_id: None,
            forked_from_id: None,
            caller_chat_id: None,
            title: String::new(),
            instructions: String::new(),
            reasoning: None,
            builtin_tools: None,
            approved_tools: Vec::new(),
            tool_overrides: Vec::new(),
            tags: None,
            pinned: false,
            voice_replies: false,
            last_read_at: Some(now),
            closed_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// The main thread of `persona`, which never ends. It has the persona's id, so there is one
    /// and every device of an encrypted account makes the same, and it is named after it.
    pub fn main(persona: &Persona, now: DateTime<Utc>) -> Self {
        Self {
            id: ChatId::new(persona.id().uuid()),
            title: persona.name().to_owned(),
            ..Self::create(persona.user_id(), persona.id(), now)
        }
    }

    /// The chat `id` of one run of `schedule`, titled `<schedule name> · <local date>`, unread.
    /// The scheduler picks the id before the run starts, so it can reserve the chat first.
    pub fn scheduled(id: ChatId, schedule: &Schedule, title: String, now: DateTime<Utc>) -> Self {
        Self {
            id,
            schedule_id: Some(schedule.id()),
            title,
            last_read_at: None,
            ..Self::create(schedule.user_id(), schedule.persona_id(), now)
        }
    }

    /// The new chat in which a specialist (`persona`) works on a task this chat gave it, unread.
    /// It takes nothing from this chat but the model, when the persona has none of its own.
    pub fn delegated(&self, persona: &Persona, task: &str, now: DateTime<Utc>) -> Self {
        Self {
            model_id: persona.default_model_id().or(self.model_id),
            caller_chat_id: Some(self.id),
            title: title(task),
            last_read_at: None,
            ..Self::create(self.user_id, persona.id(), now)
        }
    }

    /// A new chat with this chat's persona, model, and settings, titled "<title> (fork)", or by
    /// its first message when it leaves the main thread. Not
    /// kept: the pin, the schedule that created it (a fork is never one of its runs), and the
    /// tools approved for this chat, which the user approves again.
    pub fn forked(&self, now: DateTime<Utc>) -> Self {
        let kept = NAME_MAX_CHARS - FORK_SUFFIX.chars().count();
        let title = if self.title.is_empty() || self.is_main() {
            String::new()
        } else {
            let cut: String = self.title.chars().take(kept).collect();
            format!("{}{FORK_SUFFIX}", cut.trim_end())
        };
        Self {
            id: ChatId::generate(),
            schedule_id: None,
            forked_from_id: Some(self.id),
            caller_chat_id: None,
            title,
            approved_tools: Vec::new(),
            pinned: false,
            last_read_at: Some(now),
            closed_at: None,
            created_at: now,
            updated_at: now,
            ..self.clone()
        }
    }

    /// A row read back from storage.
    pub fn restore(parts: ChatParts) -> Self {
        Self {
            id: parts.id,
            user_id: parts.user_id,
            persona_id: parts.persona_id,
            model_id: parts.model_id,
            schedule_id: parts.schedule_id,
            forked_from_id: parts.forked_from_id,
            caller_chat_id: parts.caller_chat_id,
            title: parts.title,
            instructions: parts.instructions,
            reasoning: parts.reasoning,
            builtin_tools: parts.builtin_tools,
            approved_tools: parts.approved_tools,
            tool_overrides: parts.tool_overrides,
            tags: parts.tags,
            pinned: parts.pinned,
            voice_replies: parts.voice_replies,
            last_read_at: parts.last_read_at,
            closed_at: parts.closed_at,
            created_at: parts.created_at,
            updated_at: parts.updated_at,
        }
    }

    /// Every field, for building a changed copy with [`Chat::restore`].
    pub fn to_parts(&self) -> ChatParts {
        ChatParts {
            id: self.id,
            user_id: self.user_id,
            persona_id: self.persona_id,
            model_id: self.model_id,
            schedule_id: self.schedule_id,
            forked_from_id: self.forked_from_id,
            caller_chat_id: self.caller_chat_id,
            title: self.title.clone(),
            instructions: self.instructions.clone(),
            reasoning: self.reasoning,
            builtin_tools: self.builtin_tools.clone(),
            approved_tools: self.approved_tools.clone(),
            tool_overrides: self.tool_overrides.clone(),
            tags: self.tags.clone(),
            pinned: self.pinned,
            voice_replies: self.voice_replies,
            last_read_at: self.last_read_at,
            closed_at: self.closed_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    /// A rename.
    pub fn with_title(mut self, title: &str) -> DomainResult<Self> {
        self.title = text::name(title, "Title", "title", NAME_MAX_CHARS)?;
        Ok(self)
    }

    /// Titles an untitled chat after its first user message: whitespace collapsed, cut to
    /// `TITLE_MAX_CHARS`. A chat with a title keeps it.
    #[must_use]
    pub fn titled_by(mut self, text: &str) -> Self {
        if self.title.is_empty() {
            self.title = title(text);
        }
        self
    }

    /// Check that the model belongs to the owner first.
    #[must_use]
    pub fn with_model(mut self, model: Option<ModelId>) -> Self {
        self.model_id = model;
        self
    }

    /// Appended after the persona's instructions; trimmed.
    #[must_use]
    pub fn with_instructions(mut self, instructions: &str) -> Self {
        self.instructions = text::trimmed(instructions);
        self
    }

    /// Takes every tool away, those of `persona` too.
    #[must_use]
    pub fn without_tools(self, persona: &Persona) -> Self {
        let off = |server: &ToolServerId| ServerOverride {
            server_id: *server,
            enabled: false,
        };
        let overrides = persona.tool_server_ids().iter().map(off).collect();
        self.with_tool_overrides(overrides)
            .with_builtin_tools(Some(Vec::new()))
    }

    /// `None` inherits the persona, then the model default.
    #[must_use]
    pub fn with_reasoning(mut self, reasoning: Option<ReasoningLevel>) -> Self {
        self.reasoning = reasoning;
        self
    }

    /// `None` inherits the persona's built-in tools .
    #[must_use]
    pub fn with_builtin_tools(mut self, tools: Option<Vec<BuiltinTool>>) -> Self {
        self.builtin_tools = tools.map(BuiltinTool::normalize);
        self
    }

    /// One override per server; the last one given wins. Check that every server belongs to
    /// the owner first.
    #[must_use]
    pub fn with_tool_overrides(mut self, overrides: Vec<ServerOverride>) -> Self {
        let mut unique: Vec<ServerOverride> = Vec::with_capacity(overrides.len());
        for row in overrides {
            match unique
                .iter_mut()
                .find(|kept| kept.server_id == row.server_id)
            {
                Some(kept) => kept.enabled = row.enabled,
                None => unique.push(row),
            }
        }
        self.tool_overrides = unique;
        self
    }

    /// "Approve for this chat": later calls to this server's tool in this chat run without
    /// asking.
    #[must_use]
    pub fn approving(mut self, tool: ApprovedTool) -> Self {
        if !self.approved_tools.contains(&tool) {
            self.approved_tools.push(tool);
        }
        self
    }

    /// LiteLLM tags (checked with `Tags::parse`); `None` uses the connection's again.
    #[must_use]
    pub fn with_tags(mut self, tags: Option<Tags>) -> Self {
        self.tags = tags;
        self
    }

    #[must_use]
    pub fn with_pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// "Speak replies".
    #[must_use]
    pub fn with_voice_replies(mut self, voice_replies: bool) -> Self {
        self.voice_replies = voice_replies;
        self
    }

    /// The tool servers this chat selects beside the persona's.
    pub fn tool_selection(&self, persona: &Persona) -> ToolSelection {
        ToolSelection {
            persona: persona.tool_server_ids().to_vec(),
            overrides: self.tool_overrides.clone(),
        }
    }

    /// The chat's built-in tools, else the persona's.
    pub fn effective_builtin_tools(&self, persona: &Persona) -> Vec<BuiltinTool> {
        self.builtin_tools
            .clone()
            .unwrap_or_else(|| persona.builtin_tools().to_vec())
    }

    /// The chat's reasoning level, else the persona's; `None` is the model default.
    pub fn effective_reasoning(&self, persona: &Persona) -> Option<ReasoningLevel> {
        self.reasoning.or(persona.reasoning())
    }

    /// The LiteLLM tags this chat's answers send: its own, else `connection`'s defaults.
    pub fn effective_tags(&self, connection: &Tags) -> Tags {
        Tags::effective(self.tags.as_ref(), connection)
    }

    /// What the built-in schedule tools fill a new schedule from.
    pub fn origin(&self) -> ToolOrigin {
        ToolOrigin {
            chat_id: self.id,
            persona_id: self.persona_id,
            model_id: self.model_id,
        }
    }

    /// The main thread of its assistant ([`Chat::main`]). It keeps the assistant's settings, and
    /// it is cleared, not deleted.
    pub fn is_main(&self) -> bool {
        self.id.uuid() == self.persona_id.uuid()
    }

    /// Changed since the user last opened it.
    pub fn unread(&self) -> bool {
        self.last_read_at.is_none_or(|read| self.updated_at > read)
    }

    /// Since when the thread is closed: it is out of the lists of open ones until it is reopened.
    pub fn closed_at(&self) -> Option<DateTime<Utc>> {
        self.closed_at
    }

    pub fn id(&self) -> ChatId {
        self.id
    }

    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    pub fn persona_id(&self) -> PersonaId {
        self.persona_id
    }

    pub fn model_id(&self) -> Option<ModelId> {
        self.model_id
    }

    /// The schedule whose run created this chat.
    pub fn schedule_id(&self) -> Option<ScheduleId> {
        self.schedule_id
    }

    /// The chat this one was forked from, while it exists.
    pub fn forked_from_id(&self) -> Option<ChatId> {
        self.forked_from_id
    }

    /// The chat that gave a specialist this one's task, while it exists.
    pub fn caller_chat_id(&self) -> Option<ChatId> {
        self.caller_chat_id
    }

    /// Empty until the first user message.
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn instructions(&self) -> &str {
        &self.instructions
    }

    pub fn reasoning(&self) -> Option<ReasoningLevel> {
        self.reasoning
    }

    pub fn builtin_tools(&self) -> Option<&[BuiltinTool]> {
        self.builtin_tools.as_deref()
    }

    /// `None` uses the connection's tags.
    pub fn tags(&self) -> Option<&Tags> {
        self.tags.as_ref()
    }

    pub fn approved_tools(&self) -> &[ApprovedTool] {
        &self.approved_tools
    }

    pub fn tool_overrides(&self) -> &[ServerOverride] {
        &self.tool_overrides
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    pub fn voice_replies(&self) -> bool {
        self.voice_replies
    }

    pub fn last_read_at(&self) -> Option<DateTime<Utc>> {
        self.last_read_at
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }
}

/// A chat title from the first user message.
fn title(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = collapsed.chars().take(TITLE_MAX_CHARS).collect();
    cut.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};
    use uuid::Uuid;

    use super::*;
    use crate::domains::schedule::CronRule;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()
    }

    fn chat() -> Chat {
        let user = UserId::new(Uuid::now_v7());
        Chat::create(user, PersonaId::first(user), now())
    }

    fn persona(user: UserId) -> Persona {
        Persona::create(user, "Work", now()).unwrap()
    }

    #[test]
    fn titles_by_the_first_user_message_only() {
        let long = format!("Plan   my\nweek {}", "x".repeat(100));
        let chat = chat().titled_by(&long);
        assert_eq!(chat.title().chars().count(), TITLE_MAX_CHARS);
        assert!(chat.title().starts_with("Plan my week xxx"));
        assert_eq!(chat.clone().titled_by("Other").title(), chat.title());
        assert_eq!(super::title("  short  "), "short");
        assert_eq!(
            super::title(&format!("{} y", "a".repeat(59))),
            "a".repeat(59)
        );
    }

    #[test]
    fn a_main_thread_is_its_assistants_and_what_leaves_it_is_not() {
        let persona = persona(UserId::new(Uuid::now_v7()));
        let main = Chat::main(&persona, now());
        assert!(main.is_main());
        assert_eq!(main.title(), "Work");
        assert_eq!(main.id(), Chat::main(&persona, now()).id());
        let thread = main.forked(now());
        assert!(!thread.is_main());
        assert_eq!(thread.title(), "", "named by its first message");
        assert!(!chat().is_main());
    }

    #[test]
    fn renames_with_validation() {
        assert_eq!(chat().with_title(" Trip ").unwrap().title(), "Trip");
        assert_eq!(
            chat().with_title(" ").unwrap_err().to_string(),
            "Title is required."
        );
    }

    #[test]
    fn keeps_one_override_per_server() {
        let first = ToolServerId::generate();
        let second = ToolServerId::generate();
        let chat = chat().with_tool_overrides(vec![
            ServerOverride {
                server_id: first,
                enabled: true,
            },
            ServerOverride {
                server_id: second,
                enabled: true,
            },
            ServerOverride {
                server_id: first,
                enabled: false,
            },
        ]);
        assert_eq!(
            chat.tool_overrides(),
            [
                ServerOverride {
                    server_id: first,
                    enabled: false,
                },
                ServerOverride {
                    server_id: second,
                    enabled: true,
                },
            ]
        );
    }

    #[test]
    fn inherits_tools_and_reasoning_from_the_persona() {
        let chat = chat();
        let server = ToolServerId::generate();
        let persona = persona(chat.user_id())
            .with_builtin_tools(vec![BuiltinTool::Schedules])
            .with_tool_servers(vec![server])
            .with_reasoning(Some(ReasoningLevel::High));
        assert_eq!(
            chat.effective_builtin_tools(&persona),
            [BuiltinTool::Schedules]
        );
        assert_eq!(
            chat.effective_reasoning(&persona),
            Some(ReasoningLevel::High)
        );
        assert_eq!(chat.tool_selection(&persona).servers(), [server]);

        let chat = chat
            .with_builtin_tools(Some(Vec::new()))
            .with_reasoning(Some(ReasoningLevel::Off));
        assert!(
            chat.effective_builtin_tools(&persona).is_empty(),
            "chat wins"
        );
        assert_eq!(
            chat.effective_reasoning(&persona),
            Some(ReasoningLevel::Off)
        );
    }

    #[test]
    fn approves_each_tool_once() {
        let tool = ApprovedTool {
            server_id: ToolServerId::generate(),
            name: "search".to_owned(),
        };
        let chat = chat().approving(tool.clone()).approving(tool.clone());
        assert_eq!(chat.approved_tools(), [tool]);
    }

    #[test]
    fn new_chats_are_read_and_scheduled_runs_unread() {
        let chat = chat();
        assert!(!chat.unread());
        let changed = Chat::restore(ChatParts {
            updated_at: now() + Duration::seconds(1),
            ..chat.to_parts()
        });
        assert!(changed.unread());
        let id = ChatId::generate();
        let rule = CronRule::parse("0 9 * * *", "UTC", now()).unwrap();
        let (user, persona) = (chat.user_id(), chat.persona_id());
        let schedule = Schedule::create(user, persona, "Digest", rule, "News?", now()).unwrap();
        let run = Chat::scheduled(id, &schedule, "Digest · 2026-01-01".to_owned(), now());
        assert_eq!(run.persona_id(), persona);
        assert_eq!(run.id(), id, "the id the scheduler reserved");
        assert!(run.unread());
        assert_eq!(run.title(), "Digest · 2026-01-01");
    }

    #[test]
    fn tags_fall_back_to_the_connection_unless_the_chat_names_its_own() {
        let connection = Tags::parse(&["team".to_owned()]).unwrap();
        let chat = chat();
        assert_eq!(chat.tags(), None);
        assert_eq!(chat.effective_tags(&connection), connection);
        let restricted = Tags::parse(&["restricted".to_owned()]).unwrap();
        let chat = chat.with_tags(Some(restricted.clone()));
        assert_eq!(chat.effective_tags(&connection), restricted);
        let chat = chat.with_tags(Some(Tags::default()));
        assert!(chat.effective_tags(&connection).is_empty(), "[] sends none");
        let chat = chat.with_tags(None);
        assert_eq!(chat.effective_tags(&connection), connection);
    }

    #[test]
    fn exposes_the_origin_for_built_in_tools() {
        let model = ModelId::generate();
        let chat = chat().with_model(Some(model));
        let origin = chat.origin();
        assert_eq!(origin.chat_id, chat.id());
        assert_eq!(origin.model_id, Some(model));
        assert_eq!(origin.persona_id, chat.persona_id());
    }
}
