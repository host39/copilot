//! Schedules.

use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, CronRule, DomainError, DomainResult, ModelId, ProjectId, Review, Schedule, ScheduleId,
    ScheduleParts, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::values::{int, json, record, text};

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ScheduleRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub consecutive_failures: i32,
    pub id: Uuid,
    pub user_id: Uuid,
    pub project_id: Option<Uuid>,
    pub model_id: Option<Uuid>,
    pub source_chat_id: Option<Uuid>,
    pub enabled: bool,
    pub name: String,
    pub cron: String,
    pub timezone: String,
    pub prompt: String,
    pub instructions: String,
    pub reasoning: Option<String>,
    pub on_ask: String,
    pub on_missed: String,
    pub created_by: String,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub disabled_reason: Option<String>,
    pub review: Option<Value>,
}

#[derive(Deserialize, Serialize)]
struct ReviewRecord {
    projects: Vec<Uuid>,
    chats: Vec<Uuid>,
    tokens: u32,
}

/// The `review` column of a schedule.
pub fn schedule_review(schedule: &Schedule) -> Option<Value> {
    schedule.review().map(|review| {
        json(ReviewRecord {
            projects: review.projects.iter().map(|id| id.uuid()).collect(),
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
            project_id: row.project_id.map(ProjectId::new),
            model_id: row.model_id.map(ModelId::new),
            source_chat_id: row.source_chat_id.map(ChatId::new),
            name: row.name,
            rule: CronRule::restore(&row.cron, &row.timezone)?,
            prompt: row.prompt,
            instructions: row.instructions,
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
                    projects: review.projects.into_iter().map(ProjectId::new).collect(),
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
            project_id: schedule.project_id().map(ProjectId::uuid),
            model_id: schedule.model_id().map(ModelId::uuid),
            source_chat_id: schedule.source_chat_id().map(ChatId::uuid),
            enabled: schedule.enabled(),
            name: schedule.name().to_owned(),
            cron: schedule.rule().expression().to_owned(),
            timezone: schedule.rule().timezone().to_owned(),
            prompt: schedule.prompt().to_owned(),
            instructions: schedule.instructions().to_owned(),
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
