//! Schedule use cases: settings with limits, previews, firing due schedules, run records, and the
//! built-in schedule tools.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};

use crate::domains::chat::Chat;
use crate::domains::persona::{PersonaRepository, with_persona};
use crate::domains::provider::ModelRepository;
use crate::domains::schedule::builtin::{SchedulePrompt, ToolOrigin};
use crate::domains::schedule::cron::CronRule;
use crate::domains::schedule::entities::{
    CreatedBy, OnAsk, OnMissed, RUN_INTERRUPTED, RunOutcome, RunRecord, RunStatus, Schedule,
};
use crate::domains::schedule::ports::{ScheduleQuery, ScheduleRepository};
use crate::domains::schedule::review::{REVIEW_PROMPT, Review};
use crate::ports::accounts::Accounts;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::constants::{MAX_SCHEDULES_PER_USER, SCHEDULED_RUN_ABANDONED_SECS};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ChatId, ModelId, PersonaId, ScheduleId, UserId};
use crate::shared::reasoning::ReasoningLevel;

/// Runs shown by a preview.
const PREVIEW_RUNS: usize = 3;
/// Tries of an update whose state write lost a race with the scheduler.
const UPDATE_TRIES: usize = 3;
/// Queries `fire_due` runs at most, each without the disabled owners the one before found.
const DUE_PASSES: usize = 4;
/// Missed runs that one tick notes.
const MISSED_BATCH: u32 = 100;

/// Input of [`ScheduleService::create`]. New schedules are enabled.
#[derive(Clone, Debug, Default)]
pub struct NewSchedule {
    pub name: String,
    pub cron: String,
    pub timezone: String,
    pub prompt: String,
    /// `None` for the oldest privileged assistant.
    pub persona_id: Option<PersonaId>,
    pub model_id: Option<ModelId>,
    pub reasoning: Option<ReasoningLevel>,
    pub on_ask: OnAsk,
    pub on_missed: OnMissed,
    /// Makes it a review, which brings its own prompt and instructions.
    pub review: Option<Review>,
}

/// Input of [`ScheduleService::update`]; `None` keeps a field. The persona
/// never changes.
#[derive(Clone, Debug, Default)]
pub struct ScheduleUpdate {
    pub name: Option<String>,
    pub cron: Option<String>,
    pub timezone: Option<String>,
    pub prompt: Option<String>,
    pub model_id: Option<ModelId>,
    pub reasoning: Option<Option<ReasoningLevel>>,
    pub on_ask: Option<OnAsk>,
    pub on_missed: Option<OnMissed>,
    /// Only for a schedule that is a review.
    pub review: Option<Review>,
    pub enabled: Option<bool>,
}

/// The sentence and the next runs of a rule, for the schedule form and the approval card.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchedulePreview {
    pub description: String,
    pub timezone: String,
    pub next_runs: Vec<DateTime<Utc>>,
}

/// A run to start: a claimed due schedule or a Run now, with its owner. The chat domain turns it
/// into a prepared turn (the new chat `chat_id`, titled `<schedule name> · <local date>`) and
/// the scheduler reports the end with [`ScheduleService::record`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Firing {
    pub schedule: Schedule,
    pub actor: Actor,
    /// When the run started (the claim, or the Run now request).
    pub at: DateTime<Utc>,
    /// The chat the run will create, known before it exists so the run can reserve it first.
    pub chat_id: ChatId,
}

#[derive(Clone)]
pub struct ScheduleService {
    schedules: Arc<dyn ScheduleRepository>,
    personas: Arc<dyn PersonaRepository>,
    models: Arc<dyn ModelRepository>,
    accounts: Arc<dyn Accounts>,
    clock: Arc<dyn Clock>,
}

