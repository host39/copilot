//! The daily run that removes what users no longer want to keep (`RetentionService::run_due`), the
//! threads that close because nobody uses them (`RetentionService::close_unused`), and the closed
//! ones that go (`RetentionService::end_closed`).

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

/// Every part goes on when another one fails.
pub(crate) async fn tick(state: &AppState) {
    report(close(state).await, "close");
    report(end(state).await, "end");
    report(clean(state).await, "clean");
}

fn report(result: DomainResult<()>, part: &'static str) {
    if let Err(error) = result {
        tracing::error!(part, error = %error, "api.retention.tick.failed");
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

/// Deletes the threads that were closed a week ago and have their notes.
async fn end(state: &AppState) -> DomainResult<()> {
    let failed = |user, error| {
        tracing::error!(user_id = %user, error = %error, "api.retention.end-thread.failed");
    };
    let ended = state.retention.end_closed(Utc::now(), failed).await?;
    if !ended.is_empty() {
        tracing::info!(chats = ended.len(), "api.retention.ended");
    }
    for (user, chat) in ended {
        updated(state, user, chat);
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

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use copilot_database::DbPool;
    use serde_json::json;
    use wiremock::MockServer;

    use crate::helpers::testing::{provider, request, send};
    use crate::routes::chats::flows::{call, mock_answer, new_chat, say, setup};

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn a_closed_thread_is_deleted_after_a_week_but_for_its_notes_and_numbers(pool: DbPool) {
        let server: MockServer = provider().await;
        // The answer, and then the note on it.
        mock_answer(&server, "Lisbon in May.").await;
        let (app, token, model) = setup(pool.clone(), &format!("{}/v1", server.uri())).await;
        let router = &app.router;
        let chat = new_chat(router, &token, &model).await;
        say(router, &token, &chat, "Where to?").await;
        let uri = format!("/api/chats/{chat}");
        let close = format!("{uri}/close");
        let closed = send(
            router.clone(),
            request(Method::POST, &close, Some(&token), None),
        )
        .await;
        assert_eq!(closed.status, StatusCode::NO_CONTENT);
        let read = async |uri: &str| call(router, &token, Method::GET, uri, None).await;
        let started = std::time::Instant::now();
        while read("/api/notes").await["items"] == json!([]) {
            assert!(started.elapsed().as_secs() < 10, "it is noted");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        super::tick(&app.state).await;
        assert!(
            !read(&uri).await["data"]["closedAt"].is_null(),
            "it is kept"
        );
        sqlx::query("UPDATE chats SET closed_at = closed_at - interval '8 days'")
            .execute(&pool)
            .await
            .expect("a week later");
        super::tick(&app.state).await;
        for uri in [&uri, &format!("{uri}/messages")] {
            let gone = send(
                router.clone(),
                request(Method::GET, uri, Some(&token), None),
            )
            .await;
            assert_eq!(gone.status, StatusCode::NOT_FOUND);
        }
        let notes = read("/api/notes").await;
        assert_eq!(notes["items"].as_array().expect("notes list").len(), 1);
        assert_eq!(notes["items"][0]["content"], "Lisbon in May.");
        assert_eq!(notes["items"][0]["chatEnded"], true);
        let numbers = read("/api/statistics?days=7").await;
        assert_eq!(numbers["data"]["all"]["answers"], 1);
    }
}
