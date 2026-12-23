//! The rules, and which chats they remove.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use crate::domains::file::MEBIBYTE;
use crate::shared::constants::{
    RETENTION_DAYS_MAX, RETENTION_DAYS_MIN, RETENTION_LIMIT_MB_MAX, RETENTION_LIMIT_MB_MIN,
    RETENTION_NOTICE_DAYS, RETENTION_RECENT_DAYS,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, MessageId, UserId};

/// What a user wants removed. `None` removes nothing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RetentionRules {
    /// Chats that were not used for this many days.
    pub chat_days: Option<u32>,
    /// Messages this many days old that a summary covers.
    pub message_days: Option<u32>,
    /// What all chats together may take, with their files.
    pub limit_mb: Option<u32>,
}

impl RetentionRules {
    pub fn check(&self) -> DomainResult<()> {
        let days = RETENTION_DAYS_MIN..=RETENTION_DAYS_MAX;
        for (field, value) in [
            ("chatDays", self.chat_days),
            ("messageDays", self.message_days),
        ] {
            if value.is_some_and(|value| !days.contains(&value)) {
                return Err(DomainError::validation(format!(
                    "Enter {RETENTION_DAYS_MIN} to {RETENTION_DAYS_MAX} days."
                ))
                .with_field(field));
            }
        }
        let limits = RETENTION_LIMIT_MB_MIN..=RETENTION_LIMIT_MB_MAX;
        if self.limit_mb.is_some_and(|value| !limits.contains(&value)) {
            return Err(DomainError::validation(format!(
                "Enter {RETENTION_LIMIT_MB_MIN} to {RETENTION_LIMIT_MB_MAX} MB."
            ))
            .with_field("limitMb"));
        }
        Ok(())
    }

    pub fn is_off(&self) -> bool {
        *self == Self::default()
    }

    /// Whether these remove something that `before` keeps.
    fn is_stricter_than(&self, before: &Self) -> bool {
        let stricter = |new: Option<u32>, old: Option<u32>| {
            new.is_some_and(|new| old.is_none_or(|old| new < old))
        };
        stricter(self.chat_days, before.chat_days)
            || stricter(self.message_days, before.message_days)
            || stricter(self.limit_mb, before.limit_mb)
    }
}

/// How much a run removed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Removed {
    pub chats: u32,
    /// Those of chats that stay.
    pub messages: u32,
}

/// A user's rules and their last run (`retention`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Retention {
    pub user_id: UserId,
    pub rules: RetentionRules,
    /// Nothing is removed before. `None` while every rule is off.
    pub starts_at: Option<DateTime<Utc>>,
    pub ran_at: Option<DateTime<Utc>>,
    /// By the last run.
    pub removed: Removed,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Retention {
    /// Of a user who never set a rule.
    pub fn off(user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            user_id,
            rules: RetentionRules::default(),
            starts_at: None,
            ran_at: None,
            removed: Removed::default(),
            created_at: now,
            updated_at: now,
        }
    }

    /// With new rules. Stricter ones start after a week, in which they can be taken back.
    #[must_use]
    pub fn with_rules(self, rules: RetentionRules, now: DateTime<Utc>) -> Self {
        let starts_at = if rules.is_off() {
            None
        } else if rules.is_stricter_than(&self.rules) {
            Some(now + Duration::days(RETENTION_NOTICE_DAYS))
        } else {
            self.starts_at
        };
        Self {
            rules,
            starts_at,
            updated_at: now,
            ..self
        }
    }
}

/// What the rules would remove now, and what there is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RetentionPreview {
    pub removed: Removed,
    /// The size of all chats.
    pub used_bytes: u64,
}

/// A chat as the rules see it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredChat {
    pub id: ChatId,
    /// The chat that gave a specialist this one's task.
    pub caller: Option<ChatId>,
    /// When it last got a message or was opened.
    pub used_at: DateTime<Utc>,
    pub pinned: bool,
    /// An answer runs, or waits for the user's approval.
    pub is_open: bool,
    /// Its messages, what they were answered from, and its files.
    pub bytes: u64,
}

/// The messages of a chat that its summary covers and that are old enough to go.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoveredMessages {
    pub chat_id: ChatId,
    /// The first message that stays: the last question the summary covers that is old enough.
    /// The summary needs the message it ends with, and a chat starts with a question.
    pub first_kept: MessageId,
    pub count: u32,
}

/// A chat with those that its agents and experts work in. They are used, kept, and removed
/// together.
#[derive(Default)]
struct Family {
    chats: Vec<StoredChat>,
    used_at: DateTime<Utc>,
    is_kept: bool,
    bytes: u64,
}

/// What the rules for whole chats remove of `chats`. Each entry goes completely or not at all.
pub(super) fn plan(
    chats: Vec<StoredChat>,
    rules: &RetentionRules,
    now: DateTime<Utc>,
) -> Vec<Vec<StoredChat>> {
    let before = |days: i64| now - Duration::days(days);
    let mut total: u64 = chats.iter().map(|chat| chat.bytes).sum();
    let mut families = families(chats);
    families.retain(|family| !family.is_kept);
    families.sort_by_key(|family| family.used_at);
    let is_unused = |family: &Family| {
        rules
            .chat_days
            .is_some_and(|days| family.used_at < before(days.into()))
    };
    let limit = rules.limit_mb.map(|limit| u64::from(limit) * MEBIBYTE);
    let recent = before(RETENTION_RECENT_DAYS);
    let mut removed = Vec::new();
    // The ones unused for longest come first, so the limit never spares a chat the days remove.
    for family in families {
        let is_over = limit.is_some_and(|limit| total > limit) && family.used_at < recent;
        if is_unused(&family) || is_over {
            total -= family.bytes;
            removed.push(family.chats);
        }
    }
    removed
}

