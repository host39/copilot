//! Personas: the assistants and agents that chats are with, and who may ask whom.

use chrono::{DateTime, Utc};

use crate::shared::builtin_tool::BuiltinTool;
use crate::shared::constants::{NAME_MAX_CHARS, PERSONA_PURPOSE_MAX_CHARS};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ModelId, PersonaId, ToolServerId, UserId};
use crate::shared::reasoning::ReasoningLevel;
use crate::shared::text::{self, text_enum};

/// Longest icon, in characters. One emoji can be several code points (a family is seven).
const ICON_MAX_CHARS: usize = 10;

/// The name of the assistant every account starts with.
const FIRST_NAME: &str = "Copilot";

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PersonaKind {
    /// Looks after an area, and may have agents of its own.
    #[default]
    Assistant,
    /// Does one narrow job and asks nobody.
    Agent,
}

text_enum!(PersonaKind {
    Assistant => "assistant",
    Agent => "agent",
});

/// What a persona is, and who may ask it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Role {
    pub kind: PersonaKind,
    /// Talks to the user, may ask every assistant without privileges and every shared agent, and
    /// sets them up. Only the user gives it, and only to an assistant.
    pub privileged: bool,
    /// The assistant whose own agent this is; `None` for a shared agent and every assistant.
    pub parent_id: Option<PersonaId>,
    /// What it is for, which is how a model picks it.
    pub purpose: String,
}

impl Role {
    pub fn privileged() -> Self {
        Self {
            privileged: true,
            ..Self::default()
        }
    }

    /// The role with its purpose trimmed, when its parts fit together.
    pub(crate) fn checked(mut self) -> DomainResult<Self> {
        let error = |text: &str, field: &str| Err(DomainError::validation(text).with_field(field));
        if self.privileged && self.kind != PersonaKind::Assistant {
            return error("Only an assistant can be privileged.", "privileged");
        }
        if self.parent_id.is_some() && self.kind != PersonaKind::Agent {
            return error("Only an agent belongs to an assistant.", "parentId");
        }
        if !self.purpose.trim().is_empty() {
            self.purpose = text::name(
                &self.purpose,
                "Purpose",
                "purpose",
                PERSONA_PURPOSE_MAX_CHARS,
            )?;
        } else {
            self.purpose.clear();
        }
        Ok(self)
    }
}

/// A persona (`personas` plus its `persona_tool_servers` rows): name, icon, instructions (the
/// system prompt), default model, reasoning level, enabled tools. Every chat in the persona
/// inherits them at each turn. A prompt-only "agent" is a persona with no files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Persona {
    id: PersonaId,
    user_id: UserId,
    name: String,
    icon: String,
    instructions: String,
    default_model_id: Option<ModelId>,
    reasoning: Option<ReasoningLevel>,
    builtin_tools: Vec<BuiltinTool>,
    tool_server_ids: Vec<ToolServerId>,
    pinned: bool,
    role: Role,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Every field of a stored persona, for [`Persona::restore`].
#[derive(Clone, Debug)]
pub struct PersonaParts {
    pub id: PersonaId,
    pub user_id: UserId,
    pub name: String,
    pub icon: String,
    pub instructions: String,
    pub default_model_id: Option<ModelId>,
    pub reasoning: Option<ReasoningLevel>,
    pub builtin_tools: Vec<BuiltinTool>,
    pub tool_server_ids: Vec<ToolServerId>,
    pub pinned: bool,
    pub role: Role,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Persona {
    /// A new, unpinned persona with nothing but a name. Set the rest with the `with_*` methods.
    pub fn create(user_id: UserId, name: &str, now: DateTime<Utc>) -> DomainResult<Self> {
        Ok(Self {
            id: PersonaId::generate(),
            user_id,
            name: persona_name(name)?,
            icon: String::new(),
            instructions: String::new(),
            default_model_id: None,
            reasoning: None,
            builtin_tools: BuiltinTool::DEFAULT.to_vec(),
            tool_server_ids: Vec::new(),
            pinned: false,
            role: Role::default(),
            created_at: now,
            updated_at: now,
        })
    }

    /// The assistant every account starts with. Its id follows from the user's, so requests and
    /// devices that make it at the same time make the same one.
    pub fn first(user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            id: PersonaId::first(user_id),
            user_id,
            name: FIRST_NAME.to_owned(),
            icon: String::new(),
            instructions: String::new(),
            default_model_id: None,
            reasoning: None,
            builtin_tools: BuiltinTool::DEFAULT.to_vec(),
            tool_server_ids: Vec::new(),
            pinned: false,
            role: Role::privileged(),
            created_at: now,
            updated_at: now,
        }
    }

