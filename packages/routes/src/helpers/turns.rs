//! Running prepared turns: [`launch`] starts a turn in its reserved slot on a task of its own,
//! for the chat routes and the scheduler alike, and [`follow_up`] records how a scheduled run's
//! chat ended after the run paused for approval.

use std::sync::Arc;

use copilot_contracts::UserEvent;
use copilot_core::{
    Actor, Chat, ChatId, MessageId, MessageStatus, PreparedTurn, RUN_FAILED, RunMode, RunOutcome,
    TurnOutcome, TurnSink,
};
use tokio::task::JoinHandle;

use crate::config::AppState;
use crate::helpers::compactions;
use crate::helpers::runs::Reservation;
#[cfg(feature = "specialists")]
use crate::helpers::specialists::SpecialistRuns;

/// Starts the prepared turn in its reserved slot ([`Reservation::start`]: streams may attach
/// from now on) and runs it on a task of its own, and returns that task: its output is how the
/// run ended, `None` when it failed with an error or panicked (dropping the reservation then
/// ends its streams with `error` and `done`). Nothing cancels the run but
/// [`RunRegistry::stop`] and shutdown; the slot is released when the run ends.
///
/// [`RunRegistry::stop`]: crate::helpers::runs::RunRegistry::stop
pub fn launch(
    state: &AppState,
    reservation: Reservation,
    turn: PreparedTurn,
) -> JoinHandle<Option<TurnOutcome>> {
    #[cfg(feature = "specialists")]
    let turn = PreparedTurn {
        runs: Some(Arc::new(SpecialistRuns(state.clone()))),
        ..turn
    };
    let engine = Arc::clone(&state.engine);
    let chat = turn.chat.id();
    // A turn the owner runs in a scheduled run's chat (after it paused for approval) records how
    // that run ended; the scheduler records the run's own turn.
    let follow = (turn.mode == RunMode::Interactive && turn.chat.schedule_id().is_some())
        .then(|| (state.clone(), turn.actor, turn.chat.clone()));
    // An answer in the main thread can ask for a thread of its own, one in a thread to close it.
    let is_main = turn.chat.is_main();
    let threads = (turn.mode == RunMode::Interactive).then(|| (state.clone(), turn.actor));
    state.compactions.stop(chat);
    let idle = (state.clone(), turn.actor);
    reservation.start();
    tokio::spawn(async move {
        let task = tokio::spawn({
            let sink: Arc<dyn TurnSink> = reservation.sink();
            let cancel = reservation.cancel();
            async move { engine.run(turn, sink, cancel).await }
        });
        let outcome = match task.await {
            Ok(Ok(outcome)) => {
                tracing::info!(chat_id = %chat, status = %outcome.status, "api.chats.run.finished");
                Some(outcome)
            }
            Ok(Err(error)) => {
                tracing::error!(chat_id = %chat, error = %error, "api.chats.run.failed");
                None
            }
            Err(error) => {
                tracing::error!(chat_id = %chat, error = %error, "api.chats.run.panicked");
                None
            }
        };
        // A run that panicked never sent `done`: dropping the reservation ends its streams.
        drop(reservation);
        if outcome
            .as_ref()
            .is_some_and(|outcome| outcome.status == MessageStatus::Complete)
        {
            let (state, actor) = idle;
            compactions::when_idle(&state, actor, chat);
            let last = outcome.as_ref().and_then(|outcome| outcome.message_id);
            if let (Some((state, actor)), Some(last)) = (threads, last) {
                if is_main {
                    start_thread(&state, &actor, chat, last).await;
                } else {
                    close_asked(&state, &actor, chat, last).await;
                }
            }
        }
        if let Some((state, actor, chat)) = follow {
            let ended = outcome.as_ref().map_or_else(
                || RunOutcome::Failed(RUN_FAILED.to_owned()),
                RunOutcome::from,
            );
            follow_up(&state, &actor, &chat, ended).await;
        }
        outcome
    })
}

/// Starts the thread that the answer `last` in the main thread `chat` asked for, if it did, and
/// tells the owner's event streams.
async fn start_thread(state: &AppState, actor: &Actor, chat: ChatId, last: MessageId) {
    match state.chats.start_thread(actor, chat, last).await {
        Ok(Some(thread)) => {
            let event = UserEvent::ChatUpdated {
                chat_id: thread.id().uuid(),
            };
            state.runs.publish(actor.user_id, event);
        }
        Ok(None) => {}
        Err(error) => {
            tracing::error!(chat_id = %chat, error = %error, "api.chats.start-thread.failed");
        }
    }
}

/// Closes the thread `chat` when its answer `last` asked for it.
async fn close_asked(state: &AppState, actor: &Actor, chat: ChatId, last: MessageId) {
    match state.chats.close_asked(actor, chat, last).await {
        Ok(true) => closed(state, actor, chat),
        Ok(false) => {}
        Err(error) => {
            tracing::error!(chat_id = %chat, error = %error, "api.chats.close-thread.failed");
        }
    }
}

/// Starts the notes of the thread `chat` that was closed, and tells the owner's event streams.
pub fn closed(state: &AppState, actor: &Actor, chat: ChatId) {
    compactions::when_closed(state, *actor, chat);
    let chat_id = chat.uuid();
    state
        .runs
        .publish(actor.user_id, UserEvent::ChatUpdated { chat_id });
}

/// Records how a scheduled run's chat ended after the run paused (see
/// `ScheduleService::follow_up`), and tells the owner's event streams.
pub async fn follow_up(state: &AppState, actor: &Actor, chat: &Chat, outcome: RunOutcome) {
    let Some(schedule) = chat.schedule_id() else {
        return;
    };
    match state.schedules.follow_up(chat, outcome.clone()).await {
        Ok(recorded) => {
            state.runs.publish(
                chat.user_id(),
                UserEvent::ScheduleUpdated {
                    schedule_id: schedule.uuid(),
                },
            );
            // The main thread knows already that the run waits.
            if recorded && outcome != RunOutcome::AwaitingApproval {
                report(state, actor, chat.id(), &outcome, false).await;
            }
        }
        Err(error) => {
            tracing::warn!(schedule_id = %schedule, error = %error, "api.chats.follow-up.failed");
        }
    }
}

/// Tells the main thread how the scheduled run in `chat` ended (see `ChatService::report`), and
/// the owner's event streams that both chats changed.
pub async fn report(
    state: &AppState,
    actor: &Actor,
    chat: ChatId,
    outcome: &RunOutcome,
    review: bool,
) {
    match state.chats.report(actor, chat, outcome, review).await {
        Ok(main) => {
            for chat in main.into_iter().chain([chat]) {
                let event = UserEvent::ChatUpdated {
                    chat_id: chat.uuid(),
                };
                state.runs.publish(actor.user_id, event);
            }
        }
        Err(error) => {
            tracing::error!(chat_id = %chat, error = %error, "api.chats.report.failed");
        }
    }
}
