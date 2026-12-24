//! The daily run that removes what users no longer want to keep (`RetentionService::run_due`).

use std::time::Duration;

use chrono::Utc;
use copilot_contracts::UserEvent;
use copilot_core::UserId;
use copilot_core::shared::constants::RETENTION_TICK_SECS;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::config::AppState;
use crate::helpers::compactions;

/// Looks for runs that are due right away, then every `RETENTION_TICK_SECS`, until `shutdown` is
/// cancelled.
pub fn start(state: AppState, shutdown: CancellationToken) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(RETENTION_TICK_SECS));
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let forever = async {
            loop {
                interval.tick().await;
                tick(&state).await;
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => {}
            () = forever => {}
        }
    })
}

async fn tick(state: &AppState) {
    let failed = |user, error| {
        tracing::error!(user_id = %user, error = %error, "api.retention.run.failed");
    };
    let cleaned = match state.retention.run_due(Utc::now(), failed).await {
        Ok(cleaned) => cleaned,
        Err(error) => {
            tracing::error!(error = %error, "api.retention.tick.failed");
            return;
        }
    };
    for run in cleaned {
        tracing::info!(
            user_id = %run.user_id,
            chats = run.removed.chats,
            messages = run.removed.messages,
            "api.retention.ran"
        );
        for chat in run.changed {
            let chat_id = chat.uuid();
            let event = UserEvent::ChatUpdated { chat_id };
            state.runs.publish(run.user_id, event);
        }
        fold(state, run.user_id).await;
    }
}

/// Summarizes what is old in the chats of `user`: with its note written, a later run can remove
/// the messages of a chat nobody uses.
async fn fold(state: &AppState, user: UserId) {
    match state.retention.to_fold(user, Utc::now()).await {
        Ok(Some((actor, chats))) => {
            for chat in chats {
                compactions::when_idle(state, actor, chat);
            }
        }
        Ok(None) => {}
        Err(error) => {
            tracing::error!(user_id = %user, error = %error, "api.retention.fold.failed");
        }
    }
}