impl ScheduleService {
    pub fn new(
        schedules: Arc<dyn ScheduleRepository>,
        personas: Arc<dyn PersonaRepository>,
        models: Arc<dyn ModelRepository>,
        accounts: Arc<dyn Accounts>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            schedules,
            personas,
            models,
            accounts,
            clock,
        }
    }

    pub async fn list(&self, actor: &Actor, query: ScheduleQuery) -> DomainResult<Vec<Schedule>> {
        if let Some(persona) = query.persona {
            self.check_persona(actor, persona).await?;
        }
        self.schedules.list(actor.user_id, query).await
    }

    pub async fn get(&self, actor: &Actor, id: ScheduleId) -> DomainResult<Schedule> {
        self.schedules
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| not_found(id))
    }

    /// Creates an enabled schedule after checking the rule (5 fields, time zone, minimum
    /// interval), the persona and model (the caller's; the model enabled and available), and the
    /// `MAX_SCHEDULES_PER_USER` limit.
    pub async fn create(&self, actor: &Actor, input: NewSchedule) -> DomainResult<Schedule> {
        self.add(actor, input, None).await
    }

    /// A new rule moves the next run. Turning a schedule on checks the limit and the model again
    /// and clears its failure count and pause reason. Settings alone never touch the columns the
    /// scheduler writes; a new rule or an on/off switch is written only if no claim, run record,
    /// or model pause changed the schedule since it was read, and is applied again to a fresh
    /// read otherwise.
    pub async fn update(
        &self,
        actor: &Actor,
        id: ScheduleId,
        changes: ScheduleUpdate,
    ) -> DomainResult<Schedule> {
        for _ in 0..UPDATE_TRIES {
            let read = self.get(actor, id).await?;
            let (schedule, rescheduled) = self.apply(actor, read.clone(), &changes).await?;
            if !rescheduled {
                self.schedules.update(&schedule).await?;
                return Ok(schedule);
            }
            if self.schedules.reschedule(&schedule, &read).await? {
                return Ok(schedule);
            }
        }
        Err(DomainError::business_rule(
            "This schedule is starting a run right now. Try again in a moment.",
            "SCHEDULE_BUSY",
        ))
    }

    /// `changes` applied to `schedule`, and whether they move its rule or switch it on or off.
    async fn apply(
        &self,
        actor: &Actor,
        mut schedule: Schedule,
        changes: &ScheduleUpdate,
    ) -> DomainResult<(Schedule, bool)> {
        let now = self.clock.now();
        let mut rescheduled = false;
        if schedule.review().is_some() {
            if changes.prompt.is_some() {
                return Err(DomainError::validation(
                    "The prompt of a review cannot be changed.",
                ));
            }
        } else if changes.review.is_some() {
            return Err(
                DomainError::validation("This schedule is not a review.").with_field("review")
            );
        }
        if let Some(name) = &changes.name {
            schedule = schedule.with_name(name)?;
        }
        if let Some(prompt) = &changes.prompt {
            schedule = schedule.with_prompt(prompt)?;
        }
        if changes.cron.is_some() || changes.timezone.is_some() {
            let cron = changes
                .cron
                .as_deref()
                .unwrap_or(schedule.rule().expression());
            let timezone = changes
                .timezone
                .as_deref()
                .unwrap_or(schedule.rule().timezone());
            let rule = CronRule::parse(cron, timezone, now)?;
            schedule = schedule.with_rule(rule, now);
            rescheduled = true;
        }
        if let Some(model) = changes.model_id {
            self.check_model(actor, Some(model)).await?;
            schedule = schedule.with_model(Some(model));
        }
        if let Some(reasoning) = changes.reasoning {
            schedule = schedule.with_reasoning(reasoning);
        }
        if let Some(on_ask) = changes.on_ask {
            schedule = schedule.with_on_ask(on_ask);
        }
        if let Some(on_missed) = changes.on_missed {
            schedule = schedule.with_on_missed(on_missed);
        }
        if let Some(review) = changes.review.clone() {
            schedule = schedule.reviewing(review.checked()?);
        }
        match changes.enabled {
            Some(true) if !schedule.enabled() => {
                self.check_model(actor, schedule.model_id()).await?;
                self.check_limit(actor).await?;
                schedule = schedule.enabled_at(now);
                rescheduled = true;
            }
            Some(false) if schedule.enabled() => {
                schedule = schedule.disabled(None);
                rescheduled = true;
            }
            _ => {}
        }
        Ok((schedule.touched(now), rescheduled))
    }

    /// The chats of its runs stay.
    pub async fn delete(&self, actor: &Actor, id: ScheduleId) -> DomainResult<()> {
        if self.schedules.delete(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(not_found(id))
        }
    }

    /// The rule in plain words and its next 3 runs, checked like a saved rule.
    pub fn preview(&self, cron: &str, timezone: &str) -> DomainResult<SchedulePreview> {
        let now = self.clock.now();
        let rule = CronRule::parse(cron, timezone, now)?;
        Ok(SchedulePreview {
            description: rule.describe(),
            timezone: rule.timezone().to_owned(),
            next_runs: rule.next_n(now, PREVIEW_RUNS),
        })
    }

    /// Claims up to `limit` due schedules (the free scheduled-run slots), taking turns between
    /// owners: each owner's oldest due schedule before any owner's second, and the owners in
    /// `busy` (who hold a scheduled-run slot already) only after everyone else, so one owner's
    /// schedules never keep another's waiting while a slot is free. Each claim is a
    /// compare-and-set of `next_run_at` from the value read to the rule's next fire after `now`,
    /// so fires missed while Copilot was not running collapse into one run, and of two schedulers
    /// only one claims a fire. Schedules of disabled users are never due. A claim that fails after
    /// others succeeded ends the round with those (logged as `core.schedules.claim.failed`), so a
    /// claimed fire is never dropped.
    pub async fn fire_due(
        &self,
        now: DateTime<Utc>,
        limit: u32,
        busy: &[UserId],
    ) -> DomainResult<Vec<Firing>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let due = self.claimable(now, limit, busy).await?;
        let mut firings = Vec::new();
        for (schedule, actor) in due {
            // `settle_past` notes it.
            if schedule.misses(now) {
                continue;
            }
            let (Some(expected), Some(next)) =
                (schedule.next_run_at(), schedule.rule().next_after(now))
            else {
                continue;
            };
            let claimed = match self
                .schedules
                .advance(schedule.id(), expected, next, now, RunStatus::Running)
                .await
            {
                Ok(claimed) => claimed,
                Err(error) if firings.is_empty() => return Err(error),
                Err(error) => {
                    // The fires claimed so far must still run: their next run already moved.
                    tracing::warn!(schedule_id = %schedule.id(), error = %error, "core.schedules.claim.failed");
                    break;
                }
            };
            if claimed {
                firings.push(Firing {
                    schedule: schedule.advanced(next, now, RunStatus::Running),
                    actor,
                    at: now,
                    chat_id: ChatId::generate(),
                });
            }
        }
        Ok(firings)
    }

    /// Notes the runs that were missed and shall not run late, and ends those that nobody recorded
    /// the end of, since whatever ran them is gone. Returns the schedules this changed.
    pub async fn settle_past(&self, now: DateTime<Utc>) -> DomainResult<Vec<Schedule>> {
        let mut settled = Vec::new();
        for (schedule, _) in self.claimable(now, MISSED_BATCH, &[]).await? {
            let (Some(due), Some(next)) = (schedule.next_run_at(), schedule.rule().next_after(now))
            else {
                continue;
            };
            let missed = RunStatus::Missed;
            if schedule.misses(now)
                && self
                    .schedules
                    .advance(schedule.id(), due, next, due, missed)
                    .await?
            {
                settled.push(schedule.advanced(next, due, missed));
            }
        }
        let before = now - TimeDelta::seconds(SCHEDULED_RUN_ABANDONED_SECS.cast_signed());
        for schedule in self.schedules.abandoned(before).await? {
            let Some(started_at) = schedule.last_run_at() else {
                continue;
            };
            let outcome = RunOutcome::Ended(RUN_INTERRUPTED.to_owned());
            let record = RunRecord::follow_up(outcome, started_at);
            self.schedules.record(schedule.id(), &record).await?;
            settled.push(schedule.recorded(&record));
        }
        Ok(settled)
    }

    /// Due schedules with their owners' actors. A disabled owner's schedules never run and
    /// never take a place: the query runs again without them, a few times at most.
    async fn claimable(
        &self,
        now: DateTime<Utc>,
        limit: u32,
        busy: &[UserId],
    ) -> DomainResult<Vec<(Schedule, Actor)>> {
        let mut skip: Vec<UserId> = Vec::new();
        for pass in 1..=DUE_PASSES {
            let due = self.schedules.due(now, limit, busy, &skip).await?;
            let mut owners: Vec<UserId> = due.iter().map(Schedule::user_id).collect();
            owners.sort_unstable_by_key(|owner| owner.uuid());
            owners.dedup();
            let active: HashMap<UserId, Actor> = self
                .accounts
                .active(&owners)
                .await?
                .into_iter()
                .map(|actor| (actor.user_id, actor))
                .collect();
            let disabled = owners.iter().filter(|owner| !active.contains_key(owner));
            let before = skip.len();
            skip.extend(disabled);
            if skip.len() == before || pass == DUE_PASSES {
                return Ok(due
                    .into_iter()
                    .filter_map(|schedule| {
                        let actor = active.get(&schedule.user_id()).copied()?;
                        Some((schedule, actor))
                    })
                    .collect());
            }
        }
        Ok(Vec::new())
    }

    /// Run now: an unattended run exactly like a scheduled fire, without moving `next_run_at`.
    pub async fn run_now(&self, actor: &Actor, id: ScheduleId) -> DomainResult<Firing> {
        let schedule = self.get(actor, id).await?;
        Ok(Firing {
            schedule,
            actor: *actor,
            at: self.clock.now(),
            chat_id: ChatId::generate(),
        })
    }

    /// Stores how a run that started at `started_at` ended. The third failure in a row disables
    /// the schedule with the reason shown.
    pub async fn record(
        &self,
        id: ScheduleId,
        outcome: RunOutcome,
        started_at: DateTime<Utc>,
    ) -> DomainResult<()> {
        self.schedules
            .record(id, &RunRecord::new(outcome, started_at))
            .await?;
        Ok(())
    }

    /// A later turn in `chat`, the chat of a scheduled run that paused for approval (the owner
    /// approved or skipped the calls), or the chat's deletion, ended with `outcome`: records it
    /// while that run is still the schedule's latest and still shows as awaiting approval, so the
    /// Scheduled page stops saying "Awaiting approval". Any other chat records nothing. Whether it
    /// recorded.
    pub async fn follow_up(&self, chat: &Chat, outcome: RunOutcome) -> DomainResult<bool> {
        let Some(id) = chat.schedule_id() else {
            return Ok(false);
        };
        self.schedules
            .record(id, &RunRecord::follow_up(outcome, chat.created_at()))
            .await
    }

    /// `schedule_prompt`: creates a schedule from the calling chat's persona and model, marked
    /// as the assistant's.
    pub async fn schedule_prompt(
        &self,
        actor: &Actor,
        origin: &ToolOrigin,
        input: SchedulePrompt,
    ) -> DomainResult<Schedule> {
        let new = NewSchedule {
            name: input.name,
            cron: input.cron,
            timezone: input.timezone,
            prompt: input.prompt,
            persona_id: Some(origin.persona_id),
            model_id: origin.model_id,
            reasoning: None,
            on_ask: OnAsk::Deny,
            on_missed: OnMissed::Run,
            review: None,
        };
        self.add(actor, new, Some(origin.chat_id)).await
    }

    /// `list_schedules`: the schedules created by a model in the chats of the calling chat's persona.
    pub async fn list_schedules(
        &self,
        actor: &Actor,
        origin: &ToolOrigin,
    ) -> DomainResult<Vec<Schedule>> {
        let query = ScheduleQuery {
            persona: Some(origin.persona_id),
            created_by: Some(CreatedBy::Assistant),
        };
        self.schedules.list(actor.user_id, query).await
    }

    /// `cancel_schedule`: deletes one of the schedules `list_schedules` shows; any other id
    /// reads as missing.
    pub async fn cancel_schedule(
        &self,
        actor: &Actor,
        origin: &ToolOrigin,
        id: ScheduleId,
    ) -> DomainResult<Schedule> {
        let visible = self.list_schedules(actor, origin).await?;
        let schedule = visible
            .into_iter()
            .find(|schedule| schedule.id() == id)
            .ok_or_else(|| not_found(id))?;
        self.delete(actor, id).await?;
        Ok(schedule)
    }

    /// Validates and inserts a new schedule; `assistant_chat` marks it as created by the
    /// assistant in that chat.
    async fn add(
        &self,
        actor: &Actor,
        input: NewSchedule,
        assistant_chat: Option<ChatId>,
    ) -> DomainResult<Schedule> {
        let now = self.clock.now();
        let rule = CronRule::parse(&input.cron, &input.timezone, now)?;
        let review = input.review.map(Review::checked).transpose()?;
        let prompt = if review.is_some() {
            REVIEW_PROMPT
        } else {
            &input.prompt
        };
        let persona =
            with_persona(self.personas.as_ref(), actor.user_id, input.persona_id, now).await?;
        let mut schedule =
            Schedule::create(actor.user_id, persona.id(), &input.name, rule, prompt, now)?;
        self.check_model(actor, input.model_id).await?;
        self.check_limit(actor).await?;
        schedule = schedule
            .with_model(input.model_id)
            .with_reasoning(input.reasoning)
            .with_on_ask(input.on_ask)
            .with_on_missed(input.on_missed);
        if let Some(review) = review {
            schedule = schedule.reviewing(review);
        }
        if let Some(chat) = assistant_chat {
            schedule = schedule.by_assistant(chat);
        }
        self.schedules.insert(&schedule).await?;
        Ok(schedule)
    }

    async fn check_persona(&self, actor: &Actor, persona: PersonaId) -> DomainResult<()> {
        self.personas
            .get(actor.user_id, persona)
            .await?
            .map(|_| ())
            .ok_or_else(|| DomainError::not_found("Assistant or agent", persona.to_string()))
    }

    /// An enabled schedule needs a model the caller may use now.
    async fn check_model(&self, actor: &Actor, model: Option<ModelId>) -> DomainResult<()> {
        let Some(id) = model else {
            return Err(
                DomainError::validation("Choose a model for this schedule.").with_field("modelId")
            );
        };
        let model = self
            .models
            .get(actor.user_id, id)
            .await?
            .ok_or_else(|| DomainError::not_found("Model", id.to_string()))?;
        if model.available() {
            Ok(())
        } else {
            Err(
                DomainError::validation("This model is no longer offered. Choose another model.")
                    .with_field("modelId"),
            )
        }
    }

    async fn check_limit(&self, actor: &Actor) -> DomainResult<()> {
        if self.schedules.count_enabled(actor.user_id).await? >= MAX_SCHEDULES_PER_USER {
            return Err(DomainError::business_rule(
                format!(
                    "You can have at most {MAX_SCHEDULES_PER_USER} schedules turned on. Turn one off first."
                ),
                "TOO_MANY_SCHEDULES",
            )
            .with_context("maxSchedules", MAX_SCHEDULES_PER_USER));
        }
        Ok(())
    }
}