    /// A row read back from storage.
    pub fn restore(parts: PersonaParts) -> Self {
        Self {
            id: parts.id,
            user_id: parts.user_id,
            name: parts.name,
            icon: parts.icon,
            instructions: parts.instructions,
            default_model_id: parts.default_model_id,
            reasoning: parts.reasoning,
            builtin_tools: parts.builtin_tools,
            tool_server_ids: parts.tool_server_ids,
            pinned: parts.pinned,
            role: parts.role,
            created_at: parts.created_at,
            updated_at: parts.updated_at,
        }
    }

    pub fn with_name(mut self, name: &str) -> DomainResult<Self> {
        self.name = persona_name(name)?;
        Ok(self)
    }

    /// Empty, or one emoji.
    pub fn with_icon(mut self, icon: &str) -> DomainResult<Self> {
        self.icon = persona_icon(icon)?;
        Ok(self)
    }

    /// The persona's system prompt (trimmed).
    #[must_use]
    pub fn with_instructions(mut self, instructions: &str) -> Self {
        self.instructions = text::trimmed(instructions);
        self
    }

    /// Check that the model belongs to the owner before calling this.
    #[must_use]
    pub fn with_default_model(mut self, model: Option<ModelId>) -> Self {
        self.default_model_id = model;
        self
    }

    /// `None` uses the model default.
    #[must_use]
    pub fn with_reasoning(mut self, reasoning: Option<ReasoningLevel>) -> Self {
        self.reasoning = reasoning;
        self
    }

    #[must_use]
    pub fn with_builtin_tools(mut self, tools: Vec<BuiltinTool>) -> Self {
        self.builtin_tools = BuiltinTool::normalize(tools);
        self
    }

    /// Unique, in the given order. Check that every server belongs to the owner first.
    #[must_use]
    pub fn with_tool_servers(mut self, servers: Vec<ToolServerId>) -> Self {
        let mut unique = Vec::with_capacity(servers.len());
        for server in servers {
            if !unique.contains(&server) {
                unique.push(server);
            }
        }
        self.tool_server_ids = unique;
        self
    }

    #[must_use]
    pub fn with_pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Check that the role fits the user's other personas first.
    pub fn with_role(mut self, role: Role) -> DomainResult<Self> {
        self.role = role.checked()?;
        Ok(self)
    }

    #[must_use]
    pub fn touched(mut self, now: DateTime<Utc>) -> Self {
        self.updated_at = now;
        self
    }

    pub fn id(&self) -> PersonaId {
        self.id
    }

    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn icon(&self) -> &str {
        &self.icon
    }

    pub fn instructions(&self) -> &str {
        &self.instructions
    }

    pub fn default_model_id(&self) -> Option<ModelId> {
        self.default_model_id
    }

    pub fn reasoning(&self) -> Option<ReasoningLevel> {
        self.reasoning
    }

    pub fn builtin_tools(&self) -> &[BuiltinTool] {
        &self.builtin_tools
    }

