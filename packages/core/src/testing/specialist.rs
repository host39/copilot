//! In-memory `SpecialistRepository`.

use async_trait::async_trait;

use crate::domains::specialist::{Specialist, SpecialistRepository};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ProjectId, UserId};
use crate::testing::store::{MemoryStore, Tables};

impl Tables {
    /// Deletes a role and, with an agent's, those of its private experts.
    pub(crate) fn delete_specialist(&mut self, id: ProjectId) {
        self.specialists.remove(&id);
        self.specialists.retain(|_, row| row.parent_id != Some(id));
    }
}

#[async_trait]
impl SpecialistRepository for MemoryStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<Specialist>> {
        let tables = self.tables();
        let mut rows: Vec<Specialist> = tables
            .specialists
            .values()
            .filter(|row| row.user_id == user)
            .map(|row| Specialist {
                name: tables.projects[&row.project_id].name().to_owned(),
                ..row.clone()
            })
            .collect();
        rows.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(rows)
    }

    async fn save(&self, specialist: &Specialist) -> DomainResult<()> {
        self.tables()
            .specialists
            .insert(specialist.project_id, specialist.clone());
        Ok(())
    }

    async fn delete(&self, user: UserId, project: ProjectId) -> DomainResult<bool> {
        let mut tables = self.tables();
        let owned = tables
            .specialists
            .get(&project)
            .is_some_and(|row| row.user_id == user);
        if owned {
            tables.delete_specialist(project);
        }
        Ok(owned)
    }
}
