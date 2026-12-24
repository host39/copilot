//! Personal settings of a user.

use chrono::{DateTime, Utc};

use crate::shared::constants::{MESSAGE_TOKENS, MESSAGE_TOKENS_MAX, MESSAGE_TOKENS_MIN};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::UserId;
use crate::shared::text;

/// What the user turned on and off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Switches {
    /// Whether models read the user's memories.
    pub memories: bool,
    /// Whether models may propose memories.
    pub propose_memories: bool,
    /// Whether models may search the user's files and other chats.
    pub search: bool,
    /// Whether Copilot reads the text of the user's documents.
    pub documents: bool,
    /// Whether models may hand work to the user's specialists.
    pub specialists: bool,
    /// Whether installed plugins apply.
    pub plugins: bool,
    /// Whether models may read how fast, costly, and reliable the user's answers were.
    pub statistics: bool,
}

impl Default for Switches {
    /// A new user's: the switches that give models another tool are off, because a tool in
    /// every request costs tokens and confuses small models.
    fn default() -> Self {
        Self {
            memories: true,
            propose_memories: false,
            search: false,
            documents: false,
            specialists: false,
            plugins: true,
            statistics: false,
        }
    }
}

/// A user's personal settings (`user_settings`): the personal instructions that apply to every
/// chat of the user, how much of a chat a request carries, and the switches. Accounts and passwords are rsauth's.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserSettings {
    user_id: UserId,
    instructions: String,
    message_tokens: u32,
    switches: Switches,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl UserSettings {
    /// Settings of a user who never saved any: empty instructions, and the default switches.
    pub fn empty(user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            user_id,
            instructions: String::new(),
            message_tokens: MESSAGE_TOKENS,
            switches: Switches::default(),
            created_at: now,
            updated_at: now,
        }
    }

    /// A row read back from storage.
    pub fn restore(
        user_id: UserId,
        instructions: String,
        message_tokens: u32,
        switches: Switches,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    ) -> Self {
        Self {
            user_id,
            instructions,
            message_tokens,
            switches,
            created_at,
            updated_at,
        }
    }

    /// A copy with new instructions (trimmed).
    #[must_use]
    pub fn with_instructions(mut self, instructions: &str, now: DateTime<Utc>) -> Self {
        self.instructions = text::trimmed(instructions);
        self.updated_at = now;
        self
    }

    /// A copy that sends at most `tokens` of a chat's messages with a request.
    pub fn with_message_tokens(mut self, tokens: u32, now: DateTime<Utc>) -> DomainResult<Self> {
        if !(MESSAGE_TOKENS_MIN..=MESSAGE_TOKENS_MAX).contains(&tokens) {
            return Err(DomainError::validation(format!(
                "Choose {MESSAGE_TOKENS_MIN} to {MESSAGE_TOKENS_MAX} tokens."
            ))
            .with_field("messageTokens"));
        }
        self.message_tokens = tokens;
        self.updated_at = now;
        Ok(self)
    }

    #[must_use]
    pub fn with_switches(mut self, switches: Switches, now: DateTime<Utc>) -> Self {
        self.switches = switches;
        self.updated_at = now;
        self
    }

    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    pub fn instructions(&self) -> &str {
        &self.instructions
    }

    /// The most of a chat's messages that a request carries, in estimated tokens. Earlier ones are
    /// folded into the summary.
    pub fn message_tokens(&self) -> u32 {
        self.message_tokens
    }

    pub fn switches(&self) -> Switches {
        self.switches
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};
    use uuid::Uuid;

    use super::*;

    #[test]
    fn starts_empty_and_keeps_created_at_on_change() {
        let user = UserId::new(Uuid::now_v7());
        let created = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let later = created + Duration::hours(1);
        let settings = UserSettings::empty(user, created).with_instructions("  Be brief. ", later);
        assert_eq!(settings.instructions(), "Be brief.");
        assert_eq!(settings.created_at(), created);
        assert_eq!(settings.updated_at(), later);
        assert_eq!(settings.user_id(), user);
    }
}
