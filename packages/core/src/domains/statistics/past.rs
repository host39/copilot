//! The numbers of messages that are gone. They are kept by day, so Settings, Usage stays right.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate, Utc};

use crate::domains::chat::{Message, MessageStatus, Part, Role, ToolStatus};
use crate::domains::statistics::entities::{AnswerTotals, ToolCalls};

/// What the messages of a chat add up to, by day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PastUsage {
    pub answers: Vec<PastAnswers>,
    pub tools: Vec<PastCalls>,
}

/// The answers of a day by one model.
#[derive(Clone, Debug, PartialEq)]
pub struct PastAnswers {
    /// When the last of them was written.
    pub at: DateTime<Utc>,
    /// The id Copilot asked for.
    pub model: Option<String>,
    pub totals: AnswerTotals,
}

/// The finished calls of one tool on a day.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PastCalls {
    /// When the last of them was asked for.
    pub at: DateTime<Utc>,
    pub calls: ToolCalls,
}

impl PastUsage {
    /// What `StatisticsRepository` would count of `messages`.
    pub fn of(messages: &[Message]) -> Self {
        Self {
            answers: answers(messages),
            tools: tools(messages),
        }
    }
}

fn answers(messages: &[Message]) -> Vec<PastAnswers> {
    let mut days: BTreeMap<(NaiveDate, Option<String>), PastAnswers> = BTreeMap::new();
    let is_answer = |message: &&Message| {
        message.role() == Role::Assistant && message.status() != MessageStatus::Streaming
    };
    for message in messages.iter().filter(is_answer) {
        let at = message.created_at();
        let details = message.details();
        let model = details.and_then(|details| details.requested_model.clone());
        let day = days
            .entry((at.date_naive(), model.clone()))
            .or_insert_with(|| PastAnswers {
                at,
                model,
                totals: AnswerTotals::default(),
            });
        day.at = day.at.max(at);
        day.totals.add(&totals(message));
    }
    days.into_values().collect()
}

fn totals(answer: &Message) -> AnswerTotals {
    let details = answer.details();
    let time = details.and_then(|details| details.total_ms);
    let tokens = |tokens: Option<u32>| u64::from(tokens.unwrap_or_default());
    let usage = answer.usage();
    let failed = [MessageStatus::Error, MessageStatus::Refused].contains(&answer.status());
    AnswerTotals {
        answers: 1,
        failed: failed.into(),
        timed: time.is_some().into(),
        total_ms: tokens(time),
        slowest_ms: tokens(time),
        input_tokens: tokens(usage.and_then(|usage| usage.input_tokens)),
        output_tokens: tokens(usage.and_then(|usage| usage.output_tokens)),
        cost: details.and_then(|details| details.cost).unwrap_or_default(),
    }
}

fn tools(messages: &[Message]) -> Vec<PastCalls> {
    let mut failed = HashMap::new();
    for part in messages.iter().flat_map(Message::parts) {
        if let Part::ToolResult(result) = part {
            let is_failed = [ToolStatus::Error, ToolStatus::Timeout].contains(&result.status);
            failed.insert(result.call_id, is_failed);
        }
    }
    let mut days: BTreeMap<(NaiveDate, &str), PastCalls> = BTreeMap::new();
    for message in messages {
        let at = message.created_at();
        for part in message.parts() {
            let Part::ToolCall(call) = part else {
                continue;
            };
            let Some(failed) = failed.get(&call.id) else {
                continue;
            };
            let name = call.alias.as_str();
            let day = days
                .entry((at.date_naive(), name))
                .or_insert_with(|| PastCalls {
                    at,
                    calls: ToolCalls {
                        name: name.to_owned(),
                        calls: 0,
                        failed: 0,
                    },
                });
            day.at = day.at.max(at);
            day.calls.calls += 1;
            day.calls.failed += u64::from(*failed);
        }
    }
    days.into_values().collect()
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::shared::ids::{ChatId, ModelId, ProviderId, UserId};

    #[test]
    fn answers_are_added_up_by_day_and_open_ones_left_out() {
        let start = DateTime::UNIX_EPOCH;
        let (user, chat) = (UserId::new(uuid::Uuid::nil()), ChatId::generate());
        let (model, provider) = (ModelId::generate(), ProviderId::new(uuid::Uuid::nil()));
        let answer = |hours, status| {
            let at = start + Duration::hours(hours);
            let mut parts = Message::assistant(user, chat, model, provider, at).to_parts();
            parts.status = status;
            Message::restore(parts)
        };
        let messages = [
            answer(1, MessageStatus::Complete),
            answer(23, MessageStatus::Error),
            answer(25, MessageStatus::Complete),
            answer(26, MessageStatus::Streaming),
        ];
        let usage = PastUsage::of(&messages);
        let days: Vec<_> = usage
            .answers
            .iter()
            .map(|day| {
                (
                    (day.at - start).num_hours(),
                    day.totals.answers,
                    day.totals.failed,
                )
            })
            .collect();
        assert_eq!(days, [(23, 2, 1), (25, 1, 0)]);
        assert!(usage.tools.is_empty());
    }
}
