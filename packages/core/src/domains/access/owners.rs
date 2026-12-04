//! Whose rights a shared item runs on.

use std::sync::Arc;

use crate::ports::accounts::Accounts;
use crate::shared::actor::Actor;
use crate::shared::errors::DomainResult;
use crate::shared::ids::UserId;

/// The owners of shared items, read from the accounts each time an item is used. A shared item
/// runs on its owner's rights (the network scope of an administrator's item, and the
/// administrator rule of stdio servers) and serves other users only while its owner is an
/// active administrator: a demoted, disabled, or deleted owner's item stops serving them until
/// another administrator saves it and takes it over.
#[derive(Clone, Default)]
pub struct Owners(Option<Arc<dyn Accounts>>);

impl Owners {
    pub fn new(accounts: Arc<dyn Accounts>) -> Self {
        Self(Some(accounts))
    }

    /// The rights `actor` uses an item of `owner` with: their own for their own item, the
    /// owner's (an administrator's) for another user's shared item, and `None` when the owner is
    /// no longer an active administrator. Without accounts (`Owners::default`), another user's
    /// item is never usable.
    pub async fn rights(&self, actor: &Actor, owner: UserId) -> DomainResult<Option<Actor>> {
        if owner == actor.user_id {
            return Ok(Some(*actor));
        }
        Ok(self.admin(owner).await?.then_some(Actor::admin(owner)))
    }

    /// Whether `user` is an active administrator now.
    pub async fn admin(&self, user: UserId) -> DomainResult<bool> {
        let Some(accounts) = &self.0 else {
            return Ok(false);
        };
        let active = accounts.active(&[user]).await?;
        Ok(active
            .iter()
            .any(|account| account.user_id == user && account.is_admin))
    }

    /// The users among `ids` that are active accounts now.
    pub async fn active(&self, ids: &[UserId]) -> DomainResult<Vec<UserId>> {
        let Some(accounts) = &self.0 else {
            return Ok(Vec::new());
        };
        Ok(accounts
            .active(ids)
            .await?
            .into_iter()
            .map(|account| account.user_id)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use uuid::Uuid;

    use super::*;
    use crate::testing::{FixedClock, MemoryStore};

    #[tokio::test]
    async fn shared_items_run_on_an_active_administrator_only() {
        let store = Arc::new(MemoryStore::new(Arc::new(FixedClock::default())));
        let admin = Actor::admin(UserId::new(Uuid::now_v7()));
        let demoted = Actor::user(UserId::new(Uuid::now_v7()));
        let viewer = Actor::user(UserId::new(Uuid::now_v7()));
        store.add_user(&admin);
        store.add_user(&demoted);
        let owners = Owners::new(store);

        assert_eq!(
            owners.rights(&viewer, admin.user_id).await.unwrap(),
            Some(Actor::admin(admin.user_id))
        );
        assert_eq!(owners.rights(&viewer, demoted.user_id).await.unwrap(), None);
        let gone = UserId::new(Uuid::now_v7());
        assert_eq!(owners.rights(&viewer, gone).await.unwrap(), None);
        assert_eq!(
            owners.rights(&demoted, demoted.user_id).await.unwrap(),
            Some(demoted),
            "an owner always uses their own item with their own rights"
        );
        assert_eq!(
            Owners::default()
                .rights(&viewer, admin.user_id)
                .await
                .unwrap(),
            None
        );
    }
}
