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
            "SELECT a.model, a.project_id, p.name AS project, a.delegated, a.answers, a.failed, \
               a.timed, a.total_ms, a.slowest_ms, a.input_tokens, a.output_tokens, a.cost \
             FROM (SELECT m.details->>'requested_model' AS model, c.project_id, \
                 c.caller_chat_id IS NOT NULL AS delegated, count(*) AS answers, \
                 count(*) FILTER (WHERE m.status IN ('error', 'refused')) AS failed, \
                 count(m.details->>'total_ms') AS timed, \
                 COALESCE(sum((m.details->>'total_ms')::bigint), 0)::bigint AS total_ms, \
                 COALESCE(max((m.details->>'total_ms')::bigint), 0) AS slowest_ms, \
                 COALESCE(sum((m.usage->>'input_tokens')::bigint), 0)::bigint AS input_tokens, \
                 COALESCE(sum((m.usage->>'output_tokens')::bigint), 0)::bigint AS output_tokens, \
                 COALESCE(sum((m.details->>'cost')::float8), 0) AS cost \
               FROM messages m JOIN chats c ON c.id = m.chat_id \
               WHERE c.user_id = $1 AND m.role = 'assistant' AND m.status <> 'streaming' \
                 AND m.created_at >= $2 \
               GROUP BY 1, 2, 3) a \
             LEFT JOIN projects p ON p.id = a.project_id",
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
             SELECT call.part->>'alias' AS name, count(*) AS calls, \
               count(*) FILTER (WHERE result.part->>'status' IN ('error', 'timeout')) AS failed \
             FROM parts call JOIN parts result ON result.part->>'call_id' = call.part->>'id' \
             WHERE call.part->>'type' = 'tool_call' AND result.part->>'type' = 'tool_result' \
             GROUP BY 1 ORDER BY failed DESC, calls DESC, name LIMIT $3",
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
