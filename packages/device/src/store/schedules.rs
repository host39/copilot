//! Schedules and their runs.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    DomainResult, RunRecord, Schedule, ScheduleId, ScheduleQuery, ScheduleRepository, UserId,
};
use copilot_records::rows::ScheduleRow;
use rusqlite::params;

use crate::store::Store;
use crate::store::db::{fields, time};

/// What a person changes of a schedule.
const SETTINGS: [&str; 7] = [
    "updated_at",
    "model_id",
    "name",
    "prompt",
    "instructions",
    "reasoning",
    "on_ask",
];

const ONE: &str = "SELECT * FROM schedules WHERE id = ?1";

#[async_trait]
impl ScheduleRepository for Store {
    async fn list(&self, _user: UserId, query: ScheduleQuery) -> DomainResult<Vec<Schedule>> {
        let rows: Vec<ScheduleRow> = self
            .read("device.schedules.list.failed", move |db| {
                db.all(
                    "SELECT * FROM schedules WHERE (?1 IS NULL OR project_id = ?1) \
                     AND (?2 IS NULL OR source_chat_id = ?2) \
                     AND (?3 IS NULL OR created_by = ?3) ORDER BY created_at, id",
                    params![
                        query.project.map(|id| id.to_string()),
                        query.source_chat.map(|id| id.to_string()),
                        query.created_by.map(|by| by.as_str()),
                    ],
                )
            })
            .await?;
        rows.into_iter().map(Schedule::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: ScheduleId) -> DomainResult<Option<Schedule>> {
        let row: Option<ScheduleRow> = self
            .read("device.schedules.get.failed", move |db| {
                db.one(ONE, [id.to_string()])
            })
            .await?;
        row.map(Schedule::try_from).transpose()
    }

    async fn insert(&self, schedule: &Schedule) -> DomainResult<()> {
        let row = ScheduleRow::from(schedule);
        self.write("device.schedules.insert.failed", move |db| {
            db.insert("schedules", &fields(row)?)
        })
        .await
    }

    async fn update(&self, schedule: &Schedule) -> DomainResult<()> {
        let row = ScheduleRow::from(schedule);
        self.write("device.schedules.update.failed", move |db| {
            db.update("schedules", "id", &fields(row)?, &SETTINGS)?;
            Ok(())
        })
        .await
    }

    async fn reschedule(&self, schedule: &Schedule, read: &Schedule) -> DomainResult<bool> {
        let (row, read) = (ScheduleRow::from(schedule), ScheduleRow::from(read));
        self.write("device.schedules.reschedule.failed", move |db| {
            let stored: Option<ScheduleRow> = db.one(ONE, [row.id.to_string()])?;
            let is_same = stored.is_some_and(|stored| {
                stored.enabled == read.enabled
                    && stored.next_run_at == read.next_run_at
                    && stored.consecutive_failures == read.consecutive_failures
            });
            if is_same {
                let mut columns = SETTINGS.to_vec();
                columns.extend([
                    "cron",
                    "timezone",
                    "enabled",
                    "next_run_at",
                    "consecutive_failures",
                    "disabled_reason",
                ]);
                db.update("schedules", "id", &fields(row)?, &columns)?;
            }
            Ok(is_same)
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: ScheduleId) -> DomainResult<bool> {
        self.write("device.schedules.delete.failed", move |db| {
            let sql = "DELETE FROM schedules WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn count_enabled(&self, _user: UserId) -> DomainResult<u32> {
        let count: Option<u32> = self
            .read("device.schedules.count.failed", |db| {
                db.value("SELECT count(*) FROM schedules WHERE enabled", [])
            })
            .await?;
        Ok(count.unwrap_or_default())
    }

    async fn due(
        &self,
        now: DateTime<Utc>,
        limit: u32,
        _busy: &[UserId],
        skip: &[UserId],
    ) -> DomainResult<Vec<Schedule>> {
        if skip.contains(&self.user) {
            return Ok(Vec::new());
        }
        let rows: Vec<ScheduleRow> = self
            .read("device.schedules.due.failed", move |db| {
                db.all(
                    "SELECT * FROM schedules WHERE enabled AND next_run_at <= ?1 \
                     ORDER BY next_run_at, id LIMIT ?2",
                    params![time(now), limit],
                )
            })
            .await?;
        rows.into_iter().map(Schedule::try_from).collect()
    }

    async fn advance(
        &self,
        id: ScheduleId,
        expected: DateTime<Utc>,
        next: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> DomainResult<bool> {
        self.write("device.schedules.advance.failed", move |db| {
            let claimed = db.execute(
                "UPDATE schedules SET next_run_at = ?3, last_run_at = ?4 \
                 WHERE id = ?1 AND enabled AND next_run_at = ?2",
                [id.to_string(), time(expected), time(next), time(now)],
            )?;
            Ok(claimed > 0)
        })
        .await
    }

    async fn record(&self, id: ScheduleId, outcome: &RunRecord) -> DomainResult<()> {
        let outcome = outcome.clone();
        self.write("device.schedules.record.failed", move |db| {
            let Some(row) = db.one::<ScheduleRow>(ONE, [id.to_string()])? else {
                return Ok(());
            };
            let stored = Schedule::try_from(row)?;
            if stored.takes(&outcome) {
                let columns = [
                    "last_run_at",
                    "last_status",
                    "last_error",
                    "consecutive_failures",
                    "enabled",
                    "next_run_at",
                    "disabled_reason",
                ];
                let recorded = ScheduleRow::from(&stored.recorded(&outcome));
                db.update("schedules", "id", &fields(recorded)?, &columns)?;
            }
            Ok(())
        })
        .await
    }
}
