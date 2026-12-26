//! Schedules.

use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, CronRule, DomainError, DomainResult, ModelId, PersonaId, Review, Schedule, ScheduleId,
    ScheduleParts, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::values::{int, json, record, text};

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ScheduleRow<Text = String> {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub consecutive_failures: i32,
    pub id: Uuid,
    pub user_id: Uuid,
    pub persona_id: Uuid,
    pub model_id: Option<Uuid>,
    pub source_chat_id: Option<Uuid>,
    pub enabled: bool,
    pub name: Text,
    pub cron: Text,
    pub timezone: Text,
    pub prompt: Text,
    pub reasoning: Option<String>,
    pub on_ask: String,
    pub on_missed: String,
    pub created_by: String,
    pub last_status: Option<String>,
    pub last_error: Option<Text>,
    pub disabled_reason: Option<Text>,
    pub review: Option<Value>,
}

impl<Text> ScheduleRow<Text> {
    pub fn try_map_text<T>(
        self,
        f: impl Fn(&'static str, Text) -> DomainResult<T>,
    ) -> DomainResult<ScheduleRow<T>> {
        Ok(ScheduleRow {
            created_at: self.created_at,
            updated_at: self.updated_at,
            next_run_at: self.next_run_at,
            last_run_at: self.last_run_at,
            consecutive_failures: self.consecutive_failures,
            id: self.id,
            user_id: self.user_id,
            persona_id: self.persona_id,
            model_id: self.model_id,
            source_chat_id: self.source_chat_id,
            enabled: self.enabled,
            name: f("name", self.name)?,
            cron: f("cron", self.cron)?,
            timezone: f("timezone", self.timezone)?,
            prompt: f("prompt", self.prompt)?,
            reasoning: self.reasoning,
            on_ask: self.on_ask,
            on_missed: self.on_missed,
            created_by: self.created_by,
            last_status: self.last_status,
            last_error: self
                .last_error
                .map(|value| f("last_error", value))
                .transpose()?,
            disabled_reason: self
                .disabled_reason
                .map(|value| f("disabled_reason", value))
                .transpose()?,
            review: self.review,
        })
    }
}

#[derive(Deserialize, Serialize)]
struct ReviewRecord {
    personas: Vec<Uuid>,
    chats: Vec<Uuid>,
    tokens: u32,
}

/// The `review` column of a schedule.
pub fn schedule_review(schedule: &Schedule) -> Option<Value> {
    schedule.review().map(|review| {
        json(ReviewRecord {
            personas: review.personas.iter().map(|id| id.uuid()).collect(),
            chats: review.chats.iter().map(|id| id.uuid()).collect(),
            tokens: review.tokens,
        })
    })
}

impl TryFrom<ScheduleRow> for Schedule {
    type Error = DomainError;

    fn try_from(row: ScheduleRow) -> DomainResult<Self> {
        Ok(Self::restore(ScheduleParts {
            id: ScheduleId::new(row.id),
            user_id: UserId::new(row.user_id),
            persona_id: PersonaId::new(row.persona_id),
            model_id: row.model_id.map(ModelId::new),
            source_chat_id: row.source_chat_id.map(ChatId::new),
            name: row.name,
            rule: CronRule::restore(&row.cron, &row.timezone)?,
            prompt: row.prompt,
            reasoning: row
                .reasoning
                .map(|level| text(&level, "database.schedules.reasoning.invalid"))
                .transpose()?,
            on_ask: text(&row.on_ask, "database.schedules.on-ask.invalid")?,
            on_missed: text(&row.on_missed, "database.schedules.on-missed.invalid")?,
            review: row
                .review
                .map(|review| record(review, "database.schedules.review.invalid"))
                .transpose()?
                .map(|review: ReviewRecord| Review {
                    personas: review.personas.into_iter().map(PersonaId::new).collect(),
                    chats: review.chats.into_iter().map(ChatId::new).collect(),
                    tokens: review.tokens,
                }),
            created_by: text(&row.created_by, "database.schedules.created-by.invalid")?,
            enabled: row.enabled,
            next_run_at: row.next_run_at,
            last_run_at: row.last_run_at,
            last_status: row
                .last_status
                .map(|status| text(&status, "database.schedules.last-status.invalid"))
                .transpose()?,
            last_error: row.last_error,
            // `CHECK (consecutive_failures >= 0)` holds it.
            consecutive_failures: u32::try_from(row.consecutive_failures).unwrap_or(0),
            disabled_reason: row.disabled_reason,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

impl From<&Schedule> for ScheduleRow {
    fn from(schedule: &Schedule) -> Self {
        let owned = |value: Option<&str>| value.map(ToOwned::to_owned);
        Self {
            created_at: schedule.created_at(),
            updated_at: schedule.updated_at(),
            next_run_at: schedule.next_run_at(),
            last_run_at: schedule.last_run_at(),
            consecutive_failures: int(Some(schedule.consecutive_failures())).unwrap_or_default(),
            id: schedule.id().uuid(),
            user_id: schedule.user_id().uuid(),
            persona_id: schedule.persona_id().uuid(),
            model_id: schedule.model_id().map(ModelId::uuid),
            source_chat_id: schedule.source_chat_id().map(ChatId::uuid),
            enabled: schedule.enabled(),
            name: schedule.name().to_owned(),
            cron: schedule.rule().expression().to_owned(),
            timezone: schedule.rule().timezone().to_owned(),
            prompt: schedule.prompt().to_owned(),
            reasoning: schedule.reasoning().map(|level| level.as_str().to_owned()),
            on_ask: schedule.on_ask().as_str().to_owned(),
            on_missed: schedule.on_missed().as_str().to_owned(),
            created_by: schedule.created_by().as_str().to_owned(),
            last_status: schedule.last_status().map(|item| item.as_str().to_owned()),
            last_error: owned(schedule.last_error()),
            disabled_reason: owned(schedule.disabled_reason()),
            review: schedule_review(schedule),
        }
    }
}
