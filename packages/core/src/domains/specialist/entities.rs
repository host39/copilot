//! The roles of projects, and who may ask whom.

use chrono::{DateTime, Utc};

use crate::shared::ids::{ProjectId, UserId};
use crate::shared::text::text_enum;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Tier {
    /// Talks to the user under a name and with a personality of its own, and is asked by nobody.
    Assistant,
    /// Coordinates one domain, with experts of its own.
    Agent,
    /// Does one narrow job and asks nobody.
    Expert,
}

text_enum!(Tier {
    Assistant => "assistant",
    Agent => "agent",
    Expert => "expert",
});

/// The role of a project: an assistant the user talks to, or an agent or expert that other chats
/// hand work to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Specialist {
    pub project_id: ProjectId,
    pub user_id: UserId,
    /// The project's name.
    pub name: String,
    pub tier: Tier,
    /// The agent whose private expert this is; `None` for every other role.
    pub parent_id: Option<ProjectId>,
    /// What it is for, which is how a model picks it. An assistant may have none.
    pub purpose: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Specialist {
    /// Whether a chat of `caller` may ask this one. `None` is the built-in assistant: a chat
    /// outside every project with a role. Every assistant reaches the agents and the general
    /// experts, and never another assistant. An agent reaches its own experts and the general
    /// ones, so anything of another domain goes through an assistant.
    pub fn answers(&self, caller: Option<&Self>) -> bool {
        match caller.map_or(Tier::Assistant, |caller| caller.tier) {
            Tier::Assistant => self.tier != Tier::Assistant && self.parent_id.is_none(),
            Tier::Agent => {
                self.tier == Tier::Expert
                    && (self.parent_id.is_none()
                        || self.parent_id == caller.map(|caller| caller.project_id))
            }
            Tier::Expert => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::actor;

    #[test]
    fn a_domain_never_reaches_another() {
        let user = actor().user_id;
        let role = |tier, parent_id| Specialist {
            project_id: ProjectId::generate(),
            user_id: user,
            name: String::new(),
            tier,
            parent_id,
            purpose: String::new(),
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        };
        let health = role(Tier::Agent, None);
        let money = role(Tier::Agent, None);
        let meals = role(Tier::Expert, Some(health.project_id));
        let research = role(Tier::Expert, None);
        let luna = role(Tier::Assistant, None);
        let all = [&health, &money, &meals, &research, &luna];
        let reached =
            |caller: Option<&Specialist>| all.map(|specialist| specialist.answers(caller));

        let assistant = [true, true, false, true, false];
        assert_eq!(reached(None), assistant, "the built-in assistant");
        assert_eq!(reached(Some(&luna)), assistant);
        assert_eq!(reached(Some(&health)), [false, false, true, true, false]);
        assert_eq!(reached(Some(&money)), [false, false, false, true, false]);
        assert_eq!(reached(Some(&meals)), [false; 5], "an expert asks nobody");
        assert_eq!(reached(Some(&research)), [false; 5]);
    }
}
