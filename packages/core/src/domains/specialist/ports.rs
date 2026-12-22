//! Specialist persistence port. Every method reads and writes the given user's rows only.

use async_trait::async_trait;

use crate::domains::specialist::entities::Specialist;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ProjectId, UserId};

#[async_trait]
pub trait SpecialistRepository: Send + Sync {
    /// The user's specialists by name.
    async fn list(&self, user: UserId) -> DomainResult<Vec<Specialist>>;
    /// Gives the project its role, or replaces it (`created_at` stays).
    async fn save(&self, specialist: &Specialist) -> DomainResult<()>;
    /// Takes the role from the project, and from the private experts of an agent; the projects
    /// stay. `false` when it had none.
    async fn delete(&self, user: UserId, project: ProjectId) -> DomainResult<bool>;
}
