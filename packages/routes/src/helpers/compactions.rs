//! Background summaries of long chats (the soft limit): once a chat has been idle for
//! `COMPACT_IDLE_SECS` after a finished answer, its earlier messages are folded into its summary
//! when they fill most of the model's context window or are two weeks old
//! (`CompactionTrigger::Idle`), so the turn that would cross the limit does not wait for it, and
//! old messages have notes before they are removed. A new turn of the chat, or shutdown, stops
//! the wait and the summary being written; nothing is lost, since the engine summarizes at the
//! limit anyway.
//!
//! A closed thread is folded whole and at once (`CompactionTrigger::Close`), so everything in it
//! has notes. What fails is tried again with the next retention tick.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use copilot_contracts::UserEvent;
use copilot_core::shared::constants::{COMPACT_AT_ONCE, COMPACT_IDLE_SECS};
use copilot_core::{Actor, ChatId, CompactionTrigger, DomainResult, UserId};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::config::AppState;

#[derive(Debug)]
struct Waiting {
    id: Uuid,
    owner: UserId,
    trigger: CompactionTrigger,
    cancel: CancellationToken,
}

/// The chats waiting for a background summary, or having one written.
#[derive(Debug)]
pub struct Compactions {
    waiting: Mutex<HashMap<ChatId, Waiting>>,
    slots: Semaphore,
}

impl Default for Compactions {
    fn default() -> Self {
        Self {
            waiting: Mutex::default(),
            slots: Semaphore::new(COMPACT_AT_ONCE),
        }
    }
}

impl Compactions {
    /// Stops the background summary of `chat`, if one waits or runs.
    pub fn stop(&self, chat: ChatId) {
        if let Some(waiting) = self.lock().remove(&chat) {
            waiting.cancel.cancel();
        }
    }

    /// Stops the background summaries of all chats of `owner`.
    pub fn stop_all(&self, owner: UserId) {
        for (_, waiting) in self.lock().extract_if(|_, item| item.owner == owner) {
            waiting.cancel.cancel();
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<ChatId, Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Summarizes `chat` of `actor` in the background once it has been idle long enough.
pub fn when_idle(state: &AppState, actor: Actor, chat: ChatId) {
    start(state, actor, chat, CompactionTrigger::Idle);
}

/// Writes the notes of the closed thread `chat` of `actor` in the background, unless that is
/// being done.
pub fn when_closed(state: &AppState, actor: Actor, chat: ChatId) {
    let is_closing = |waiting: &Waiting| waiting.trigger == CompactionTrigger::Close;
    if !state.compactions.lock().get(&chat).is_some_and(is_closing) {
        start(state, actor, chat, CompactionTrigger::Close);
    }
}

fn start(state: &AppState, actor: Actor, chat: ChatId, trigger: CompactionTrigger) {
    let id = Uuid::now_v7();
    let cancel = state.shutdown.child_token();
    let compactions = Arc::clone(&state.compactions);
    let waiting = Waiting {
        id,
        owner: actor.user_id,
        trigger,
        cancel: cancel.clone(),
    };
    if let Some(earlier) = compactions.lock().insert(chat, waiting) {
        earlier.cancel.cancel();
    }
    let state = state.clone();
    tokio::spawn(async move {
        let work = async {
            if trigger == CompactionTrigger::Idle {
                tokio::time::sleep(Duration::from_secs(COMPACT_IDLE_SECS)).await;
            }
            let _slot = compactions.slots.acquire().await.ok()?;
            Some(summarize(&state, &actor, chat, trigger, &cancel).await)
        };
        let result = tokio::select! {
            result = work => result,
            () = cancel.cancelled() => None,
        };
        if let Some(Err(error)) = result {
            tracing::warn!(chat_id = %chat, error = %error, "api.chats.compact.background-failed");
        }
        let mut waiting = compactions.lock();
        if waiting.get(&chat).is_some_and(|current| current.id == id) {
            waiting.remove(&chat);
        }
    });
}

async fn summarize(
    state: &AppState,
    actor: &Actor,
    chat: ChatId,
    trigger: CompactionTrigger,
    cancel: &CancellationToken,
) -> DomainResult<()> {
    // What one compaction leaves over, the next one takes: each gets further.
    loop {
        let planned = state.chats.compaction(actor, chat, trigger).await?;
        let Some(compaction) = planned else {
            return Ok(());
        };
        if state.engine.compact(&compaction, cancel).await?.is_none() {
            return Ok(());
        }
        let chat_id = chat.into();
        state
            .runs
            .publish(actor.user_id, UserEvent::ChatUpdated { chat_id });
        state.texts_changed();
    }
}
