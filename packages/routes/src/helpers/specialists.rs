//! Runs a specialist's chat for the tool call that asked it (`ask_specialist`): a run like any
//! other, with its own events, that the user can open, watch, and stop.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use copilot_core::shared::constants::SPECIALIST_RUN_MAX_SECS;
use copilot_core::{Actor, ChatRuns, Delegation, DomainError, DomainResult, TurnOutcome};

use crate::config::AppState;
use crate::helpers::turns;

pub struct SpecialistRuns(pub AppState);

impl fmt::Debug for SpecialistRuns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SpecialistRuns")
    }
}

#[async_trait]
impl ChatRuns for SpecialistRuns {
    async fn run(&self, actor: &Actor, delegation: Delegation) -> DomainResult<TurnOutcome> {
        let state = &self.0;
        let reservation = state
            .runs
            .reserve_delegated(actor.user_id, delegation.chat.id())?;
        // The notes a closed thread is given, when it goes on.
        state.compactions.stop(delegation.chat.id());
        let turn = state.chats.prepare_delegated(actor, delegation).await?;
        let cancel = reservation.cancel();
        // The run that asked was stopped: this future is dropped, and the specialist stops too.
        let _stop = cancel.clone().drop_guard();
        let mut task = turns::launch(state, reservation, turn);
        let limit = Duration::from_secs(SPECIALIST_RUN_MAX_SECS);
        match tokio::time::timeout(limit, &mut task).await {
            Ok(Ok(Some(outcome))) => Ok(outcome),
            Ok(Ok(None) | Err(_)) => Err(DomainError::new(
                "The specialist could not answer.",
                "SPECIALIST_FAILED",
            )),
            Err(_) => {
                tracing::warn!(
                    limit_secs = limit.as_secs(),
                    "api.specialists.run.timed-out"
                );
                cancel.cancel();
                // Waits for the partial answer to be saved.
                let _ = task.await;
                Err(DomainError::new(
                    "The specialist took too long and was stopped.",
                    "SPECIALIST_TIMED_OUT",
                ))
            }
        }
    }
}
