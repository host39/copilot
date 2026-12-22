//! Specialists and who may ask them.

use chrono::{DateTime, Utc};

use crate::shared::ids::{ProjectId, UserId};
use crate::shared::text::text_enum;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Tier {
    /// Coordinates one domain, with experts of its own.
    Agent,
    /// Does one narrow job and asks nobody.
    Expert,
}

text_enum!(Tier {
    Agent => "agent",
    Expert => "expert",
});

/// The role of a project that other chats hand work to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Specialist {
    pub project_id: ProjectId,
    pub user_id: UserId,
    /// The project's name.
    pub name: String,
    pub tier: Tier,
    /// The agent whose private expert this is; `None` for an agent and a general expert.
    pub parent_id: Option<ProjectId>,
    /// What it is for, which is how a model picks it.
    pub purpose: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Specialist {
    /// Whether a chat of `caller` may ask this one. `None` is the assistant: a chat outside
    /// every specialist's project. An agent reaches its own experts and the general ones, so
    /// anything of another domain goes through the assistant.
    pub fn answers(&self, caller: Option<&Self>) -> bool {
        match caller {
            None => self.parent_id.is_none(),
            Some(caller) => {
                caller.tier == Tier::Agent
                    && self.tier == Tier::Expert
                    && self
                        .parent_id
                        .is_none_or(|parent| parent == caller.project_id)
            }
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
        let all = [&health, &money, &meals, &research];
        let reached =
            |caller: Option<&Specialist>| all.map(|specialist| specialist.answers(caller));

        assert_eq!(reached(None), [true, true, false, true], "the assistant");
        assert_eq!(reached(Some(&health)), [false, false, true, true]);
        assert_eq!(reached(Some(&money)), [false, false, false, true]);
        assert_eq!(reached(Some(&meals)), [false; 4], "an expert asks nobody");
        assert_eq!(reached(Some(&research)), [false; 4]);
    }
}
