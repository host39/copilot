//! `SpecialistRepository` on Postgres (`specialists`, with the names of `projects`).

use async_trait::async_trait;
use copilot_core::{DomainResult, ProjectId, Specialist, SpecialistRepository, UserId};
use copilot_records::rows::SpecialistRow;

use crate::repositories::store::{PgStore, failed};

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
        rows.into_iter().map(Specialist::try_from).collect()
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
