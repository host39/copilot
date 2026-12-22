//! Projects that are agents or experts.

use async_trait::async_trait;
use copilot_core::{DomainResult, ProjectId, Specialist, SpecialistRepository, UserId};
use copilot_records::rows::SpecialistRow;

use crate::store::Store;
use crate::store::db::fields;

#[async_trait]
impl SpecialistRepository for Store {
    async fn list(&self, _user: UserId) -> DomainResult<Vec<Specialist>> {
        let rows: Vec<SpecialistRow> = self
            .read("device.specialists.list.failed", |db| {
                db.all(
                    "SELECT s.*, p.name FROM specialists s JOIN projects p ON p.id = s.project_id \
                     ORDER BY p.name, s.project_id",
                    [],
                )
            })
            .await?;
        rows.into_iter().map(Specialist::try_from).collect()
    }

    async fn save(&self, specialist: &Specialist) -> DomainResult<()> {
        let row = SpecialistRow::from(specialist);
        self.write("device.specialists.save.failed", move |db| {
            let columns = ["updated_at", "parent_id", "tier", "purpose"];
            db.upsert("specialists", "project_id", &fields(row)?, &columns)
        })
        .await
    }

    async fn delete(&self, _user: UserId, project: ProjectId) -> DomainResult<bool> {
        self.write("device.specialists.delete.failed", move |db| {
            let sql = "DELETE FROM specialists WHERE project_id = ?1";
            Ok(db.execute(sql, [project.to_string()])? > 0)
        })
        .await
    }
}