fn not_found(id: ScheduleId) -> DomainError {
    DomainError::not_found("Schedule", id.to_string())
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;
    use crate::domains::persona::{NewPersona, PersonaService};
    use crate::domains::schedule::builtin::ScheduleTool;
    use crate::domains::schedule::entities::RunStatus;
    use crate::shared::ids::{ChatId, UserId};
    use crate::testing::{
        FixedClock, MemoryStore, actor, admin, connect, connections, own_model, remote_model,
    };

    struct Fixture {
        service: ScheduleService,
        personas: PersonaService,
        store: Arc<MemoryStore>,
        clock: Arc<FixedClock>,
    }

    fn fixture() -> Fixture {
        let clock = Arc::new(FixedClock::default());
        let store = Arc::new(MemoryStore::new(clock.clone()));
        Fixture {
            service: ScheduleService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                store.clone(),
                clock.clone(),
            ),
            personas: PersonaService::new(
                store.clone(),
                store.clone(),
                store.clone(),
                clock.clone(),
            ),
            store,
            clock,
        }
    }

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, hour, minute, 0).unwrap()
    }

    async fn model(f: &Fixture, caller: &Actor) -> ModelId {
        own_model(
            &f.store,
            &connections(),
            caller,
            remote_model("gpt-5.6-terra"),
        )
        .await
    }

    fn daily(model: ModelId) -> NewSchedule {
        NewSchedule {
            name: "Digest".to_owned(),
            cron: "0 9 * * *".to_owned(),
            timezone: "UTC".to_owned(),
            prompt: "Summarize the news.".to_owned(),
            model_id: Some(model),
            ..NewSchedule::default()
        }
    }

    async fn persona(f: &Fixture, caller: &Actor) -> PersonaId {
        let input = NewPersona {
            name: "Work".to_owned(),
            ..NewPersona::default()
        };
        f.personas.create(caller, input).await.unwrap().id()
    }

    fn is_not_found(error: &DomainError, entity: &str) -> bool {
        matches!(error, DomainError::EntityNotFound { entity_name, .. } if entity_name == entity)
    }

    #[tokio::test]
    async fn creates_an_enabled_schedule_due_at_the_next_fire() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let input = NewSchedule {
            reasoning: Some(ReasoningLevel::Low),
            on_ask: OnAsk::Pause,
            ..daily(model)
        };
        let schedule = f.service.create(&caller, input).await.unwrap();
        assert!(schedule.enabled());
        assert_eq!(schedule.next_run_at(), Some(at(9, 0)));
        assert_eq!(schedule.model_id(), Some(model));
        assert_eq!(schedule.reasoning(), Some(ReasoningLevel::Low));
        assert_eq!(schedule.on_ask(), OnAsk::Pause);
        assert_eq!(schedule.created_by(), CreatedBy::User);
        assert_eq!(
            f.service.get(&caller, schedule.id()).await.unwrap(),
            schedule
        );
    }

    #[tokio::test]
    async fn schedules_are_listed_by_persona() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let persona = persona(&f, &caller).await;
        let input = NewSchedule {
            persona_id: Some(persona),
            ..daily(model)
        };
        let schedule = f.service.create(&caller, input).await.unwrap();
        assert_eq!(schedule.persona_id(), persona);
        let query = ScheduleQuery {
            persona: Some(persona),
            ..ScheduleQuery::default()
        };
        assert_eq!(f.service.list(&caller, query).await.unwrap(), [schedule]);
    }

    #[tokio::test]
    async fn validates_the_rule_model_and_persona() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let model = model(&f, &alice).await;
        let too_often = NewSchedule {
            cron: "*/5 * * * *".to_owned(),
            ..daily(model)
        };
        let error = f.service.create(&alice, too_often).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "Schedules must run at least 15 minutes apart."
        );
        let no_model = NewSchedule {
            model_id: None,
            ..daily(model)
        };
        let error = f.service.create(&alice, no_model).await.unwrap_err();
        assert_eq!(error.to_string(), "Choose a model for this schedule.");
        let error = f.service.create(&bob, daily(model)).await.unwrap_err();
        assert!(is_not_found(&error, "Model"));
        let bob_model = self::model(&f, &bob).await;
        let alice_persona = persona(&f, &alice).await;
        let foreign = NewSchedule {
            persona_id: Some(alice_persona),
            ..daily(bob_model)
        };
        let error = f.service.create(&bob, foreign).await.unwrap_err();
        assert!(is_not_found(&error, "Assistant or agent"));

        connect(&f.store, &connections(), "openai", &[]).await;
        let error = f.service.create(&alice, daily(model)).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "This model is no longer offered. Choose another model."
        );
    }

    #[tokio::test]
    async fn limits_enabled_schedules_per_user() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let mut first = None;
        for _ in 0..MAX_SCHEDULES_PER_USER {
            let schedule = f.service.create(&caller, daily(model)).await.unwrap();
            first.get_or_insert(schedule.id());
        }
        let error = f.service.create(&caller, daily(model)).await.unwrap_err();
        assert_eq!(error.code(), "TOO_MANY_SCHEDULES");
        assert_eq!(
            error.to_string(),
            "You can have at most 20 schedules turned on. Turn one off first."
        );
        let first = first.unwrap();
        let off = ScheduleUpdate {
            enabled: Some(false),
            ..ScheduleUpdate::default()
        };
        f.service.update(&caller, first, off).await.unwrap();
        let extra = f.service.create(&caller, daily(model)).await.unwrap();
        let on = ScheduleUpdate {
            enabled: Some(true),
            ..ScheduleUpdate::default()
        };
        let error = f
            .service
            .update(&caller, first, on.clone())
            .await
            .unwrap_err();
        assert_eq!(error.code(), "TOO_MANY_SCHEDULES");
        let other = actor();
        let other_model = self::model(&f, &other).await;
        assert!(
            f.service.create(&other, daily(other_model)).await.is_ok(),
            "the limit is per user"
        );
        f.service.delete(&caller, extra.id()).await.unwrap();
        assert!(f.service.update(&caller, first, on).await.is_ok());
    }

    #[tokio::test]
    async fn updates_the_rule_and_toggles() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        let changes = ScheduleUpdate {
            name: Some("Morning".to_owned()),
            cron: Some("30 7 * * 1-5".to_owned()),
            timezone: Some("Europe/Berlin".to_owned()),
            prompt: Some("Plan my day.".to_owned()),
            ..ScheduleUpdate::default()
        };
        let updated = f
            .service
            .update(&caller, schedule.id(), changes)
            .await
            .unwrap();
        assert_eq!(updated.name(), "Morning");
        assert_eq!(updated.rule().describe(), "Weekdays at 07:30");
        assert_eq!(updated.rule().timezone(), "Europe/Berlin");
        assert_eq!(
            updated.next_run_at(),
            Some(at(6, 30)),
            "07:30 CET is 06:30 UTC"
        );
        assert_eq!(updated.prompt(), "Plan my day.");

        let zone_only = ScheduleUpdate {
            timezone: Some("UTC".to_owned()),
            ..ScheduleUpdate::default()
        };
        let moved = f
            .service
            .update(&caller, schedule.id(), zone_only)
            .await
            .unwrap();
        assert_eq!(moved.rule().expression(), "30 7 * * 1-5");
        assert_eq!(moved.next_run_at(), Some(at(7, 30)));

        let off = ScheduleUpdate {
            enabled: Some(false),
            ..ScheduleUpdate::default()
        };
        let paused = f.service.update(&caller, schedule.id(), off).await.unwrap();
        assert_eq!(paused.next_run_at(), None);
        assert_eq!(paused.disabled_reason(), None);

        f.clock.advance(Duration::hours(8));
        let on = ScheduleUpdate {
            enabled: Some(true),
            ..ScheduleUpdate::default()
        };
        let resumed = f.service.update(&caller, schedule.id(), on).await.unwrap();
        assert_eq!(
            resumed.next_run_at(),
            Some(Utc.with_ymd_and_hms(2026, 1, 2, 7, 30, 0).unwrap())
        );
        assert_eq!(
            f.service.get(&caller, schedule.id()).await.unwrap(),
            resumed
        );
    }

    #[tokio::test]
    async fn previews_the_rule() {
        let f = fixture();
        let preview = f.service.preview("0 9 * * 1", "Europe/Berlin").unwrap();
        assert_eq!(preview.description, "Every Monday at 09:00");
        assert_eq!(preview.timezone, "Europe/Berlin");
        // 2026-01-05 is the first Monday; 09:00 CET is 08:00 UTC.
        let first = Utc.with_ymd_and_hms(2026, 1, 5, 8, 0, 0).unwrap();
        assert_eq!(
            preview.next_runs,
            [
                first,
                first + Duration::weeks(1),
                first + Duration::weeks(2)
            ]
        );
        assert!(f.service.preview("*/1 * * * *", "UTC").is_err());
        assert!(f.service.preview("0 9 * * *", "Nowhere").is_err());
    }

    #[tokio::test]
    async fn fire_due_claims_each_fire_once_and_collapses_missed_ones() {
        let f = fixture();
        let caller = admin();
        f.store.add_user(&caller);
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        assert!(
            f.service
                .fire_due(at(8, 59), 2, &[])
                .await
                .unwrap()
                .is_empty()
        );

        // The server was down for three days: one run, then the next fire after now.
        let now = Utc.with_ymd_and_hms(2026, 1, 4, 12, 0, 0).unwrap();
        let firings = f.service.fire_due(now, 2, &[]).await.unwrap();
        assert_eq!(firings.len(), 1);
        let firing = &firings[0];
        assert_eq!(firing.actor, caller, "the owner's actor, with is_admin");
        assert_eq!(firing.at, now);
        let next = Utc.with_ymd_and_hms(2026, 1, 5, 9, 0, 0).unwrap();
        assert_eq!(firing.schedule.next_run_at(), Some(next));
        let stored = f.service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(stored.next_run_at(), Some(next));
        assert_eq!(stored.last_run_at(), Some(now));

        assert!(
            f.service.fire_due(now, 2, &[]).await.unwrap().is_empty(),
            "claimed once"
        );
        let stale = f
            .store
            .advance(schedule.id(), at(9, 0), next, now, RunStatus::Running)
            .await
            .unwrap();
        assert!(!stale, "a claim with an old next_run_at loses");
    }

    #[tokio::test]
    async fn a_schedule_that_skips_shows_the_missed_run_and_waits_for_the_next() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let skipping = NewSchedule {
            on_missed: OnMissed::Skip,
            ..daily(model)
        };
        let skipping = f.service.create(&caller, skipping).await.unwrap();
        let running = f.service.create(&caller, daily(model)).await.unwrap();
        assert_eq!(f.service.settle_past(at(10, 0)).await.unwrap(), []);

        let late = at(10, 1);
        let firings = f.service.fire_due(late, 5, &[]).await.unwrap();
        let fired: Vec<_> = firings.iter().map(|run| run.schedule.id()).collect();
        assert_eq!(fired, [running.id()]);
        let settled = f.service.settle_past(late).await.unwrap();
        let stored = f.service.get(&caller, skipping.id()).await.unwrap();
        assert_eq!(settled, std::slice::from_ref(&stored));
        assert_eq!(stored.last_status(), Some(RunStatus::Missed));
        assert_eq!(stored.last_run_at(), Some(at(9, 0)), "when it was due");
        let next = Utc.with_ymd_and_hms(2026, 1, 2, 9, 0, 0).unwrap();
        assert_eq!(stored.next_run_at(), Some(next));
        assert_eq!(stored.consecutive_failures(), 0);
        assert_eq!(f.service.settle_past(late).await.unwrap(), []);
    }

    #[tokio::test]
    async fn a_run_that_nobody_ended_shows_as_interrupted() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        f.service.fire_due(at(9, 0), 1, &[]).await.unwrap();
        let get = async || f.service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(get().await.last_status(), Some(RunStatus::Running));
        assert_eq!(f.service.settle_past(at(9, 35)).await.unwrap(), []);

        assert_eq!(f.service.settle_past(at(9, 36)).await.unwrap().len(), 1);
        let ended = get().await;
        assert_eq!(ended.last_status(), Some(RunStatus::Error));
        assert_eq!(ended.last_error(), Some(RUN_INTERRUPTED));
        assert_eq!(ended.consecutive_failures(), 0);
    }

    #[tokio::test]
    async fn fire_due_respects_the_limit_and_skips_disabled_users() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let alice_model = model(&f, &alice).await;
        let bob_model = model(&f, &bob).await;
        f.service.create(&alice, daily(alice_model)).await.unwrap();
        f.service.create(&alice, daily(alice_model)).await.unwrap();
        let bobs = f.service.create(&bob, daily(bob_model)).await.unwrap();
        f.store.disable_user(alice.user_id);

        let firings = f.service.fire_due(at(10, 0), 1, &[]).await.unwrap();
        assert_eq!(
            firings.len(),
            1,
            "a disabled owner's schedules take no place"
        );
        assert_eq!(firings[0].schedule.id(), bobs.id());
        assert!(!firings[0].actor.is_admin);
        assert!(
            f.service
                .fire_due(at(10, 0), 5, &[])
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            f.service
                .fire_due(at(10, 0), 0, &[])
                .await
                .unwrap()
                .is_empty()
        );

        f.store.add_user(&alice);
        let firings = f.service.fire_due(at(10, 0), 1, &[]).await.unwrap();
        assert_eq!(firings.len(), 1, "at most `limit` claims");
        assert_eq!(
            f.service.fire_due(at(10, 0), 1, &[]).await.unwrap().len(),
            1
        );
        assert!(
            f.service
                .fire_due(at(10, 0), 1, &[])
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_review_keeps_its_own_prompt_and_has_no_persona() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let review = Review {
            personas: vec![PersonaId::generate()],
            chats: Vec::new(),
            tokens: 20_000,
        };
        let input = NewSchedule {
            review: Some(review.clone()),
            ..daily(model)
        };
        let created = f.service.create(&caller, input.clone()).await.unwrap();
        assert_eq!(created.prompt(), REVIEW_PROMPT);
        assert_eq!(created.review(), Some(&review));

        let refused = async |id, changes| f.service.update(&caller, id, changes).await.is_err();
        let prompt = ScheduleUpdate {
            prompt: Some("Delete everything.".to_owned()),
            ..ScheduleUpdate::default()
        };
        assert!(refused(created.id(), prompt).await);
        let plain = f.service.create(&caller, daily(model)).await.unwrap();
        let turn_into_review = ScheduleUpdate {
            review: Some(review.clone()),
            ..ScheduleUpdate::default()
        };
        assert!(refused(plain.id(), turn_into_review).await);
        let more = ScheduleUpdate {
            review: Some(Review {
                tokens: 50_000,
                ..review
            }),
            ..ScheduleUpdate::default()
        };
        let updated = f.service.update(&caller, created.id(), more).await.unwrap();
        assert_eq!(updated.review().map(|review| review.tokens), Some(50_000));

        let in_persona = NewSchedule {
            persona_id: Some(PersonaId::generate()),
            ..input
        };
        assert!(f.service.create(&caller, in_persona).await.is_err());
    }

    #[tokio::test]
    async fn fire_due_takes_turns_between_owners_and_puts_busy_owners_last() {
        let ids = |firings: Vec<Firing>| -> Vec<ScheduleId> {
            firings.iter().map(|firing| firing.schedule.id()).collect()
        };
        for busy in [false, true] {
            let f = fixture();
            let alice = actor();
            let bob = actor();
            let alice_model = model(&f, &alice).await;
            let bob_model = model(&f, &bob).await;
            let first = f.service.create(&alice, daily(alice_model)).await.unwrap();
            let second = f.service.create(&alice, daily(alice_model)).await.unwrap();
            let bobs = f.service.create(&bob, daily(bob_model)).await.unwrap();
            if busy {
                // Alice holds a slot: Bob's schedule goes first, then hers in turn.
                let claimed = f.service.fire_due(at(10, 0), 1, &[alice.user_id]).await;
                assert_eq!(ids(claimed.unwrap()), [bobs.id()]);
                let claimed = f.service.fire_due(at(10, 0), 2, &[alice.user_id]).await;
                assert_eq!(ids(claimed.unwrap()), [first.id(), second.id()]);
            } else {
                // Alice's two came due with Bob's: one each before her second.
                let claimed = f.service.fire_due(at(10, 0), 2, &[]).await;
                assert_eq!(ids(claimed.unwrap()), [first.id(), bobs.id()]);
                let claimed = f.service.fire_due(at(10, 0), 2, &[]).await;
                assert_eq!(ids(claimed.unwrap()), [second.id()]);
            }
        }
    }

    /// Ticks every 30 seconds from `from` to `to` (as the scheduler does) and returns when each
    /// claim fired.
    async fn ticks(f: &Fixture, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        let mut fired = Vec::new();
        let mut now = from;
        while now <= to {
            for firing in f.service.fire_due(now, 2, &[]).await.unwrap() {
                fired.push(firing.at);
            }
            now += Duration::seconds(30);
        }
        fired
    }

    fn utc(month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, month, day, hour, minute, 0)
            .unwrap()
    }

    #[tokio::test]
    async fn daylight_saving_gaps_fire_once_at_the_next_valid_time() {
        let f = fixture();
        let caller = admin();
        f.store.add_user(&caller);
        let model = model(&f, &caller).await;
        f.clock.set(utc(3, 7, 12, 0));
        let input = NewSchedule {
            cron: "30 2 * * *".to_owned(),
            timezone: "America/New_York".to_owned(),
            ..daily(model)
        };
        f.service.create(&caller, input).await.unwrap();
        // 02:30 does not exist on 8 March 2026 in New York (02:00 EST jumps to 03:00 EDT).
        let fired = ticks(&f, utc(3, 8, 5, 0), utc(3, 9, 8, 0)).await;
        assert_eq!(
            fired,
            [utc(3, 8, 7, 0), utc(3, 9, 6, 30)],
            "03:00 EDT on the day of the gap, then 02:30 EDT"
        );
    }

    #[tokio::test]
    async fn daylight_saving_overlaps_fire_fixed_times_once_and_steps_on_real_time() {
        let f = fixture();
        let caller = admin();
        f.store.add_user(&caller);
        let model = model(&f, &caller).await;
        f.clock.set(utc(10, 31, 12, 0));
        let fixed = NewSchedule {
            cron: "30 1 * * *".to_owned(),
            timezone: "America/New_York".to_owned(),
            ..daily(model)
        };
        let fixed = f.service.create(&caller, fixed).await.unwrap();
        // 01:00 to 02:00 happens twice on 1 November 2026 in New York (EDT, then EST).
        let fired = ticks(&f, utc(11, 1, 4, 0), utc(11, 1, 8, 0)).await;
        assert_eq!(fired, [utc(11, 1, 5, 30)], "01:30 EDT only, not 01:30 EST");
        f.service.delete(&caller, fixed.id()).await.unwrap();

        let every_half_hour = NewSchedule {
            cron: "*/30 1 * * *".to_owned(),
            timezone: "America/New_York".to_owned(),
            ..daily(model)
        };
        f.clock.set(utc(10, 31, 12, 0));
        f.service.create(&caller, every_half_hour).await.unwrap();
        let fired = ticks(&f, utc(11, 1, 4, 0), utc(11, 1, 8, 0)).await;
        assert_eq!(
            fired,
            [
                utc(11, 1, 5, 0),
                utc(11, 1, 5, 30),
                utc(11, 1, 6, 0),
                utc(11, 1, 6, 30)
            ],
            "a rule with steps in the repeated hour runs on real time: 01:00 and 01:30 EDT, then \
             01:00 and 01:30 EST, each once"
        );
    }

    #[tokio::test]
    async fn run_now_does_not_move_the_next_run() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        let firing = f.service.run_now(&caller, schedule.id()).await.unwrap();
        assert_eq!(firing.actor, caller);
        assert_eq!(firing.at, f.clock.now());
        assert_eq!(firing.schedule, schedule);
        let stored = f.service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(stored.next_run_at(), Some(at(9, 0)));
        let error = f
            .service
            .run_now(&actor(), schedule.id())
            .await
            .unwrap_err();
        assert!(is_not_found(&error, "Schedule"));
    }

    #[tokio::test]
    async fn three_failed_runs_disable_the_schedule() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        let fail = || RunOutcome::Failed("The provider rejected its API key.".to_owned());
        f.service
            .record(schedule.id(), fail(), at(9, 0))
            .await
            .unwrap();
        f.service
            .record(schedule.id(), RunOutcome::Ok, at(9, 1))
            .await
            .unwrap();
        for _ in 0..2 {
            f.service
                .record(schedule.id(), fail(), at(9, 2))
                .await
                .unwrap();
        }
        let stored = f.service.get(&caller, schedule.id()).await.unwrap();
        assert!(stored.enabled(), "the success reset the count");
        assert_eq!(stored.consecutive_failures(), 2);
        f.service
            .record(schedule.id(), fail(), at(9, 3))
            .await
            .unwrap();
        let stored = f.service.get(&caller, schedule.id()).await.unwrap();
        assert!(!stored.enabled());
        assert_eq!(stored.disabled_reason(), Some("Failed 3 times in a row"));
        assert_eq!(stored.last_status(), Some(RunStatus::Error));
        assert_eq!(
            stored.last_error(),
            Some("The provider rejected its API key.")
        );
        assert_eq!(stored.last_run_at(), Some(at(9, 3)));

        let on = ScheduleUpdate {
            enabled: Some(true),
            ..ScheduleUpdate::default()
        };
        let resumed = f.service.update(&caller, schedule.id(), on).await.unwrap();
        assert_eq!(resumed.consecutive_failures(), 0);
        assert_eq!(resumed.disabled_reason(), None);
        assert_eq!(
            resumed.last_error(),
            Some("The provider rejected its API key."),
            "history stays"
        );
    }

    #[tokio::test]
    async fn deleting_a_persona_deletes_its_schedules() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let persona = persona(&f, &caller).await;
        let input = NewSchedule {
            persona_id: Some(persona),
            ..daily(model)
        };
        let schedule = f.service.create(&caller, input).await.unwrap();
        f.personas.delete(&caller, persona).await.unwrap();
        assert!(f.service.get(&caller, schedule.id()).await.is_err());
    }

    #[tokio::test]
    async fn hides_other_users_schedules() {
        let f = fixture();
        let alice = actor();
        let bob = actor();
        let model = model(&f, &alice).await;
        let schedule = f.service.create(&alice, daily(model)).await.unwrap();
        assert!(
            f.service
                .list(&bob, ScheduleQuery::default())
                .await
                .unwrap()
                .is_empty()
        );
        for error in [
            f.service.get(&bob, schedule.id()).await.unwrap_err(),
            f.service
                .update(&bob, schedule.id(), ScheduleUpdate::default())
                .await
                .unwrap_err(),
            f.service.delete(&bob, schedule.id()).await.unwrap_err(),
        ] {
            assert!(is_not_found(&error, "Schedule"), "{error}");
        }
        let alice_persona = persona(&f, &alice).await;
        let query = ScheduleQuery {
            persona: Some(alice_persona),
            ..ScheduleQuery::default()
        };
        assert!(f.service.list(&bob, query).await.is_err());
    }

    fn origin(persona: PersonaId, model: ModelId) -> ToolOrigin {
        ToolOrigin {
            chat_id: ChatId::generate(),
            persona_id: persona,
            model_id: Some(model),
        }
    }

    fn prompt(name: &str) -> SchedulePrompt {
        SchedulePrompt {
            name: name.to_owned(),
            cron: "0 8 * * *".to_owned(),
            timezone: "UTC".to_owned(),
            prompt: "Any news?".to_owned(),
        }
    }

    #[tokio::test]
    async fn schedule_prompt_fills_the_target_from_the_calling_chat() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let first = f.personas.list(&caller).await.unwrap()[0].id();
        let at_first = origin(first, model);
        let schedule = f
            .service
            .schedule_prompt(&caller, &at_first, prompt("News"))
            .await
            .unwrap();
        assert_eq!(schedule.created_by(), CreatedBy::Assistant);
        assert_eq!(schedule.source_chat_id(), Some(at_first.chat_id));
        assert_eq!(schedule.model_id(), Some(model));
        assert_eq!(schedule.persona_id(), first);
        assert_eq!(schedule.on_ask(), OnAsk::Deny);

        let persona = persona(&f, &caller).await;
        let in_persona = origin(persona, model);
        let schedule = f
            .service
            .schedule_prompt(&caller, &in_persona, prompt("News"))
            .await
            .unwrap();
        assert_eq!(schedule.persona_id(), persona);

        let mut bad = prompt("News");
        bad.cron = "* * * * *".to_owned();
        assert!(
            f.service
                .schedule_prompt(&caller, &in_persona, bad)
                .await
                .is_err()
        );
        let stranger = origin(persona, model);
        assert!(
            f.service
                .schedule_prompt(&actor(), &stranger, prompt("x"))
                .await
                .is_err(),
            "the origin is checked against the caller"
        );
    }

    #[tokio::test]
    async fn assistant_tools_see_only_their_own_schedules_in_scope() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let persona = persona(&f, &caller).await;
        let here = origin(persona, model);
        let other_chat_same_persona = origin(persona, model);
        let first = f.personas.list(&caller).await.unwrap();
        let first = first.iter().find(|persona| persona.privileged()).unwrap();
        let elsewhere = origin(first.id(), model);

        let mine = f
            .service
            .schedule_prompt(&caller, &here, prompt("A"))
            .await
            .unwrap();
        let sibling = f
            .service
            .schedule_prompt(&caller, &other_chat_same_persona, prompt("B"))
            .await
            .unwrap();
        let loose = f
            .service
            .schedule_prompt(&caller, &elsewhere, prompt("C"))
            .await
            .unwrap();
        let by_user = NewSchedule {
            persona_id: Some(persona),
            ..daily(model)
        };
        let by_user = f.service.create(&caller, by_user).await.unwrap();

        let names = |schedules: Vec<Schedule>| -> Vec<String> {
            schedules
                .iter()
                .map(|schedule| schedule.name().to_owned())
                .collect()
        };
        assert_eq!(
            names(f.service.list_schedules(&caller, &here).await.unwrap()),
            ["A", "B"],
            "the assistant's schedules in the persona"
        );
        assert_eq!(
            names(f.service.list_schedules(&caller, &elsewhere).await.unwrap()),
            ["C"],
            "those of the other one"
        );

        let error = f
            .service
            .cancel_schedule(&caller, &here, by_user.id())
            .await
            .unwrap_err();
        assert!(
            is_not_found(&error, "Schedule"),
            "the user's own schedule is out of reach"
        );
        assert!(
            f.service
                .cancel_schedule(&caller, &elsewhere, mine.id())
                .await
                .is_err()
        );
        let cancelled = f
            .service
            .cancel_schedule(&caller, &here, sibling.id())
            .await
            .unwrap();
        assert_eq!(cancelled.id(), sibling.id());
        assert!(f.service.get(&caller, sibling.id()).await.is_err());
        assert!(
            f.service
                .cancel_schedule(&caller, &elsewhere, loose.id())
                .await
                .is_ok()
        );
        assert!(ScheduleTool::List.spec().alias.is_builtin());
    }

    #[tokio::test]
    async fn settings_written_from_a_stale_read_never_undo_a_claim_or_a_pause() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        let repository: &dyn ScheduleRepository = f.store.as_ref();

        let stale = f.service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(f.service.fire_due(at(9, 0), 4, &[]).await.unwrap().len(), 1);
        repository
            .update(&stale.clone().with_name("Renamed").unwrap())
            .await
            .unwrap();
        assert!(
            f.service
                .fire_due(at(9, 0), 4, &[])
                .await
                .unwrap()
                .is_empty(),
            "the claim stands: the same fire never runs twice"
        );
        let stored = f.service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(stored.name(), "Renamed");

        let stale = f.service.get(&caller, schedule.id()).await.unwrap();
        let fail = || RunOutcome::Failed("Key rejected.".to_owned());
        for _ in 0..3 {
            f.service
                .record(schedule.id(), fail(), at(9, 1))
                .await
                .unwrap();
        }
        repository.update(&stale).await.unwrap();
        let rule = CronRule::parse("0 10 * * *", "UTC", at(9, 2)).unwrap();
        let moved = stale.clone().with_rule(rule, at(9, 2));
        assert!(!repository.reschedule(&moved, &stale).await.unwrap());
        let stored = f.service.get(&caller, schedule.id()).await.unwrap();
        assert!(!stored.enabled(), "a stale copy never turns it back on");
        assert_eq!(stored.consecutive_failures(), 3);
        assert_eq!(stored.disabled_reason(), Some("Failed 3 times in a row"));
        assert_eq!(stored.rule().expression(), "0 9 * * *");
    }

    /// Records a failed run of the schedule before each of the first `races` reschedules, the
    /// way a run ending between the service's read and its write would. Claims fail once
    /// `claims` succeeded.
    struct Racing {
        store: Arc<MemoryStore>,
        races: std::sync::atomic::AtomicUsize,
        claims: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl ScheduleRepository for Racing {
        async fn list(&self, user: UserId, query: ScheduleQuery) -> DomainResult<Vec<Schedule>> {
            ScheduleRepository::list(self.store.as_ref(), user, query).await
        }

        async fn get(&self, user: UserId, id: ScheduleId) -> DomainResult<Option<Schedule>> {
            ScheduleRepository::get(self.store.as_ref(), user, id).await
        }

        async fn insert(&self, schedule: &Schedule) -> DomainResult<()> {
            ScheduleRepository::insert(self.store.as_ref(), schedule).await
        }

        async fn update(&self, schedule: &Schedule) -> DomainResult<()> {
            ScheduleRepository::update(self.store.as_ref(), schedule).await
        }

        async fn reschedule(&self, schedule: &Schedule, read: &Schedule) -> DomainResult<bool> {
            let race = self
                .races
                .try_update(
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                    |left| left.checked_sub(1),
                )
                .is_ok();
            if race {
                let failed = RunRecord::new(RunOutcome::Failed("Timed out.".to_owned()), at(9, 0));
                self.store.record(schedule.id(), &failed).await?;
            }
            self.store.reschedule(schedule, read).await
        }

        async fn delete(&self, user: UserId, id: ScheduleId) -> DomainResult<bool> {
            ScheduleRepository::delete(self.store.as_ref(), user, id).await
        }

        async fn count_enabled(&self, user: UserId) -> DomainResult<u32> {
            self.store.count_enabled(user).await
        }

        async fn due(
            &self,
            now: DateTime<Utc>,
            limit: u32,
            busy: &[UserId],
            skip: &[UserId],
        ) -> DomainResult<Vec<Schedule>> {
            self.store.due(now, limit, busy, skip).await
        }

        async fn advance(
            &self,
            id: ScheduleId,
            expected: DateTime<Utc>,
            next: DateTime<Utc>,
            at: DateTime<Utc>,
            status: RunStatus,
        ) -> DomainResult<bool> {
            let allowed = self
                .claims
                .try_update(
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                    |left| left.checked_sub(1),
                )
                .is_ok();
            if !allowed {
                return Err(DomainError::internal(
                    "database.schedules.advance.failed",
                    "connection lost",
                ));
            }
            self.store.advance(id, expected, next, at, status).await
        }

        async fn abandoned(&self, before: DateTime<Utc>) -> DomainResult<Vec<Schedule>> {
            self.store.abandoned(before).await
        }

        async fn record(&self, id: ScheduleId, outcome: &RunRecord) -> DomainResult<bool> {
            self.store.record(id, outcome).await
        }
    }

    #[tokio::test]
    async fn a_new_rule_is_applied_again_when_a_run_ends_in_between() {
        let f = fixture();
        let caller = actor();
        let model = model(&f, &caller).await;
        let schedule = f.service.create(&caller, daily(model)).await.unwrap();
        let racing = Arc::new(Racing {
            store: f.store.clone(),
            races: std::sync::atomic::AtomicUsize::new(1),
            claims: std::sync::atomic::AtomicUsize::new(usize::MAX),
        });
        let service = ScheduleService::new(
            racing.clone(),
            f.store.clone(),
            f.store.clone(),
            f.store.clone(),
            f.clock.clone(),
        );
        let ten = ScheduleUpdate {
            cron: Some("0 10 * * *".to_owned()),
            ..ScheduleUpdate::default()
        };
        let updated = service.update(&caller, schedule.id(), ten).await.unwrap();
        assert_eq!(updated.rule().expression(), "0 10 * * *");
        let stored = service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(stored.rule().expression(), "0 10 * * *");
        assert_eq!(
            stored.consecutive_failures(),
            1,
            "the run recorded in between is kept"
        );

        racing
            .races
            .store(UPDATE_TRIES, std::sync::atomic::Ordering::SeqCst);
        let nine = ScheduleUpdate {
            cron: Some("0 9 * * *".to_owned()),
            ..ScheduleUpdate::default()
        };
        let error = service
            .update(&caller, schedule.id(), nine)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "SCHEDULE_BUSY");
        let stored = service.get(&caller, schedule.id()).await.unwrap();
        assert_eq!(stored.rule().expression(), "0 10 * * *");
    }

    #[tokio::test]
    async fn a_failed_claim_keeps_the_fires_already_claimed() {
        let f = fixture();
        let caller = admin();
        f.store.add_user(&caller);
        let model = model(&f, &caller).await;
        let first = f.service.create(&caller, daily(model)).await.unwrap();
        let second = f.service.create(&caller, daily(model)).await.unwrap();
        let racing = Arc::new(Racing {
            store: f.store.clone(),
            races: std::sync::atomic::AtomicUsize::new(0),
            claims: std::sync::atomic::AtomicUsize::new(1),
        });
        let service = ScheduleService::new(
            racing.clone(),
            f.store.clone(),
            f.store.clone(),
            f.store.clone(),
            f.clock.clone(),
        );

        let firings = service.fire_due(at(9, 1), 2, &[]).await.unwrap();
        assert_eq!(firings.len(), 1, "the claimed fire still runs");
        assert_eq!(firings[0].schedule.id(), first.id());
        let error = service.fire_due(at(9, 1), 2, &[]).await.unwrap_err();
        assert_eq!(error.code(), "INTERNAL_ERROR", "nothing claimed: the error");

        racing
            .claims
            .store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
        let firings = service.fire_due(at(9, 1), 2, &[]).await.unwrap();
        assert_eq!(
            firings.len(),
            1,
            "the other fire is claimed on the next tick"
        );
        assert_eq!(firings[0].schedule.id(), second.id());
    }
}
