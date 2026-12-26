//! `ScheduleRepository` on Postgres (`schedules`). It reads Copilot's tables only: the owners'
//! accounts come from rsauth through core's `Accounts` port. User writes and the
//! scheduler's writes never undo each other: `update` writes settings only, `reschedule` writes
//! the rule and the on/off state only while the scheduler's columns still hold what the caller
//! read, `advance` claims a fire by compare-and-set, and `record` applies `Schedule::recorded`
//! to the row under a row lock.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    ChatId, DomainResult, ModelId, PersonaId, ReasoningLevel, RunRecord, RunStatus, Schedule,
    ScheduleId, ScheduleQuery, ScheduleRepository, UserId,
};
use copilot_records::rows::{ScheduleRow, schedule_review};
use uuid::Uuid;

use crate::repositories::encryption::changeable;
use crate::repositories::store::{PgStore, failed};

const COLUMNS: &str = "s.created_at, s.updated_at, s.next_run_at, s.last_run_at, \
     s.consecutive_failures, s.id, s.user_id, s.persona_id, s.model_id, s.source_chat_id, \
     s.enabled, s.name, s.cron, s.timezone, s.prompt, s.reasoning, s.on_ask, \
     s.on_missed, s.created_by, s.last_status, s.last_error, s.disabled_reason, \
     s.review";

