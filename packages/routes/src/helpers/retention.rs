//! The daily run that removes what users no longer want to keep (`RetentionService::run_due`), and
//! the threads that close because nobody uses them (`RetentionService::close_unused`).

use std::time::Duration;

use chrono::Utc;
use copilot_contracts::UserEvent;
use copilot_core::shared::constants::RETENTION_TICK_SECS;
use copilot_core::{ChatId, DomainResult, UserId};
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
    if let Err(error) = close(state).await {
        tracing::error!(error = %error, "api.retention.close.failed");
    }
    if let Err(error) = clean(state).await {
        tracing::error!(error = %error, "api.retention.tick.failed");
    }
}

/// Applies the rules of everybody whose run is due.
async fn clean(state: &AppState) -> DomainResult<()> {
    let failed = |user, error| {
        tracing::error!(user_id = %user, error = %error, "api.retention.run.failed");
    };
    for run in state.retention.run_due(Utc::now(), failed).await? {
        tracing::info!(
            user_id = %run.user_id,
            chats = run.removed.chats,
            messages = run.removed.messages,
            "api.retention.ran"
        );
        for chat in run.changed {
            updated(state, run.user_id, chat);
        }
        fold(state, run.user_id).await;
    }
    Ok(())
}

fn updated(state: &AppState, user: UserId, chat: ChatId) {
    let chat_id = chat.uuid();
    state.runs.publish(user, UserEvent::ChatUpdated { chat_id });
}

/// Closes unused threads, and writes the notes that a closed one still lacks.
async fn close(state: &AppState) -> DomainResult<()> {
    for (user, chat) in state.retention.close_unused(Utc::now()).await? {
        updated(state, user, chat);
    }
    for (actor, chat) in state.retention.unfolded().await? {
        compactions::when_closed(state, actor, chat);
    }
    Ok(())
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
