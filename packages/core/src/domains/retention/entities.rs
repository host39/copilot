//! The rules, and which threads they remove.

use chrono::{DateTime, Duration, Utc};

use crate::domains::file::MEBIBYTE;
use crate::domains::statistics::PastUsage;
use crate::shared::constants::{
    MESSAGE_DAYS, RETENTION_DAYS_MAX, RETENTION_DAYS_MIN, RETENTION_LIMIT_MB_MAX,
    RETENTION_LIMIT_MB_MIN, RETENTION_NOTICE_DAYS, RETENTION_RECENT_DAYS,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, MessageId, UserId};

/// What a user wants removed. `None` removes nothing. The default keeps everything.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RetentionRules {
    /// Messages this many days old that notes and a summary cover.
    pub message_days: Option<u32>,
    /// What all threads together may take, without their files, which stay.
    pub limit_mb: Option<u32>,
}

impl RetentionRules {
    /// Those of a user who never chose any.
    pub fn usual() -> Self {
        Self {
            message_days: Some(MESSAGE_DAYS),
            limit_mb: None,
        }
    }

    pub fn check(&self) -> DomainResult<()> {
        let days = RETENTION_DAYS_MIN..=RETENTION_DAYS_MAX;
        if self
            .message_days
            .is_some_and(|value| !days.contains(&value))
        {
            return Err(DomainError::validation(format!(
                "Enter {RETENTION_DAYS_MIN} to {RETENTION_DAYS_MAX} days."
            ))
            .with_field("messageDays"));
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
        stricter(self.message_days, before.message_days) || stricter(self.limit_mb, before.limit_mb)
    }
}

/// How much a run removed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Removed {
    pub chats: u32,
    /// Those of threads that stay.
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
    /// Of a user who never chose rules. The usual ones need no notice: they hold from the first
    /// message on.
    pub fn usual(user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            user_id,
            rules: RetentionRules::usual(),
            starts_at: Some(now),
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
    /// The size of all threads, without their files.
    pub used_bytes: u64,
}

/// A thread as the rules see it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredChat {
    pub id: ChatId,
    /// The main thread of its assistant.
    pub is_main: bool,
    /// When it last got a message or was opened.
    pub used_at: DateTime<Utc>,
    pub pinned: bool,
    /// An answer runs, or waits for the user's approval.
    pub is_open: bool,
    /// Its messages and what they were answered from.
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

/// What becomes of the messages that go: their files are the assistant's from now on, and their
/// numbers stay for Settings, Usage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leftovers {
    /// The files that only these messages name.
    pub files: Vec<FileId>,
    pub usage: PastUsage,
}

/// What is above the limit for the size.
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct Excess {
    /// These threads go, the ones unused for longest first.
    pub(super) threads: Vec<StoredChat>,
    /// Main threads stay, but lose their oldest messages while there still is too much, the one
    /// unused for longest first.
    pub(super) mains: Vec<StoredChat>,
    /// How much is too much without `threads`.
    pub(super) bytes: u64,
}

/// What `rules` say is too much of `chats`.
pub(super) fn excess(chats: Vec<StoredChat>, rules: &RetentionRules, now: DateTime<Utc>) -> Excess {
    let Some(limit) = rules.limit_mb else {
        return Excess::default();
    };
    let limit = u64::from(limit) * MEBIBYTE;
    let total: u64 = chats.iter().map(|chat| chat.bytes).sum();
    let mut excess = Excess {
        bytes: total.saturating_sub(limit),
        ..Excess::default()
    };
    let recent = recent(now);
    let mut chats: Vec<StoredChat> = chats.into_iter().filter(|chat| !chat.is_open).collect();
    chats.sort_by_key(|chat| chat.used_at);
    for chat in chats {
        if excess.bytes == 0 {
            break;
        }
        if chat.is_main {
            excess.mains.push(chat);
        } else if !chat.pinned && chat.used_at < recent {
            excess.bytes = excess.bytes.saturating_sub(chat.bytes);
            excess.threads.push(chat);
        }
    }
    if excess.bytes == 0 {
        excess.mains.clear();
    }
    excess
}

/// Whatever the limit for the size, what is newer stays.
pub(super) fn recent(now: DateTime<Utc>) -> DateTime<Utc> {
    now - Duration::days(RETENTION_RECENT_DAYS)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use uuid::Uuid;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
    }

    /// A thread of `megabytes` that was last used `days` ago.
    fn chat(days: i64, megabytes: u64) -> StoredChat {
        StoredChat {
            id: ChatId::generate(),
            is_main: false,
            used_at: now() - Duration::days(days),
            pinned: false,
            is_open: false,
            bytes: megabytes * MEBIBYTE,
        }
    }

    fn ids(chats: &[StoredChat]) -> Vec<ChatId> {
        chats.iter().map(|chat| chat.id).collect()
    }

    fn over(chats: &[StoredChat], rules: RetentionRules) -> Excess {
        excess(chats.to_vec(), &rules, now())
    }

    fn days(days: u32) -> RetentionRules {
        RetentionRules {
            message_days: Some(days),
            limit_mb: None,
        }
    }

    fn limit(megabytes: u32) -> RetentionRules {
        RetentionRules {
            message_days: None,
            limit_mb: Some(megabytes),
        }
    }

    #[test]
    fn nothing_is_too_much_without_a_limit() {
        let chats = [chat(5_000, 5_000), chat(1, 1)];
        assert_eq!(over(&chats, days(30)), Excess::default());
    }

    #[test]
    fn the_limit_removes_the_longest_unused_until_the_rest_fits() {
        let chats = [chat(10, 40), chat(30, 40), chat(20, 40)];
        let removed = |megabytes| ids(&over(&chats, limit(megabytes)).threads);
        assert_eq!(removed(80), [chats[1].id]);
        assert_eq!(removed(79), [chats[1].id, chats[2].id]);
        assert!(removed(120).is_empty());
    }

    #[test]
    fn the_limit_spares_what_is_pinned_open_or_recent() {
        let pinned = StoredChat {
            pinned: true,
            ..chat(400, 50)
        };
        let open = StoredChat {
            is_open: true,
            ..chat(400, 50)
        };
        let left = over(&[pinned, open, chat(6, 50)], limit(10));
        assert_eq!((left.threads.len(), left.mains.len()), (0, 0));
        assert_eq!(left.bytes, 140 * MEBIBYTE);
    }

    #[test]
    fn a_main_thread_is_asked_only_when_the_other_threads_are_not_enough() {
        let main = StoredChat {
            is_main: true,
            ..chat(0, 50)
        };
        let old = chat(30, 50);
        let chats = [main.clone(), old.clone()];
        let enough = over(&chats, limit(50));
        assert_eq!((ids(&enough.threads), enough.mains), (vec![old.id], vec![]));
        let more = over(&chats, limit(40));
        assert_eq!(ids(&more.threads), [old.id]);
        assert_eq!(ids(&more.mains), [main.id]);
        assert_eq!(more.bytes, 10 * MEBIBYTE);
    }

    #[test]
    fn stricter_rules_wait_a_week_and_looser_ones_do_not_start_it_again() {
        let user = UserId::new(Uuid::now_v7());
        let usual = Retention::usual(user, now());
        assert_eq!((usual.rules, usual.starts_at), (days(90), Some(now())));
        let first = usual.with_rules(days(60), now());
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