    pub fn tool_server_ids(&self) -> &[ToolServerId] {
        &self.tool_server_ids
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    pub fn role(&self) -> &Role {
        &self.role
    }

    pub fn privileged(&self) -> bool {
        self.role.privileged
    }

    /// Whether a chat of `caller` may ask this one. A privileged assistant reaches every other
    /// assistant without privileges and the shared agents. An assistant without them reaches its
    /// own agents and the shared ones, so anything of another area goes through a privileged one.
    pub fn answers(&self, caller: &Self) -> bool {
        let shared = self.role.kind == PersonaKind::Agent && self.role.parent_id.is_none();
        match (caller.role.kind, caller.role.privileged) {
            (PersonaKind::Assistant, true) => {
                shared || (self.role.kind == PersonaKind::Assistant && !self.role.privileged)
            }
            (PersonaKind::Assistant, false) => shared || self.role.parent_id == Some(caller.id),
            (PersonaKind::Agent, _) => false,
        }
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }
}

fn persona_name(name: &str) -> DomainResult<String> {
    text::name(name, "Name", "name", NAME_MAX_CHARS)
}

/// An icon is empty or one emoji. Without a Unicode segmentation table this accepts a short run
/// of characters with no whitespace or control characters and at least one non-ASCII character,
/// which rejects plain words while allowing ZWJ sequences, flags, and keycaps.
fn persona_icon(icon: &str) -> DomainResult<String> {
    let icon = icon.trim();
    if icon.is_empty() {
        return Ok(String::new());
    }
    let valid = icon.chars().count() <= ICON_MAX_CHARS
        && !icon
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
        && !icon.is_ascii();
    if valid {
        Ok(icon.to_owned())
    } else {
        Err(DomainError::validation("Choose one emoji as the icon.").with_field("icon"))
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use uuid::Uuid;

    use super::*;

    fn persona() -> Persona {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        Persona::create(UserId::new(Uuid::now_v7()), "Work", now).unwrap()
    }

    #[test]
    fn starts_with_a_name_only() {
        let persona = persona();
        assert_eq!(persona.name(), "Work");
        assert_eq!(persona.icon(), "");
        assert_eq!(persona.instructions(), "");
        assert_eq!(persona.default_model_id(), None);
        assert_eq!(persona.builtin_tools(), [BuiltinTool::Files]);
        assert!(persona.tool_server_ids().is_empty());
        assert!(!persona.pinned());
    }

    #[test]
    fn accepts_one_emoji_as_the_icon() {
        for icon in ["📁", "👨‍👩‍👧‍👦", "🇩🇪", "1️⃣", " 🚀 ", ""] {
            assert!(persona().with_icon(icon).is_ok(), "{icon}");
        }
        assert_eq!(persona().with_icon(" 🚀 ").unwrap().icon(), "🚀");
    }

    #[test]
    fn rejects_words_and_long_icons() {
        for icon in ["ab", "x", "🚀 🚀", "🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀", "a\u{0007}é"]
        {
            let error = persona().with_icon(icon).unwrap_err();
            assert_eq!(error.to_string(), "Choose one emoji as the icon.", "{icon}");
        }
    }

    #[test]
    fn keeps_tool_servers_unique_in_order() {
        let first = ToolServerId::generate();
        let second = ToolServerId::generate();
        let persona = persona().with_tool_servers(vec![second, first, second]);
        assert_eq!(persona.tool_server_ids(), [second, first]);
    }

    #[test]
    fn trims_instructions() {
        let persona = persona().with_instructions("\n You review contracts.\n");
        assert_eq!(persona.instructions(), "You review contracts.");
    }

    #[test]
    fn an_area_never_reaches_another() {
        let user = UserId::new(Uuid::now_v7());
        let role = |kind, privileged, parent_id| {
            let role = Role {
                kind,
                privileged,
                parent_id,
                purpose: String::new(),
            };
            Persona::create(user, "Any", Utc::now())
                .and_then(|persona| persona.with_role(role))
                .unwrap()
        };
        let health = role(PersonaKind::Assistant, false, None);
        let money = role(PersonaKind::Assistant, false, None);
        let meals = role(PersonaKind::Agent, false, Some(health.id()));
        let research = role(PersonaKind::Agent, false, None);
        let luna = role(PersonaKind::Assistant, true, None);
        let first = Persona::first(user, Utc::now());
        let all = [&health, &money, &meals, &research, &luna];
        let reached = |caller: &Persona| all.map(|persona| persona.answers(caller));

        let privileged = [true, true, false, true, false];
        assert_eq!(reached(&first), privileged);
        assert_eq!(reached(&luna), privileged);
        assert_eq!(reached(&health), [false, false, true, true, false]);
        assert_eq!(reached(&money), [false, false, false, true, false]);
        assert_eq!(reached(&meals), [false; 5], "an agent asks nobody");
        assert_eq!(reached(&research), [false; 5]);
    }

    #[test]
    fn the_parts_of_a_role_fit_together() {
        let role = |kind, privileged, parent_id| Role {
            kind,
            privileged,
            parent_id,
            purpose: " Knows things ".to_owned(),
        };
        let parent = Some(PersonaId::generate());
        for misfit in [
            role(PersonaKind::Agent, true, None),
            role(PersonaKind::Assistant, false, parent),
            role(PersonaKind::Assistant, true, parent),
        ] {
            assert!(persona().with_role(misfit).is_err());
        }
        let agent = persona().with_role(role(PersonaKind::Agent, false, parent));
        assert_eq!(agent.unwrap().role().purpose, "Knows things");
        let blank = Role {
            purpose: " ".to_owned(),
            ..Role::default()
        };
        assert_eq!(persona().with_role(blank).unwrap().role().purpose, "");
    }
}
