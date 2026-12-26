//! Statistics over current and expired messages. Numeric token counters are queryable.
//! Names, timing details and tool results are opened only in this account's snapshot.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    AnswerGroup, AnswerTotals, DomainResult, FullChat, PersonaId, StatisticsRepository, ToolCalls,
    UserId,
};
use copilot_records::rows::{FullChatRow, ToolCallsRow};
use copilot_records::{DetailsRecord, PartRecord, UsageRecord};
use futures_util::TryStreamExt;
use serde::Deserialize;
use sqlx::types::Json;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};

const SNAPSHOT: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";

#[derive(sqlx::FromRow)]
struct Answer {
    id: Uuid,
    persona_id: Uuid,
    persona: Vec<u8>,
    delegated: bool,
    failed: bool,
    usage: Option<Json<UsageRecord>>,
    details: Option<Vec<u8>>,
}

#[derive(Deserialize)]
struct Earlier {
    at: DateTime<Utc>,
    model: Option<String>,
    answers: u64,
    failed: u64,
    timed: u64,
    total_ms: u64,
    slowest_ms: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost: f64,
}

#[derive(Deserialize)]
struct EarlierCalls {
    at: DateTime<Utc>,
    #[serde(flatten)]
    calls: ToolCallsRow,
}

#[async_trait]
impl StatisticsRepository for PgStore {
    async fn answers(&self, user: UserId, since: DateTime<Utc>) -> DomainResult<Vec<AnswerGroup>> {
        let key = "database.statistics.answers.failed";
        let mut tx = self
            .pool()
            .begin_with(SNAPSHOT)
            .await
            .map_err(failed(key))?;
        let mut groups = BTreeMap::new();
        let mut add = |id: Uuid,
                       name: &[u8],
                       delegated: bool,
                       model: Option<String>,
                       totals: AnswerTotals|
         -> DomainResult<()> {
            let group = groups.entry((id, delegated, model));
            let group = match group {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let name = self.content(user, "personas", id).open("name", name)?;
                    let model = entry.key().2.clone();
                    entry.insert(AnswerGroup {
                        model,
                        persona: (PersonaId::new(id), name),
                        delegated,
                        totals: AnswerTotals::default(),
                    })
                }
            };
            group.totals.add(&totals);
            Ok(())
        };
        let mut rows = sqlx::query_as::<_, Answer>(
            "SELECT m.id, c.persona_id, p.name AS persona, c.caller_chat_id IS NOT NULL AS delegated, \
             m.status IN ('error','refused') AS failed, m.usage, m.details \
             FROM messages m JOIN chats c ON c.id = m.chat_id JOIN personas p ON p.id = c.persona_id \
             WHERE m.user_id = $1 AND c.user_id = $1 AND p.user_id = $1 AND m.role = 'assistant' \
             AND m.status <> 'streaming' AND m.created_at >= $2"
        ).bind(user.uuid()).bind(since).fetch(&mut *tx);
        while let Some(row) = rows.try_next().await.map_err(failed(key))? {
            let details: Option<DetailsRecord> = row
                .details
                .map(|value| {
                    self.content(user, "messages", row.id)
                        .open_json("details", &value)
                })
                .transpose()?;
            let time = details.as_ref().and_then(|d| d.total_ms);
            let ms = u64::from(time.unwrap_or_default());
            let usage = row.usage.map(|usage| usage.0);
            let totals = AnswerTotals {
                answers: 1,
                failed: row.failed.into(),
                timed: time.is_some().into(),
                total_ms: ms,
                slowest_ms: ms,
                input_tokens: u64::from(
                    usage
                        .and_then(|usage| usage.input_tokens)
                        .unwrap_or_default(),
                ),
                output_tokens: u64::from(
                    usage
                        .and_then(|usage| usage.output_tokens)
                        .unwrap_or_default(),
                ),
                cost: details.as_ref().and_then(|d| d.cost).unwrap_or_default(),
            };
            add(
                row.persona_id,
                &row.persona,
                row.delegated,
                details.and_then(|d| d.requested_model),
                totals,
            )?;
        }
        drop(rows);
        let mut rows = sqlx::query_as::<_, (Uuid, Uuid, Vec<u8>, bool, Vec<u8>)>(
            "SELECT c.id, c.persona_id, p.name, c.caller_chat_id IS NOT NULL, c.past_answers \
             FROM chats c JOIN personas p ON p.id = c.persona_id WHERE c.user_id = $1 AND p.user_id = $1"
        ).bind(user.uuid()).fetch(&mut *tx);
        while let Some((id, persona, name, delegated, sealed)) =
            rows.try_next().await.map_err(failed(key))?
        {
            let earlier: Vec<Earlier> = self
                .content(user, "chats", id)
                .open_json("past_answers", &sealed)?;
            for day in earlier.into_iter().filter(|day| day.at >= since) {
                add(
                    persona,
                    &name,
                    delegated,
                    day.model,
                    AnswerTotals {
                        answers: day.answers,
                        failed: day.failed,
                        timed: day.timed,
                        total_ms: day.total_ms,
                        slowest_ms: day.slowest_ms,
                        input_tokens: day.input_tokens,
                        output_tokens: day.output_tokens,
                        cost: day.cost,
                    },
                )?;
            }
        }
        drop(rows);
        tx.commit().await.map_err(failed(key))?;
        Ok(groups.into_values().collect())
    }

    async fn tool_calls(
        &self,
        user: UserId,
        since: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ToolCalls>> {
        let key = "database.statistics.tool-calls.failed";
        let mut tx = self
            .pool()
            .begin_with(SNAPSHOT)
            .await
            .map_err(failed(key))?;
        let mut totals: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        let mut rows = sqlx::query_as::<_, (Uuid, Uuid, Vec<u8>)>(
            "SELECT chat_id, id, parts FROM messages WHERE user_id = $1 AND role <> 'user' \
             AND created_at >= $2 ORDER BY chat_id, seq",
        )
        .bind(user.uuid())
        .bind(since)
        .fetch(&mut *tx);
        let mut pending = HashMap::new();
        let mut current = None;
        while let Some((chat, id, bytes)) = rows.try_next().await.map_err(failed(key))? {
            if current != Some(chat) {
                pending.clear();
                current = Some(chat);
            }
            let parts: Vec<PartRecord> = self
                .content(user, "messages", id)
                .open_json("parts", &bytes)?;
            for part in parts {
                match part {
                    PartRecord::ToolCall { id, alias, .. } => {
                        pending.insert(id, alias);
                    }
                    PartRecord::ToolResult {
                        call_id, status, ..
                    } => {
                        if let Some(name) = pending.remove(&call_id) {
                            let entry = totals.entry(name).or_default();
                            entry.0 += 1;
                            entry.1 += u64::from(matches!(status.as_str(), "error" | "timeout"));
                        }
                    }
                    _ => {}
                }
            }
        }
        drop(rows);
        let mut rows = sqlx::query_as::<_, (Uuid, Vec<u8>)>(
            "SELECT id, past_calls FROM chats WHERE user_id = $1",
        )
        .bind(user.uuid())
        .fetch(&mut *tx);
        while let Some((id, sealed)) = rows.try_next().await.map_err(failed(key))? {
            let earlier: Vec<EarlierCalls> = self
                .content(user, "chats", id)
                .open_json("past_calls", &sealed)?;
            for day in earlier.into_iter().filter(|day| day.at >= since) {
                let calls = ToolCalls::from(day.calls);
                let entry = totals.entry(calls.name).or_default();
                entry.0 += calls.calls;
                entry.1 += calls.failed;
            }
        }
        drop(rows);
        tx.commit().await.map_err(failed(key))?;
        let mut calls: Vec<_> = totals
            .into_iter()
            .map(|(name, (calls, failed))| ToolCalls {
                name,
                calls,
                failed,
            })
            .collect();
        calls.sort_by_key(|tool| Reverse((tool.failed, tool.calls)));
        calls.truncate(limit as usize);
        Ok(calls)
    }

    async fn full_chats(
        &self,
        user: UserId,
        since: DateTime<Utc>,
        percent: u32,
        limit: u32,
    ) -> DomainResult<Vec<FullChat>> {
        let rows: Vec<FullChatRow<Vec<u8>>> = sqlx::query_as(
            "SELECT c.id, c.title, last.tokens, o.context_window::bigint AS context_window \
             FROM chats c \
             CROSS JOIN LATERAL (SELECT m.model_id, m.created_at, \
                 (m.usage->>'input_tokens')::bigint \
                   + COALESCE((m.usage->>'output_tokens')::bigint, 0) AS tokens \
               FROM messages m WHERE m.chat_id = c.id AND m.role = 'assistant' \
                 AND m.usage->>'input_tokens' IS NOT NULL \
               ORDER BY m.seq DESC LIMIT 1) last \
             JOIN models o ON o.id = last.model_id \
             WHERE c.user_id = $1 AND last.created_at >= $2 AND o.context_window > 0 \
               AND last.tokens * 100 >= o.context_window::bigint * $3 \
             ORDER BY last.tokens::float8 / o.context_window DESC, c.id LIMIT $4",
        )
        .bind(user.uuid())
        .bind(since)
        .bind(i64::from(percent))
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.statistics.full-chats.failed"))?;
        rows.into_iter()
            .map(|row| {
                let title = self
                    .content(user, "chats", row.id)
                    .open("title", &row.title)?;
                Ok(FullChat::from(FullChatRow {
                    title,
                    id: row.id,
                    tokens: row.tokens,
                    context_window: row.context_window,
                }))
            })
            .collect()
    }
}
