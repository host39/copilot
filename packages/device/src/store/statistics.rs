//! Sums over what each answer keeps.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{AnswerGroup, DomainResult, FullChat, StatisticsRepository, ToolCalls, UserId};
use copilot_records::rows::{AnswerGroupRow, FullChatRow, ToolCallsRow};
use rusqlite::params;

use crate::store::Store;
use crate::store::db::time;

#[async_trait]
impl StatisticsRepository for Store {
    async fn answers(&self, _user: UserId, since: DateTime<Utc>) -> DomainResult<Vec<AnswerGroup>> {
        let rows: Vec<AnswerGroupRow> = self
            .read("device.statistics.answers.failed", move |db| {
                db.all(
                    "WITH counted AS ( \
                       SELECT m.chat_id, m.details->>'requested_model' AS model, 1 AS answers, \
                         m.status IN ('error', 'refused') AS failed, \
                         m.details->>'total_ms' IS NOT NULL AS timed, \
                         m.details->>'total_ms' AS total_ms, \
                         m.details->>'total_ms' AS slowest_ms, \
                         m.usage->>'input_tokens' AS input_tokens, \
                         m.usage->>'output_tokens' AS output_tokens, m.details->>'cost' AS cost \
                       FROM messages m WHERE m.role = 'assistant' AND m.status <> 'streaming' \
                         AND m.created_at >= ?1 \
                       UNION ALL \
                       SELECT c.id, past.value->>'model', past.value->>'answers', \
                         past.value->>'failed', past.value->>'timed', past.value->>'total_ms', \
                         past.value->>'slowest_ms', past.value->>'input_tokens', \
                         past.value->>'output_tokens', past.value->>'cost' \
                       FROM chats c, json_each(c.past_answers) past \
                       WHERE past.value->>'at' >= ?1) \
                     SELECT a.model, c.persona_id, p.name AS persona, \
                       c.caller_chat_id IS NOT NULL AS \"delegated [boolean]\", \
                       sum(a.answers) AS answers, sum(a.failed) AS failed, sum(a.timed) AS timed, \
                       COALESCE(sum(a.total_ms), 0) AS total_ms, \
                       COALESCE(max(a.slowest_ms), 0) AS slowest_ms, \
                       COALESCE(sum(a.input_tokens), 0) AS input_tokens, \
                       COALESCE(sum(a.output_tokens), 0) AS output_tokens, \
                       COALESCE(sum(a.cost), 0) AS cost \
                     FROM counted a JOIN chats c ON c.id = a.chat_id \
                     JOIN personas p ON p.id = c.persona_id GROUP BY 1, 2, 3, 4",
                    [time(since)],
                )
            })
            .await?;
        Ok(rows.into_iter().map(AnswerGroup::from).collect())
    }

    async fn tool_calls(
        &self,
        _user: UserId,
        since: DateTime<Utc>,
        limit: u32,
    ) -> DomainResult<Vec<ToolCalls>> {
        let rows: Vec<ToolCallsRow> = self
            .read("device.statistics.tool-calls.failed", move |db| {
                db.all(
                    "WITH parts AS MATERIALIZED (SELECT part.value->>'type' AS type, \
                         part.value->>'id' AS id, part.value->>'call_id' AS call_id, \
                         part.value->>'alias' AS name, part.value->>'status' AS status \
                       FROM messages m, json_each(m.parts) part \
                       WHERE m.role <> 'user' AND m.created_at >= ?1) \
                     SELECT name, sum(calls) AS calls, sum(failed) AS failed FROM ( \
                       SELECT call.name, 1 AS calls, \
                         result.status IN ('error', 'timeout') AS failed \
                       FROM parts call JOIN parts result ON result.call_id = call.id \
                       WHERE call.type = 'tool_call' AND result.type = 'tool_result' \
                       UNION ALL \
                       SELECT past.value->>'name', past.value->>'calls', past.value->>'failed' \
                       FROM chats c, json_each(c.past_calls) past \
                       WHERE past.value->>'at' >= ?1) \
                     GROUP BY name ORDER BY failed DESC, calls DESC, name LIMIT ?2",
                    params![time(since), limit],
                )
            })
            .await?;
        Ok(rows.into_iter().map(ToolCalls::from).collect())
    }

    async fn full_chats(
        &self,
        _user: UserId,
        since: DateTime<Utc>,
        percent: u32,
        limit: u32,
    ) -> DomainResult<Vec<FullChat>> {
        let rows: Vec<FullChatRow> = self
            .read("device.statistics.full-chats.failed", move |db| {
                db.all(
                    "WITH last AS (SELECT c.id, c.title, (SELECT m.id FROM messages m \
                         WHERE m.chat_id = c.id AND m.role = 'assistant' \
                         AND m.usage->>'input_tokens' IS NOT NULL \
                         ORDER BY m.seq DESC, m.id DESC LIMIT 1) AS message FROM chats c), \
                     sizes AS (SELECT last.id, last.title, o.context_window, \
                         (m.usage->>'input_tokens') \
                           + COALESCE(m.usage->>'output_tokens', 0) AS tokens \
                       FROM last JOIN messages m ON m.id = last.message \
                       JOIN models o ON o.id = m.model_id \
                       WHERE m.created_at >= ?1 AND o.context_window > 0) \
                     SELECT id, title, tokens, context_window FROM sizes \
                     WHERE tokens * 100 >= context_window * ?2 \
                     ORDER BY CAST(tokens AS REAL) / context_window DESC, id LIMIT ?3",
                    params![time(since), percent, limit],
                )
            })
            .await?;
        Ok(rows.into_iter().map(FullChat::from).collect())
    }
}
