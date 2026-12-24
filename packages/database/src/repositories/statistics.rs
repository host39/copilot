//! `StatisticsRepository` on Postgres: sums over what each answer keeps.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{AnswerGroup, DomainResult, FullChat, StatisticsRepository, ToolCalls, UserId};
use copilot_records::rows::{AnswerGroupRow, FullChatRow, ToolCallsRow};

use crate::repositories::store::{PgStore, failed};

#[async_trait]
impl StatisticsRepository for PgStore {
    async fn answers(&self, user: UserId, since: DateTime<Utc>) -> DomainResult<Vec<AnswerGroup>> {
        let rows: Vec<AnswerGroupRow> = sqlx::query_as(
            "WITH counted AS ( \
               SELECT m.chat_id, m.details->>'requested_model' AS model, count(*) AS answers, \
                 count(*) FILTER (WHERE m.status IN ('error', 'refused')) AS failed, \
                 count(m.details->>'total_ms') AS timed, \
                 sum((m.details->>'total_ms')::bigint) AS total_ms, \
                 max((m.details->>'total_ms')::bigint) AS slowest_ms, \
                 sum((m.usage->>'input_tokens')::bigint) AS input_tokens, \
                 sum((m.usage->>'output_tokens')::bigint) AS output_tokens, \
                 sum((m.details->>'cost')::float8) AS cost \
               FROM messages m WHERE m.user_id = $1 AND m.role = 'assistant' \
                 AND m.status <> 'streaming' AND m.created_at >= $2 GROUP BY 1, 2 \
               UNION ALL \
               SELECT c.id, past.model, past.answers, past.failed, past.timed, past.total_ms, \
                 past.slowest_ms, past.input_tokens, past.output_tokens, past.cost \
               FROM chats c CROSS JOIN LATERAL jsonb_to_recordset(c.past_answers) \
                 AS past (at timestamptz, model text, answers bigint, failed bigint, \
                   timed bigint, total_ms bigint, slowest_ms bigint, input_tokens bigint, \
                   output_tokens bigint, cost float8) \
               WHERE c.user_id = $1 AND past.at >= $2) \
             SELECT a.model, c.persona_id, p.name AS persona, \
               c.caller_chat_id IS NOT NULL AS delegated, sum(a.answers)::bigint AS answers, \
               sum(a.failed)::bigint AS failed, sum(a.timed)::bigint AS timed, \
               COALESCE(sum(a.total_ms), 0)::bigint AS total_ms, \
               COALESCE(max(a.slowest_ms), 0) AS slowest_ms, \
               COALESCE(sum(a.input_tokens), 0)::bigint AS input_tokens, \
               COALESCE(sum(a.output_tokens), 0)::bigint AS output_tokens, \
               COALESCE(sum(a.cost), 0) AS cost \
             FROM counted a JOIN chats c ON c.id = a.chat_id \
             JOIN personas p ON p.id = c.persona_id GROUP BY 1, 2, 3, 4",
        )
        .bind(user.uuid())
        .bind(since)
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.statistics.answers.failed"))?;
        Ok(rows.into_iter().map(AnswerGroup::from).collect())
    }

    async fn tool_calls(
        &self,
        user: UserId,
        since: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ToolCalls>> {
        let rows: Vec<ToolCallsRow> = sqlx::query_as(
            "WITH parts AS MATERIALIZED (SELECT part FROM chats c \
                 JOIN messages m ON m.chat_id = c.id \
                 CROSS JOIN LATERAL jsonb_array_elements(m.parts) part \
               WHERE c.user_id = $1 AND m.role <> 'user' AND m.created_at >= $2 \
                 AND part->>'type' IN ('tool_call', 'tool_result')) \
             SELECT name, sum(calls)::bigint AS calls, sum(failed)::bigint AS failed FROM ( \
               SELECT call.part->>'alias' AS name, count(*) AS calls, \
                 count(*) FILTER (WHERE result.part->>'status' IN ('error', 'timeout')) AS failed \
               FROM parts call JOIN parts result ON result.part->>'call_id' = call.part->>'id' \
               WHERE call.part->>'type' = 'tool_call' AND result.part->>'type' = 'tool_result' \
               GROUP BY 1 \
               UNION ALL \
               SELECT past.name, past.calls, past.failed FROM chats c \
               CROSS JOIN LATERAL jsonb_to_recordset(c.past_calls) \
                 AS past (at timestamptz, name text, calls bigint, failed bigint) \
               WHERE c.user_id = $1 AND past.at >= $2) counted \
             GROUP BY name ORDER BY failed DESC, calls DESC, name LIMIT $3",
        )
        .bind(user.uuid())
        .bind(since)
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.statistics.tool-calls.failed"))?;
        Ok(rows.into_iter().map(ToolCalls::from).collect())
    }

    async fn full_chats(
        &self,
        user: UserId,
        since: DateTime<Utc>,
        percent: u32,
        limit: u32,
    ) -> DomainResult<Vec<FullChat>> {
        let rows: Vec<FullChatRow> = sqlx::query_as(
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
        Ok(rows.into_iter().map(FullChat::from).collect())
    }
}
