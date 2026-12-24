//! Specialist use cases.

use std::sync::Arc;

use crate::domains::chat::{Chat, ChatRepository, MessageRepository};
use crate::domains::project::{Project, ProjectService};
use crate::domains::specialist::entities::{Specialist, Tier};
use crate::domains::specialist::ports::SpecialistRepository;
use crate::domains::tool::ToolService;
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::constants::{SPECIALIST_PURPOSE_MAX_CHARS, SPECIALISTS_MAX};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::ProjectId;
use crate::shared::text;

/// Code of one specialist too many.
const SPECIALIST_LIMIT: &str = "SPECIALIST_LIMIT";

/// Input of [`SpecialistService::assign`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewRole {
    pub tier: Tier,
    pub parent_id: Option<ProjectId>,
    pub purpose: String,
}

/// The caller's specialists, and the tools that hand work to them.
#[derive(Clone)]
pub struct SpecialistService {
    store: Arc<dyn SpecialistRepository>,
    pub(crate) projects: ProjectService,
    pub(crate) tools: ToolService,
    pub(crate) chats: Arc<dyn ChatRepository>,
    pub(crate) messages: Arc<dyn MessageRepository>,
    pub(crate) clock: Arc<dyn Clock>,
}

impl SpecialistService {
    pub fn new(
        store: Arc<dyn SpecialistRepository>,
        projects: ProjectService,
        tools: ToolService,
        chats: Arc<dyn ChatRepository>,
        messages: Arc<dyn MessageRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            projects,
            tools,
            chats,
            messages,
            clock,
        }
    }

    pub async fn list(&self, actor: &Actor) -> DomainResult<Vec<Specialist>> {
        self.store.list(actor.user_id).await
    }

    /// Makes the project a specialist, or changes its role.
    pub async fn assign(
        &self,
        actor: &Actor,
        id: ProjectId,
        role: NewRole,
    ) -> DomainResult<Specialist> {
        let project = self.projects.get(actor, id).await?;
        let all = self.list(actor).await?;
        checked(&all, id, &role)?;
        self.save(&project, &all, role).await
    }

    /// Stores a [`checked`] role.
    pub(crate) async fn save(
        &self,
        project: &Project,
        all: &[Specialist],
        role: NewRole,
    ) -> DomainResult<Specialist> {
        let now = self.clock.now();
        let saved = all.iter().find(|other| other.project_id == project.id());
        let specialist = Specialist {
            project_id: project.id(),
            user_id: project.user_id(),
            name: project.name().to_owned(),
            tier: role.tier,
            parent_id: role.parent_id,
            purpose: purpose(&role)?,
            created_at: saved.map_or(now, |saved| saved.created_at),
            updated_at: now,
        };
        self.store.save(&specialist).await?;
        Ok(specialist)
    }

    /// Takes the role from the project, which stays with its chats and files. The private
    /// experts of an agent lose theirs too.
    pub async fn dismiss(&self, actor: &Actor, id: ProjectId) -> DomainResult<()> {
        if self.store.delete(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(DomainError::not_found("Specialist", id.to_string()))
        }
    }

    /// Whose chat this is, and the specialists it may ask.
    pub(crate) async fn around(
        &self,
        actor: &Actor,
        chat: &Chat,
    ) -> DomainResult<(Option<Specialist>, Vec<Specialist>)> {
        let all = self.list(actor).await?;
        let caller = all
            .iter()
            .find(|specialist| Some(specialist.project_id) == chat.project_id())
            .cloned();
        let reached = all
            .into_iter()
            .filter(|specialist| specialist.answers(caller.as_ref()))
            .collect();
        Ok((caller, reached))
    }
}

/// Whether `role` fits project `id` beside the user's other specialists.
pub(crate) fn checked(all: &[Specialist], id: ProjectId, role: &NewRole) -> DomainResult<()> {
    purpose(role)?;
    if let Some(parent) = role.parent_id {
        let error = |text: &str| Err(DomainError::validation(text).with_field("parentId"));
        if role.tier != Tier::Expert {
            return error("Only an expert belongs to an agent.");
        }
        if !all
            .iter()
            .any(|other| other.project_id == parent && other.tier == Tier::Agent && parent != id)
        {
            return error("Pick one of your agents.");
        }
    }
    if role.tier != Tier::Agent && all.iter().any(|other| other.parent_id == Some(id)) {
        return Err(
            DomainError::validation("This agent has experts of its own. Move them first.")
                .with_field("tier"),
        );
    }
    if all.len() >= SPECIALISTS_MAX && !all.iter().any(|other| other.project_id == id) {
        return Err(DomainError::business_rule(
            format!("You can have at most {SPECIALISTS_MAX} specialists."),
            SPECIALIST_LIMIT,
        ));
    }
    Ok(())
}

/// What a model picks the project by, so an assistant, which nobody asks, may leave it empty.
fn purpose(role: &NewRole) -> DomainResult<String> {
    if role.tier == Tier::Assistant && role.purpose.trim().is_empty() {
        return Ok(String::new());
    }
    text::name(
        &role.purpose,
        "Purpose",
        "purpose",
        SPECIALIST_PURPOSE_MAX_CHARS,
    )
}

#[cfg(test)]
mod tests;
