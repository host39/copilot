//! `/statistics`: how fast, costly, and reliable the caller's answers were.

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

/// Query of `GET /statistics`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, IntoParams, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[into_params(parameter_in = Query)]
pub struct StatisticsQuery {
    /// How many days back.
    #[param(minimum = 1, maximum = 365)]
    pub days: u32,
}

/// `GET /statistics`: sums over the answers that were not deleted.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StatisticsResponse {
    pub all: AnswerTotals,
    /// The lines with the most answers first, as in the two lists below.
    pub models: Vec<StatisticsLine>,
    pub projects: Vec<StatisticsLine>,
    /// Projects again, for what they did as an agent or an expert.
    pub specialists: Vec<StatisticsLine>,
    /// At most 10, the ones that failed most first.
    pub tools: Vec<ToolCallTotals>,
    /// At most 10, the fullest first.
    pub full_chats: Vec<FullChat>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct AnswerTotals {
    #[cfg_attr(test, ts(type = "number"))]
    pub answers: u64,
    /// Those that ended with an error or that the model refused.
    #[cfg_attr(test, ts(type = "number"))]
    pub failed: u64,
    /// `null` when no answer's time is known.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub average_ms: Option<u64>,
    #[cfg_attr(test, ts(type = "number"))]
    pub slowest_ms: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub input_tokens: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub output_tokens: u64,
    /// In US dollars, of the answers whose cost is known.
    pub cost: f64,
}

/// The answers with one name in common.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct StatisticsLine {
    /// `null` for an unknown model, or for chats outside a project.
    pub name: Option<String>,
    pub totals: AnswerTotals,
}

/// The finished calls of one tool.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ToolCallTotals {
    pub name: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub calls: u64,
    /// Those that ended with an error or took too long.
    #[cfg_attr(test, ts(type = "number"))]
    pub failed: u64,
}

/// A chat whose last answer took most of its model's context window.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct FullChat {
    pub id: Uuid,
    pub title: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub tokens: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub context_window: u64,
}
