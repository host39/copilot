//! Sums over a person's answers.

use copilot_core::{AnswerGroup, AnswerTotals, ChatId, FullChat, ProjectId, ToolCalls};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct AnswerGroupRow {
    pub model: Option<String>,
    pub project_id: Option<Uuid>,
    pub project: Option<String>,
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
            project: row.project_id.map(ProjectId::new).zip(row.project),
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
pub struct FullChatRow {
    pub id: Uuid,
    pub title: String,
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

fn count(stored: i64) -> u64 {
    u64::try_from(stored).unwrap_or_default()
}
