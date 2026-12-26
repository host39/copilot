//! Sums over a person's answers.

use chrono::{DateTime, Utc};
use copilot_core::{AnswerGroup, AnswerTotals, ChatId, FullChat, PastUsage, PersonaId, ToolCalls};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::values::json;

#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct AnswerGroupRow<T = String> {
    pub model: Option<String>,
    pub persona_id: Uuid,
    pub persona: T,
    pub delegated: bool,
    pub answers: i64,
    pub failed: i64,
    pub timed: i64,
    pub total_ms: i64,
    pub slowest_ms: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost: f64,
}

impl From<AnswerGroupRow> for AnswerGroup {
    fn from(row: AnswerGroupRow) -> Self {
        Self {
            model: row.model,
            persona: (PersonaId::new(row.persona_id), row.persona),
            delegated: row.delegated,
            totals: AnswerTotals {
                answers: count(row.answers),
                failed: count(row.failed),
                timed: count(row.timed),
                total_ms: count(row.total_ms),
                slowest_ms: count(row.slowest_ms),
                input_tokens: count(row.input_tokens),
                output_tokens: count(row.output_tokens),
                cost: row.cost,
            },
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ToolCallsRow {
    pub name: String,
    pub calls: i64,
    pub failed: i64,
}

impl From<ToolCallsRow> for ToolCalls {
    fn from(row: ToolCallsRow) -> Self {
        Self {
            name: row.name,
            calls: count(row.calls),
            failed: count(row.failed),
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct FullChatRow<T = String> {
    pub id: Uuid,
    pub title: T,
    pub tokens: i64,
    pub context_window: i64,
}

impl From<FullChatRow> for FullChat {
    fn from(row: FullChatRow) -> Self {
        Self {
            id: ChatId::new(row.id),
            title: row.title,
            tokens: count(row.tokens),
            window: count(row.context_window),
        }
    }
}

/// An entry of `chats.past_answers`.
#[derive(Serialize)]
struct PastAnswersRecord<'a> {
    at: DateTime<Utc>,
    model: Option<&'a str>,
    answers: u64,
    failed: u64,
    timed: u64,
    total_ms: u64,
    slowest_ms: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost: f64,
}

/// An entry of `chats.past_calls`.
#[derive(Serialize)]
struct PastCallsRecord<'a> {
    at: DateTime<Utc>,
    name: &'a str,
    calls: u64,
    failed: u64,
}

/// What messages leave in `past_answers` and `past_calls` of their chat, which only
/// `StatisticsRepository` reads.
pub fn past_usage(usage: &PastUsage) -> (Value, Value) {
    let answers = usage.answers.iter().map(|day| PastAnswersRecord {
        at: day.at,
        model: day.model.as_deref(),
        answers: day.totals.answers,
        failed: day.totals.failed,
        timed: day.totals.timed,
        total_ms: day.totals.total_ms,
        slowest_ms: day.totals.slowest_ms,
        input_tokens: day.totals.input_tokens,
        output_tokens: day.totals.output_tokens,
        cost: day.totals.cost,
    });
    let calls = usage.tools.iter().map(|day| PastCallsRecord {
        at: day.at,
        name: &day.calls.name,
        calls: day.calls.calls,
        failed: day.calls.failed,
    });
    (
        json(answers.collect::<Vec<_>>()),
        json(calls.collect::<Vec<_>>()),
    )
}

fn count(stored: i64) -> u64 {
    u64::try_from(stored).unwrap_or_default()
}
