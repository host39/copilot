//! Schedule persistence port.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::domains::schedule::entities::{CreatedBy, RunRecord, RunStatus, Schedule};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ChatId, ProjectId, ScheduleId, UserId};

#[async_trait]
pub trait ScheduleRepository: Send + Sync {
    /// Oldest first.
    async fn list(&self, user: UserId, query: ScheduleQuery) -> DomainResult<Vec<Schedule>>;
    async fn get(&self, user: UserId, id: ScheduleId) -> DomainResult<Option<Schedule>>;
    async fn insert(&self, schedule: &Schedule) -> DomainResult<()>;
    /// Writes the user's settings only: name, prompt, instructions, model, reasoning, `on_ask`,
    /// `on_missed`, and `updated_at`. Never the rule or the columns the scheduler writes (`enabled`,
    /// `next_run_at`, `consecutive_failures`, `disabled_reason`, and the run columns), so an
    /// edit racing a claim or a run record cannot undo it.
    async fn update(&self, schedule: &Schedule) -> DomainResult<()>;
    /// Writes what `update` writes plus the rule, `enabled`, `next_run_at`,
    /// `consecutive_failures`, and `disabled_reason`, only while the stored `enabled`,
    /// `next_run_at`, and `consecutive_failures` still equal `read`'s (a claim or a run
    /// record since the read changes one of them): `UPDATE ... WHERE id = $id AND
    /// user_id = $user AND enabled = $read_enabled AND next_run_at IS NOT DISTINCT FROM
    /// $read_next AND consecutive_failures = $read_failures`. `false` when they changed, and
    /// nothing is written. The run columns belong to `advance` and `record`.
    async fn reschedule(&self, schedule: &Schedule, read: &Schedule) -> DomainResult<bool>;
    /// `false` when the user has no such schedule. Chats of its runs keep existing
    /// (`schedule_id` becomes null).
    async fn delete(&self, user: UserId, id: ScheduleId) -> DomainResult<bool>;
    async fn count_enabled(&self, user: UserId) -> DomainResult<u32>;
    /// System: enabled schedules with `next_run_at <= now`, at most `limit`, in turns: every
    /// owner's oldest due schedule before any owner's second (oldest due first within a turn),
    /// and the schedules of the owners in `busy` after all others. Schedules of the owners in
    /// `skip` (disabled accounts) are left out. Reads Copilot's tables only; the owners' accounts
    /// come from the `Accounts` port. Takes no lock; claim each one with
    /// [`ScheduleRepository::advance`].
    async fn due(
        &self,
        now: DateTime<Utc>,
        limit: u32,
        busy: &[UserId],
        skip: &[UserId],
    ) -> DomainResult<Vec<Schedule>>;
    /// System compare-and-set claim: writes what `Schedule::advanced` gives, only while the
    /// schedule is enabled and `next_run_at = expected`. `true` when this caller claimed it.
    async fn advance(
        &self,
        id: ScheduleId,
        expected: DateTime<Utc>,
        next: DateTime<Utc>,
        at: DateTime<Utc>,
        status: RunStatus,
    ) -> DomainResult<bool>;
    /// System: schedules whose last run started before `before` and still shows as running.
    async fn abandoned(&self, before: DateTime<Utc>) -> DomainResult<Vec<Schedule>>;
    /// System: stores how a run ended (see `RunRecord`): under a row lock, when
    /// `Schedule::takes` accepts it, writes what `Schedule::recorded` gives. A gone schedule
    /// records nothing.
    async fn record(&self, id: ScheduleId, outcome: &RunRecord) -> DomainResult<()>;
}

/// Which schedules to list; the filters combine.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScheduleQuery {
    /// Only schedules in this project.
    pub project: Option<ProjectId>,
    /// Only schedules created from this chat.
    pub source_chat: Option<ChatId>,
    pub created_by: Option<CreatedBy>,
}
