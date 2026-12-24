//! Statistics in a turn: `read_statistics`, for questions about speed, cost, and failures.

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::domains::conversation::{Extension, ExtensionTurn, Offer};
use crate::domains::statistics::entities::{AnswerTotals, Statistics, StatisticsLine};
use crate::domains::statistics::service::StatisticsService;
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::constants::{STATISTICS_DAYS, STATISTICS_DAYS_MAX};
use crate::shared::errors::{DomainError, DomainResult};

pub const READ_STATISTICS: &str = "read_statistics";

#[async_trait]
impl Extension for StatisticsService {
    async fn offer(&self, turn: &ExtensionTurn<'_>) -> DomainResult<Offer> {
        let mut offer = Offer::default();
        if turn.tools && is_allowed(turn) {
            offer.tools.push(spec());
        }
        Ok(offer)
    }

    async fn call(
        &self,
        turn: &ExtensionTurn<'_>,
        name: &str,
        arguments: &Value,
    ) -> Option<DomainResult<Value>> {
        (name == READ_STATISTICS).then_some(())?;
        Some(self.read(turn, arguments).await)
    }
}

impl StatisticsService {
    async fn read(&self, turn: &ExtensionTurn<'_>, arguments: &Value) -> DomainResult<Value> {
        if !is_allowed(turn) {
            return Err(DomainError::validation(
                "This chat may not read statistics.",
            ));
        }
        let days = match &arguments["days"] {
            Value::Null => STATISTICS_DAYS,
            value => value
                .as_u64()
                .and_then(|days| days.try_into().ok())
                .ok_or_else(|| DomainError::validation("days must be a number."))?,
        };
        Ok(answer(days, &self.get(turn.actor, days).await?))
    }
}

/// Whoever works on a task gets none: the numbers name chats and personas beyond its own.
fn is_allowed(turn: &ExtensionTurn<'_>) -> bool {
    turn.settings.switches().statistics && turn.chat.caller_chat_id().is_none()
}

fn answer(days: u32, statistics: &Statistics) -> Value {
    let lines = |lines: &[StatisticsLine], unnamed: &str| -> Vec<Value> {
        let line = |line: &StatisticsLine| {
            let mut value = totals(&line.totals);
            value["name"] = json!(line.name.as_deref().unwrap_or(unnamed));
            value
        };
        lines.iter().map(line).collect()
    };
    let tools: Vec<Value> = statistics
        .tools
        .iter()
        .map(|tool| json!({"name": tool.name, "calls": tool.calls, "failed": tool.failed}))
        .collect();
    let chats: Vec<Value> = statistics
        .full_chats
        .iter()
        .map(|chat| {
            json!({
                "chat_id": chat.id.to_string(),
                "title": chat.title,
                "tokens": chat.tokens,
                "context_window": chat.window,
            })
        })
        .collect();
    json!({
        "days": days,
        "all": totals(&statistics.all),
        "models": lines(&statistics.models, "unknown"),
        "assistants_and_agents": lines(&statistics.personas, "unknown"),
        "on_tasks_handed_over": lines(&statistics.specialists, "unknown"),
        "tools": tools,
        "chats_close_to_their_limit": chats,
    })
}

fn totals(totals: &AnswerTotals) -> Value {
    json!({
        "answers": totals.answers,
        "failed": totals.failed,
        "average_ms": totals.average_ms(),
        "slowest_ms": totals.slowest_ms,
        "input_tokens": totals.input_tokens,
        "output_tokens": totals.output_tokens,
        "cost_usd": totals.cost,
    })
}

fn spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(READ_STATISTICS),
        description: "Read how fast, costly, and reliable the user's answers were, by model, \
                      assistant or agent, and tool, and which chats are close to the \
                      limit of their model. Costs are only those that are known."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "days": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": STATISTICS_DAYS_MAX,
                    "description": format!("How many days back. {STATISTICS_DAYS} unless given.")
                }
            },
            "additionalProperties": false
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{DateTime, Utc};

    use super::*;
    use crate::domains::chat::{Chat, RunMode};
    use crate::domains::settings::{Switches, UserSettings};
    use crate::domains::statistics::entities::{AnswerGroup, FullChat, ToolCalls};
    use crate::domains::statistics::ports::StatisticsRepository;
    use crate::shared::ids::{PersonaId, UserId};
    use crate::testing::{FixedClock, actor};

    struct Stored;

    #[async_trait]
    impl StatisticsRepository for Stored {
        async fn answers(&self, _: UserId, _: DateTime<Utc>) -> DomainResult<Vec<AnswerGroup>> {
            let totals = AnswerTotals {
                answers: 2,
                ..AnswerTotals::default()
            };
            Ok(vec![AnswerGroup {
                model: Some("small".to_owned()),
                persona: (PersonaId::first(actor().user_id), "Work".to_owned()),
                delegated: false,
                totals,
            }])
        }

        async fn tool_calls(
            &self,
            _: UserId,
            _: DateTime<Utc>,
            _: u32,
        ) -> DomainResult<Vec<ToolCalls>> {
            Ok(Vec::new())
        }

        async fn full_chats(
            &self,
            _: UserId,
            _: DateTime<Utc>,
            _: u32,
            _: u32,
        ) -> DomainResult<Vec<FullChat>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn models_read_the_numbers_only_when_the_user_wants_it() {
        let service = StatisticsService::new(Arc::new(Stored), Arc::new(FixedClock::default()));
        let actor = actor();
        let now = Utc::now();
        let chat = Chat::create(actor.user_id, PersonaId::first(actor.user_id), now);
        let mut parts =
            Chat::create(actor.user_id, PersonaId::first(actor.user_id), now).to_parts();
        parts.caller_chat_id = Some(chat.id());
        let delegated = Chat::restore(parts);
        let off = UserSettings::empty(actor.user_id, now);
        let switches = Switches {
            statistics: true,
            ..Switches::default()
        };
        let on = off.clone().with_switches(switches, now);
        for (chat, settings, allowed) in [
            (&chat, &off, false),
            (&chat, &on, true),
            (&delegated, &on, false),
        ] {
            let turn = ExtensionTurn {
                actor: &actor,
                chat,
                settings,
                tools: true,
                mode: RunMode::Interactive,
                runs: None,
            };
            let offer = service.offer(&turn).await.unwrap();
            assert_eq!(offer.tools.len(), usize::from(allowed));
            let read = service.call(&turn, READ_STATISTICS, &json!({})).await;
            let read = read.expect("its own tool");
            assert_eq!(read.is_ok(), allowed);
            if let Ok(value) = read {
                assert_eq!(value["days"], STATISTICS_DAYS);
                assert_eq!(value["models"][0]["name"], "small");
                assert_eq!(value["assistants_and_agents"][0]["name"], "Work");
                let wrong = json!({"days": 0});
                let refused = service.call(&turn, READ_STATISTICS, &wrong).await;
                assert!(refused.expect("its own tool").is_err());
            }
            assert!(
                service
                    .call(&turn, "search_chats", &json!({}))
                    .await
                    .is_none()
            );
        }
    }
}
