//! Retention use cases: the user's rules, and the daily run that applies them.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};

use crate::domains::access::Owners;
use crate::domains::chat::{Message, MessageRepository};
use crate::domains::retention::entities::{
    CoveredMessages, Removed, Retention, RetentionPreview, RetentionRules, plan,
};
use crate::domains::retention::ports::RetentionRepository;
use crate::domains::settings::SettingsRepository;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::constants::{
    FOLD_AFTER_DAYS, FOLD_CHATS_PER_RUN, RETENTION_RUN_HOURS, RETENTION_USERS_PER_TICK,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, FileId, UserId};

/// What a run removed from one user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cleaned {
    pub user_id: UserId,
    pub removed: Removed,
    /// The chats that are gone or lost messages.
    pub changed: Vec<ChatId>,
}

#[derive(Clone)]
pub struct RetentionService {
    store: Arc<dyn RetentionRepository>,
    messages: Arc<dyn MessageRepository>,
    settings: Arc<dyn SettingsRepository>,
    clock: Arc<dyn Clock>,
    owners: Owners,
}

impl RetentionService {
    pub fn new(
        store: Arc<dyn RetentionRepository>,
        messages: Arc<dyn MessageRepository>,
        settings: Arc<dyn SettingsRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            messages,
            settings,
            clock,
            owners: Owners::default(),
        }
    }

    /// Who may use what when a chat is folded for its owner.
    #[must_use]
    pub fn with_owners(mut self, owners: Owners) -> Self {
        self.owners = owners;
        self
    }

    /// System: the chats of `user` whose old messages have to be folded before a later run may
    /// remove them, and the user to do it as. A chat that is not used is folded by nothing else.
    pub async fn to_fold(
        &self,
        user: UserId,
        now: DateTime<Utc>,
    ) -> DomainResult<Option<(Actor, Vec<ChatId>)>> {
        let retention = self.store.get(user).await?;
        let removes = retention.is_some_and(|it| it.rules.message_days.is_some());
        if !removes || !self.summarizes(user).await? {
            return Ok(None);
        }
        if self.owners.active(&[user]).await?.is_empty() {
            return Ok(None);
        }
        let actor = Actor::new(user, self.owners.admin(user).await?);
        let before = now - Duration::days(FOLD_AFTER_DAYS);
        let chats = self
            .store
            .uncovered(user, before, FOLD_CHATS_PER_RUN)
            .await?;
        Ok(Some((actor, chats)))
    }

    async fn summarizes(&self, user: UserId) -> DomainResult<bool> {
        let settings = self.settings.get(user).await?;
        Ok(settings.is_none_or(|settings| settings.switches().summarize_chats))
    }

    pub async fn get(&self, actor: &Actor) -> DomainResult<Retention> {
        let stored = self.store.get(actor.user_id).await?;
        Ok(stored.unwrap_or_else(|| Retention::off(actor.user_id, self.clock.now())))
    }

    /// What `rules` would remove if they applied now.
    pub async fn preview(
        &self,
        actor: &Actor,
        rules: RetentionRules,
    ) -> DomainResult<RetentionPreview> {
        rules.check()?;
        let (user, now) = (actor.user_id, self.clock.now());
        let chats = self.store.chats(user).await?;
        let used_bytes = chats.iter().map(|chat| chat.bytes).sum();
        let gone: HashSet<ChatId> = plan(chats, &rules, now)
            .into_iter()
            .flatten()
            .map(|chat| chat.id)
            .collect();
        let covered = self.covered(user, &rules, now).await?;
        let messages = covered
            .iter()
            .filter(|covered| !gone.contains(&covered.chat_id))
            .map(|covered| covered.count)
            .sum();
        Ok(RetentionPreview {
            removed: Removed {
                chats: u32::try_from(gone.len()).unwrap_or(u32::MAX),
                messages,
            },
            used_bytes,
        })
    }

    /// Replaces the caller's rules. Stricter ones apply after a week.
    pub async fn set_rules(&self, actor: &Actor, rules: RetentionRules) -> DomainResult<Retention> {
        rules.check()?;
        let retention = self.get(actor).await?.with_rules(rules, self.clock.now());
        self.store.save_rules(&retention).await?;
        Ok(retention)
    }

    /// System: applies the rules of everybody whose last run is a day ago. One user's failure
    /// does not hold up the others; `failed` hears of it.
    pub async fn run_due(
        &self,
        now: DateTime<Utc>,
        failed: impl Fn(UserId, DomainError) + Send,
    ) -> DomainResult<Vec<Cleaned>> {
        let before = now - Duration::hours(RETENTION_RUN_HOURS);
        let due = self
            .store
            .due(now, before, RETENTION_USERS_PER_TICK)
            .await?;
        let mut all = Vec::new();
        for retention in due {
            let user = retention.user_id;
            match self.run(&retention, now).await {
                Ok(cleaned) => all.extend(cleaned),
                Err(error) => failed(user, error),
            }
        }
        Ok(all)
    }

    /// `None` when somebody else took the run.
    async fn run(
        &self,
        retention: &Retention,
        now: DateTime<Utc>,
    ) -> DomainResult<Option<Cleaned>> {
        if !self.store.claim(retention, now).await? {
            return Ok(None);
        }
        let user = retention.user_id;
        let mut cleaned = Cleaned {
            user_id: user,
            removed: Removed::default(),
            changed: Vec::new(),
        };
        let result = self.clean(&retention.rules, now, &mut cleaned).await;
        // Also after a failure: what is gone is gone.
        self.store.record(user, now, cleaned.removed).await?;
        result.map(|()| Some(cleaned))
    }

    /// Messages go first, so the limit counts what is left.
    async fn clean(
        &self,
        rules: &RetentionRules,
        now: DateTime<Utc>,
        cleaned: &mut Cleaned,
    ) -> DomainResult<()> {
        let user = cleaned.user_id;
        for covered in self.covered(user, rules, now).await? {
            let orphans = self.orphans(user, &covered).await?;
            let count = self.store.remove_covered(user, &covered, &orphans).await?;
            if count > 0 {
                cleaned.removed.messages += count;
                cleaned.changed.push(covered.chat_id);
            }
        }
        if rules.chat_days.is_none() && rules.limit_mb.is_none() {
            return Ok(());
        }
        let chats = self.store.chats(user).await?;
        for family in plan(chats, rules, now) {
            if self.store.remove_chats(user, &family).await? {
                cleaned.removed.chats += u32::try_from(family.len()).unwrap_or(u32::MAX);
                cleaned.changed.extend(family.iter().map(|chat| chat.id));
            }
        }
        Ok(())
    }

    /// Nothing while the user has summaries off: then the models read the messages themselves.
    async fn covered(
        &self,
        user: UserId,
        rules: &RetentionRules,
        now: DateTime<Utc>,
    ) -> DomainResult<Vec<CoveredMessages>> {
        let Some(days) = rules.message_days else {
            return Ok(Vec::new());
        };
        if !self.summarizes(user).await? {
            return Ok(Vec::new());
        }
        let before = now - Duration::days(days.into());
        self.store.covered(user, before).await
    }

    /// The files that only the messages that go name.
    async fn orphans(&self, user: UserId, covered: &CoveredMessages) -> DomainResult<Vec<FileId>> {
        let history = self.messages.history(user, covered.chat_id).await?;
        let is_first = |message: &Message| message.id() == covered.first_kept;
        let start = history.iter().position(is_first).unwrap_or_default();
        let (gone, kept) = history.split_at(start);
        let kept: HashSet<FileId> = kept.iter().flat_map(Message::named_files).collect();
        let gone = gone.iter().flat_map(Message::named_files);
        Ok(gone.filter(|file| !kept.contains(file)).collect())
    }
}