/// An `integer` count column.
fn count(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

impl PgStore {
    fn open_schedule(&self, row: ScheduleRow<Vec<u8>>) -> DomainResult<Schedule> {
        let field = self.content(UserId::new(row.user_id), "schedules", row.id);
        row.try_map_text(|column, sealed| field.open(column, &sealed))?
            .try_into()
    }

    fn protect_schedule(&self, schedule: &Schedule) -> DomainResult<ScheduleRow<Vec<u8>>> {
        let field = self.content(schedule.user_id(), "schedules", schedule.id().uuid());
        ScheduleRow::from(schedule).try_map_text(|column, text| field.seal(column, &text))
    }
}

#[async_trait]
impl ScheduleRepository for PgStore {
    async fn list(&self, user: UserId, query: ScheduleQuery) -> DomainResult<Vec<Schedule>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM schedules s WHERE s.user_id = $1 \
             AND ($2::uuid IS NULL OR s.persona_id = $2) \
             AND ($3::text IS NULL OR s.created_by = $3) \
             ORDER BY s.created_at, s.id"
        );
        let rows: Vec<ScheduleRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(query.persona.map(PersonaId::uuid))
            .bind(query.created_by.map(|by| by.as_str()))
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.schedules.list.failed"))?;
        rows.into_iter()
            .map(|row| self.open_schedule(row))
            .collect()
    }

    async fn get(&self, user: UserId, id: ScheduleId) -> DomainResult<Option<Schedule>> {
        let sql = format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = $1 AND s.user_id = $2");
        let row: Option<ScheduleRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.schedules.get.failed"))?;
        row.map(|row| self.open_schedule(row)).transpose()
    }

    async fn insert(&self, schedule: &Schedule) -> DomainResult<()> {
        let fields = self.protect_schedule(schedule)?;
        sqlx::query(
            "INSERT INTO schedules (created_at, updated_at, next_run_at, last_run_at, \
             consecutive_failures, id, user_id, persona_id, model_id, source_chat_id, enabled, \
             name, cron, timezone, prompt, reasoning, on_ask, on_missed, \
             created_by, last_status, last_error, disabled_reason, review) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, \
             $18, $19, $20, $21, $22, $23)",
        )
        .bind(schedule.created_at())
        .bind(schedule.updated_at())
        .bind(schedule.next_run_at())
        .bind(schedule.last_run_at())
        .bind(count(schedule.consecutive_failures()))
        .bind(schedule.id().uuid())
        .bind(schedule.user_id().uuid())
        .bind(schedule.persona_id().uuid())
        .bind(schedule.model_id().map(ModelId::uuid))
        .bind(schedule.source_chat_id().map(ChatId::uuid))
        .bind(schedule.enabled())
        .bind(fields.name)
        .bind(fields.cron)
        .bind(fields.timezone)
        .bind(fields.prompt)
        .bind(schedule.reasoning().map(ReasoningLevel::as_str))
        .bind(schedule.on_ask().as_str())
        .bind(schedule.on_missed().as_str())
        .bind(schedule.created_by().as_str())
        .bind(schedule.last_status().map(|status| status.as_str()))
        .bind(fields.last_error)
        .bind(fields.disabled_reason)
        .bind(schedule_review(schedule))
        .execute(self.pool())
        .await
        .map_err(failed("database.schedules.insert.failed"))?;
        Ok(())
    }

    async fn update(&self, schedule: &Schedule) -> DomainResult<()> {
        let field = self.content(schedule.user_id(), "schedules", schedule.id().uuid());
        sqlx::query(
            "UPDATE schedules SET updated_at = $3, model_id = $4, name = $5, prompt = $6, \
             reasoning = $7, on_ask = $8, on_missed = $9, review = $10 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(schedule.id().uuid())
        .bind(schedule.user_id().uuid())
        .bind(schedule.updated_at())
        .bind(schedule.model_id().map(ModelId::uuid))
        .bind(field.seal("name", schedule.name())?)
        .bind(field.seal("prompt", schedule.prompt())?)
        .bind(schedule.reasoning().map(ReasoningLevel::as_str))
        .bind(schedule.on_ask().as_str())
        .bind(schedule.on_missed().as_str())
        .bind(schedule_review(schedule))
        .execute(self.pool())
        .await
        .map_err(failed("database.schedules.update.failed"))?;
        Ok(())
    }

    async fn reschedule(&self, schedule: &Schedule, read: &Schedule) -> DomainResult<bool> {
        let fields = self.protect_schedule(schedule)?;
        let updated = sqlx::query(
            "UPDATE schedules SET updated_at = $3, model_id = $4, name = $5, prompt = $6, \
             reasoning = $7, on_ask = $8, cron = $9, timezone = $10, \
             enabled = $11, next_run_at = $12, consecutive_failures = $13, \
             disabled_reason = $14, on_missed = $15, review = $19 \
             WHERE id = $1 AND user_id = $2 AND enabled = $16 \
             AND next_run_at IS NOT DISTINCT FROM $17 AND consecutive_failures = $18",
        )
        .bind(schedule.id().uuid())
        .bind(schedule.user_id().uuid())
        .bind(schedule.updated_at())
        .bind(schedule.model_id().map(ModelId::uuid))
        .bind(fields.name)
        .bind(fields.prompt)
        .bind(schedule.reasoning().map(ReasoningLevel::as_str))
        .bind(schedule.on_ask().as_str())
        .bind(fields.cron)
        .bind(fields.timezone)
        .bind(schedule.enabled())
        .bind(schedule.next_run_at())
        .bind(count(schedule.consecutive_failures()))
        .bind(fields.disabled_reason)
        .bind(schedule.on_missed().as_str())
        .bind(read.enabled())
        .bind(read.next_run_at())
        .bind(count(read.consecutive_failures()))
        .bind(schedule_review(schedule))
        .execute(self.pool())
        .await
        .map_err(failed("database.schedules.reschedule.failed"))?
        .rows_affected();
        Ok(updated > 0)
    }

    async fn delete(&self, user: UserId, id: ScheduleId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM schedules WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.schedules.delete.failed"))?
            .rows_affected();
        Ok(deleted > 0)
    }

    async fn count_enabled(&self, user: UserId) -> DomainResult<u32> {
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM schedules WHERE user_id = $1 AND enabled")
                .bind(user.uuid())
                .fetch_one(self.pool())
                .await
                .map_err(failed("database.schedules.count.failed"))?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    async fn due(
        &self,
        now: DateTime<Utc>,
        limit: u32,
        busy: &[UserId],
        skip: &[UserId],
    ) -> DomainResult<Vec<Schedule>> {
        // The partial index on `next_run_at` (where `enabled`) finds the candidates. `turn`
        // numbers each owner's due schedules, oldest first, so owners take turns; the owners in
        // `busy` come after everyone else, and those in `skip` are left out.
        // While a device seals an account, its schedules do not run.
        let changeable = changeable!("s");
        let sql = format!(
            "SELECT {COLUMNS} FROM ( \
               SELECT s.*, \
                 ROW_NUMBER() OVER (PARTITION BY s.user_id ORDER BY s.next_run_at, s.id) AS turn \
               FROM schedules s \
               WHERE s.enabled AND s.next_run_at <= $1 AND NOT (s.user_id = ANY($4)) \
               AND {changeable} \
             ) s \
             ORDER BY s.user_id = ANY($3), s.turn, s.next_run_at, s.id LIMIT $2"
        );
        let ids =
            |users: &[UserId]| -> Vec<Uuid> { users.iter().map(|user| user.uuid()).collect() };
        let rows: Vec<ScheduleRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(now)
            .bind(i64::from(limit))
            .bind(ids(busy))
            .bind(ids(skip))
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.schedules.due.failed"))?;
        rows.into_iter()
            .map(|row| self.open_schedule(row))
            .collect()
    }

    async fn advance(
        &self,
        id: ScheduleId,
        expected: DateTime<Utc>,
        next: DateTime<Utc>,
        at: DateTime<Utc>,
        status: RunStatus,
    ) -> DomainResult<bool> {
        let claimed = sqlx::query(concat!(
            "UPDATE schedules s SET next_run_at = $3, last_run_at = $4, last_status = $5, \
             last_error = NULL WHERE id = $1 AND enabled AND next_run_at = $2 AND ",
            changeable!("s")
        ))
        .bind(id.uuid())
        .bind(expected)
        .bind(next)
        .bind(at)
        .bind(status.as_str())
        .execute(self.pool())
        .await
        .map_err(failed("database.schedules.advance.failed"))?
        .rows_affected();
        Ok(claimed > 0)
    }

    async fn abandoned(&self, before: DateTime<Utc>) -> DomainResult<Vec<Schedule>> {
        let changeable = changeable!("s");
        let sql = format!(
            "SELECT {COLUMNS} FROM schedules s \
             WHERE s.last_status = 'running' AND s.last_run_at < $1 AND {changeable}"
        );
        let rows: Vec<ScheduleRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(before)
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.schedules.abandoned.failed"))?;
        rows.into_iter()
            .map(|row| self.open_schedule(row))
            .collect()
    }

    async fn record(&self, id: ScheduleId, outcome: &RunRecord) -> DomainResult<bool> {
        let key = "database.schedules.record.failed";
        let mut tx = self.pool().begin().await.map_err(failed(key))?;
        // The row lock makes the read and the write one step: a user's change waits.
        let sql = format!("SELECT {COLUMNS} FROM schedules s WHERE s.id = $1 FOR UPDATE");
        let row: Option<ScheduleRow<Vec<u8>>> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(failed(key))?;
        let Some(row) = row else {
            // Deleted meanwhile: nothing to record.
            return Ok(false);
        };
        let stored = self.open_schedule(row)?;
        if !stored.takes(outcome) {
            // A later run, or a decision recorded already: nothing to change.
            return Ok(false);
        }
        let recorded = stored.recorded(outcome);
        let field = self.content(recorded.user_id(), "schedules", id.uuid());
        sqlx::query(
            "UPDATE schedules SET last_run_at = $2, last_status = $3, last_error = $4, \
             consecutive_failures = $5, enabled = $6, next_run_at = $7, disabled_reason = $8 \
             WHERE id = $1",
        )
        .bind(id.uuid())
        .bind(recorded.last_run_at())
        .bind(recorded.last_status().map(RunStatus::as_str))
        .bind(
            recorded
                .last_error()
                .map(|text| field.seal("last_error", text))
                .transpose()?,
        )
        .bind(count(recorded.consecutive_failures()))
        .bind(recorded.enabled())
        .bind(recorded.next_run_at())
        .bind(
            recorded
                .disabled_reason()
                .map(|text| field.seal("disabled_reason", text))
                .transpose()?,
        )
        .execute(&mut *tx)
        .await
        .map_err(failed(key))?;
        tx.commit().await.map_err(failed(key))?;
        Ok(true)
    }
}
