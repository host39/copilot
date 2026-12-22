//! `SpecialistRepository` on Postgres (`specialists`, with the names of `projects`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{DomainResult, ProjectId, Specialist, SpecialistRepository, UserId};
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed, text};

#[derive(sqlx::FromRow)]
struct SpecialistRow {
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    project_id: Uuid,
    user_id: Uuid,
    parent_id: Option<Uuid>,
    tier: String,
    purpose: String,
    name: String,
}

#[async_trait]
impl SpecialistRepository for PgStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Specialist>> {
        let rows: Vec<SpecialistRow> = sqlx::query_as(
            "SELECT s.created_at, s.updated_at, s.project_id, s.user_id, s.parent_id, s.tier, \
             s.purpose, p.name FROM specialists s JOIN projects p ON p.id = s.project_id \
             WHERE s.user_id = $1 ORDER BY p.name, s.project_id",
        )
        .bind(user.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed("database.specialists.list.failed"))?;
        rows.into_iter()
            .map(|row| {
                Ok(Specialist {
                    project_id: ProjectId::new(row.project_id),
                    user_id: UserId::new(row.user_id),
                    name: row.name,
                    tier: text(&row.tier, "database.specialists.tier.invalid")?,
                    parent_id: row.parent_id.map(ProjectId::new),
                    purpose: row.purpose,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            })
            .collect()
    }

    async fn save(&self, specialist: &Specialist) -> DomainResult<()> {
        sqlx::query(
            "INSERT INTO specialists \
             (created_at, updated_at, project_id, user_id, parent_id, tier, purpose) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (project_id) DO UPDATE SET updated_at = EXCLUDED.updated_at, \
             parent_id = EXCLUDED.parent_id, tier = EXCLUDED.tier, purpose = EXCLUDED.purpose \
             WHERE specialists.user_id = EXCLUDED.user_id",
        )
        .bind(specialist.created_at)
        .bind(specialist.updated_at)
        .bind(specialist.project_id.uuid())
        .bind(specialist.user_id.uuid())
        .bind(specialist.parent_id.map(ProjectId::uuid))
        .bind(specialist.tier.as_str())
        .bind(&specialist.purpose)
        .execute(self.pool())
        .await
        .map_err(failed("database.specialists.save.failed"))?;
        Ok(())
    }

    async fn delete(&self, user: UserId, project: ProjectId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM specialists WHERE project_id = $1 AND user_id = $2")
            .bind(project.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.specialists.delete.failed"))?;
        Ok(deleted.rows_affected() > 0)
    }
}
