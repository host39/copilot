//! Stands in front of every route with a person's own data and refuses encrypted accounts
//! (docs/adr/013-encrypted-accounts.md): the server has none of it, and must not get any.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use copilot_core::{DomainResult, UserId};
use copilot_middleware::HttpError;
use tokio::sync::{OwnedRwLockWriteGuard, RwLock};

use crate::helpers::auth::Vault;
use crate::helpers::caller::Caller;

/// Cheap to clone.
#[derive(Clone)]
pub struct Gate {
    pub vault: Vault,
    /// The requests of each user that use plaintext, so that sealing can wait for them.
    turns: Arc<Mutex<HashMap<UserId, Weak<RwLock<()>>>>>,
}

impl Gate {
    pub fn new(vault: Vault) -> Self {
        let turns = Arc::default();
        Self { vault, turns }
    }

    fn turns(&self, user: UserId) -> Arc<RwLock<()>> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(turn) = turns.get(&user).and_then(Weak::upgrade) {
            return turn;
        }
        turns.retain(|_, turn| turn.strong_count() > 0);
        let turn = Arc::default();
        turns.insert(user, Arc::downgrade(&turn));
        turn
    }

    /// Waits for the requests of `user` under way. While the answer is held, no other one starts.
    pub async fn alone(&self, user: UserId) -> OwnedRwLockWriteGuard<()> {
        self.turns(user).write_owned().await
    }

    /// Fails for an encrypted account.
    async fn check(&self, user: UserId) -> DomainResult<()> {
        match self.vault.kid(user).await? {
            Some(_) => Err(Vault::plaintext()),
            None => Ok(()),
        }
    }
}

pub async fn plaintext_only(
    State(gate): State<Gate>,
    Caller(caller): Caller,
    request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let _turn = gate.turns(caller.user_id).read_owned().await;
    gate.check(caller.user_id).await?;
    Ok(next.run(request).await)
}
