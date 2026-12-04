//! Who a shared item is for, how a caller relates to an item, and where a shared tool server's
//! credentials come from.

use std::fmt;
use std::str::FromStr;

use crate::shared::actor::Actor;
use crate::shared::errors::DomainError;
use crate::shared::ids::UserId;

/// Who may use a shared item: every account, now and later, or the users granted it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Audience {
    Everyone,
    Selected,
}

impl Audience {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::Selected => "selected",
        }
    }
}

impl fmt::Display for Audience {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Audience {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "everyone" => Ok(Self::Everyone),
            "selected" => Ok(Self::Selected),
            other => Err(other.to_owned()),
        }
    }
}

/// Where the bearer token and headers of a shared tool server come from: each user enters their
/// own (the default), or the server's own are sent for every user. OAuth sign-ins of a shared
/// server are always per user, whatever this says.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum CredentialMode {
    #[default]
    PerUser,
    Shared,
}

impl CredentialMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PerUser => "per_user",
            Self::Shared => "shared",
        }
    }
}

impl fmt::Display for CredentialMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for CredentialMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "per_user" => Ok(Self::PerUser),
            "shared" => Ok(Self::Shared),
            other => Err(other.to_owned()),
        }
    }
}

/// How a caller relates to an item a repository returned for them.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Access {
    /// Their own item: everything, as for any personal item.
    Owner,
    /// Another administrator's shared item: every non-secret setting, and every change.
    Admin,
    /// A shared item granted to them: its name, type, and what they may use. No settings, no
    /// changes.
    Viewer,
}

impl Access {
    /// The caller's access to an item of `owner` that is shared with `audience` (`None`:
    /// personal). `None` when the item is another user's personal one. The item must come from
    /// a repository that returns only what `actor` may see: a viewer's access is not checked
    /// against the grants here.
    pub fn of(actor: &Actor, owner: UserId, audience: Option<Audience>) -> Option<Self> {
        if owner == actor.user_id {
            Some(Self::Owner)
        } else if audience.is_none() {
            None
        } else if actor.is_admin {
            Some(Self::Admin)
        } else {
            Some(Self::Viewer)
        }
    }

    /// May see the settings and change the item.
    pub fn manages(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Viewer => "viewer",
        }
    }
}

/// A user without the administrator role tried to change a shared item or its access.
pub fn admin_only(what: &str) -> DomainError {
    DomainError::forbidden(format!("Only administrators can change {what}."))
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn id() -> UserId {
        UserId::new(Uuid::now_v7())
    }

    #[test]
    fn owners_admins_and_viewers() {
        let owner = id();
        let other = id();
        let shared = Some(Audience::Selected);
        assert_eq!(
            Access::of(&Actor::user(owner), owner, None),
            Some(Access::Owner)
        );
        assert_eq!(Access::of(&Actor::user(other), owner, None), None);
        assert_eq!(Access::of(&Actor::admin(other), owner, None), None);
        assert_eq!(
            Access::of(&Actor::admin(other), owner, shared),
            Some(Access::Admin)
        );
        assert_eq!(
            Access::of(&Actor::user(other), owner, shared),
            Some(Access::Viewer)
        );
        assert!(Access::Owner.manages() && Access::Admin.manages());
        assert!(!Access::Viewer.manages());
    }

    #[test]
    fn parses_and_prints_the_stored_values() {
        for audience in [Audience::Everyone, Audience::Selected] {
            assert_eq!(audience.as_str().parse::<Audience>(), Ok(audience));
        }
        for mode in [CredentialMode::PerUser, CredentialMode::Shared] {
            assert_eq!(mode.as_str().parse::<CredentialMode>(), Ok(mode));
        }
        assert_eq!(CredentialMode::default(), CredentialMode::PerUser);
        assert!("all".parse::<Audience>().is_err());
    }
}