fn families(chats: Vec<StoredChat>) -> Vec<Family> {
    let callers: HashMap<ChatId, Option<ChatId>> =
        chats.iter().map(|chat| (chat.id, chat.caller)).collect();
    // A caller that is gone leaves its specialist's chat on its own.
    let first = |chat: &StoredChat| {
        let caller = |id: &ChatId| {
            let caller = callers.get(id).copied().flatten()?;
            callers.contains_key(&caller).then_some(caller)
        };
        std::iter::successors(Some(chat.id), caller)
            .take(callers.len())
            .last()
            .unwrap_or(chat.id)
    };
    let mut families: HashMap<ChatId, Family> = HashMap::new();
    for chat in chats {
        let family = families.entry(first(&chat)).or_default();
        family.used_at = family.used_at.max(chat.used_at);
        family.is_kept |= chat.pinned || chat.is_open;
        family.bytes += chat.bytes;
        family.chats.push(chat);
    }
    families.into_values().collect()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use uuid::Uuid;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
    }

    /// A chat of `megabytes` that was last used `days` ago.
    fn chat(days: i64, megabytes: u64) -> StoredChat {
        StoredChat {
            id: ChatId::generate(),
            caller: None,
            used_at: now() - Duration::days(days),
            pinned: false,
            is_open: false,
            bytes: megabytes * MEBIBYTE,
        }
    }

    fn ids(chats: &[StoredChat]) -> Vec<ChatId> {
        chats.iter().map(|chat| chat.id).collect()
    }

    fn removed(chats: &[StoredChat], rules: RetentionRules) -> Vec<ChatId> {
        let plan = plan(chats.to_vec(), &rules, now());
        plan.iter().flat_map(|chats| ids(chats)).collect()
    }

    fn days(days: u32) -> RetentionRules {
        RetentionRules {
            chat_days: Some(days),
            ..RetentionRules::default()
        }
    }

    fn limit(megabytes: u32) -> RetentionRules {
        RetentionRules {
            limit_mb: Some(megabytes),
            ..RetentionRules::default()
        }
    }

    #[test]
    fn removes_nothing_without_a_rule() {
        let chats = [chat(5_000, 5_000), chat(1, 1)];
        assert!(removed(&chats, RetentionRules::default()).is_empty());
    }

    #[test]
    fn removes_unused_chats_but_not_pinned_or_open_ones() {
        let old = chat(31, 1);
        let pinned = StoredChat {
            pinned: true,
            ..chat(400, 1)
        };
        let open = StoredChat {
            is_open: true,
            ..chat(400, 1)
        };
        let chats = [chat(29, 1), old.clone(), pinned, open];
        assert_eq!(removed(&chats, days(30)), [old.id]);
    }

    #[test]
    fn a_specialists_chat_goes_and_stays_with_its_caller() {
        let caller = chat(1, 1);
        let task = StoredChat {
            caller: Some(caller.id),
            ..chat(400, 1)
        };
        let deeper = StoredChat {
            caller: Some(task.id),
            ..chat(400, 1)
        };
        let left_behind = StoredChat {
            caller: Some(ChatId::generate()),
            ..chat(400, 1)
        };
        let mut chats = [caller, task, deeper, left_behind.clone()];
        assert_eq!(removed(&chats, days(30)), [left_behind.id]);
        chats[0].used_at = now() - Duration::days(40);
        assert_eq!(removed(&chats, days(30)).len(), 4);
        chats[2].pinned = true;
        assert_eq!(removed(&chats, days(30)), [left_behind.id]);
    }

    #[test]
    fn the_limit_removes_the_longest_unused_until_the_rest_fits() {
        let chats = [chat(10, 40), chat(30, 40), chat(20, 40)];
        assert_eq!(removed(&chats, limit(80)), [chats[1].id]);
        assert_eq!(removed(&chats, limit(79)), [chats[1].id, chats[2].id]);
        assert!(removed(&chats, limit(120)).is_empty());
        let recent = [chat(6, 500), chat(0, 500)];
        assert!(
            removed(&recent, limit(10)).is_empty(),
            "chats of the last week stay"
        );
    }

    #[test]
    fn stricter_rules_wait_a_week_and_looser_ones_do_not_start_it_again() {
        let user = UserId::new(Uuid::now_v7());
        let first = Retention::off(user, now()).with_rules(days(60), now());
        let starts_at = now() + Duration::days(7);
        assert_eq!(first.starts_at, Some(starts_at));
        let later = now() + Duration::days(3);
        let looser = first.clone().with_rules(days(90), later);
        assert_eq!(looser.starts_at, Some(starts_at));
        let stricter = first.clone().with_rules(days(30), later);
        assert_eq!(stricter.starts_at, Some(later + Duration::days(7)));
        assert_eq!(
            first.with_rules(RetentionRules::default(), later).starts_at,
            None
        );
    }

    #[test]
    fn refuses_rules_out_of_range() {
        assert!(days(30).check().is_ok());
        assert!(days(29).check().is_err());
        assert!(days(3_651).check().is_err());
        assert!(limit(9).check().is_err());
        assert!(limit(10).check().is_ok());
    }
}
