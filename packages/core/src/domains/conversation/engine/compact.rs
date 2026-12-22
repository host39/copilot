//! `ChatEngine::compact`: a [`Compaction`]'s requests, one after the other, into the chat's
//! saved summary.

use futures_util::stream::StreamExt;
use tokio_util::sync::CancellationToken;

use crate::domains::chat::{FinishReason, HistorySummary, PreparedTurn, Role, Usage};
use crate::domains::conversation::compaction::{Compaction, CompactionTrigger};
use crate::domains::conversation::context;
use crate::domains::conversation::engine::{
    ChatEngine, ENDED_EARLY, PROVIDER_FAILED, REFUSED, inputs, or_cancel,
};
use crate::ports::llm_gateway::{LlmEvent, LlmRequest, ModelTarget};
use crate::shared::errors::{DomainError, DomainResult};

/// The error of a summary request that answered with no text.
const EMPTY_SUMMARY: &str = "The model wrote no summary. Try again or choose another model.";
/// The error of a summary whose messages were deleted while it was written.
const MESSAGES_CHANGED: &str = "The chat changed while it was summarized. Try again.";

impl ChatEngine {
    /// Writes and saves the summary; `None`, with nothing saved, when `cancel` fired first.
    pub async fn compact(
        &self,
        compaction: &Compaction,
        cancel: &CancellationToken,
    ) -> DomainResult<Option<HistorySummary>> {
        let started = self.clock.now();
        let (mut input, mut output) = (None, None);
        let mut notes = compaction.previous.clone();
        for piece in &compaction.pieces {
            let request = compaction.request(notes.as_deref(), piece);
            let written = self.write(&compaction.target, request, compaction.max_bytes());
            let Some(written) = or_cancel(cancel, written).await else {
                return Ok(None);
            };
            let (text, usage) = written?;
            add(&mut input, usage.input_tokens);
            add(&mut output, usage.output_tokens);
            notes = Some(text);
        }
        let now = self.clock.now();
        let summary = HistorySummary {
            input_tokens: input,
            output_tokens: output,
            duration_ms: u64::try_from((now - started).num_milliseconds()).unwrap_or(0),
            created_at: now,
            ..compaction.summary(notes.unwrap_or_default())
        };
        if !self.summaries.save(&summary).await? {
            return Err(DomainError::business_rule(MESSAGES_CHANGED, "CHAT_CHANGED"));
        }
        tracing::info!(
            chat_id = %summary.chat_id,
            requests = compaction.pieces.len(),
            source_tokens = summary.source_tokens,
            tokens = summary.tokens,
            duration_ms = summary.duration_ms,
            "core.engine.compacted"
        );
        Ok(Some(summary))
    }

    /// One answer's text, cut to `max_bytes`.
    async fn write(
        &self,
        target: &ModelTarget,
        request: LlmRequest,
        max_bytes: usize,
    ) -> DomainResult<(String, Usage)> {
        let mut stream = self.gateway.stream(target, request).await?;
        let mut text = String::new();
        let mut usage = Usage::default();
        loop {
            match stream.next().await.transpose()? {
                None => return Err(DomainError::upstream(ENDED_EARLY, "PROVIDER_STREAM_ENDED")),
                // Text past the limit is dropped as it comes, so it never piles up.
                Some(LlmEvent::TextDelta { text: more, .. }) if text.len() < max_bytes => {
                    text.push_str(&more);
                }
                Some(LlmEvent::Usage(more)) => usage.merge(more),
                Some(LlmEvent::Finished { reason, .. }) => match reason {
                    FinishReason::Refusal => {
                        return Err(DomainError::upstream(REFUSED, "PROVIDER_REFUSED"));
                    }
                    FinishReason::Error => {
                        return Err(DomainError::upstream(PROVIDER_FAILED, "PROVIDER_ERROR"));
                    }
                    _ => break,
                },
                Some(_) => {}
            }
        }
        text.truncate(text.floor_char_boundary(max_bytes));
        let text = text.trim();
        if text.is_empty() {
            return Err(DomainError::upstream(
                EMPTY_SUMMARY,
                "PROVIDER_BAD_RESPONSE",
            ));
        }
        Ok((text.to_owned(), usage))
    }

    /// The hard limit: when `turn` starts with a snapshot that leaves messages out, folds them
    /// into the summary first and builds the snapshot again with it. A failure only logs: the
    /// turn then runs on the snapshot it has, without those messages.
    pub(super) async fn make_room(
        &self,
        turn: &mut PreparedTurn,
        cancel: &CancellationToken,
    ) -> DomainResult<()> {
        // A turn that continues (a decision, a retry after a round) keeps its snapshot.
        let starts = turn
            .last_message()
            .is_some_and(|last| last.role() == Role::User);
        if !starts || !turn.settings.switches().summarize_chats {
            return Ok(());
        }
        let planned = inputs(turn, &turn.references, &turn.history);
        let Some(compaction) = Compaction::plan(&planned, &turn.target, CompactionTrigger::Limit)
        else {
            return Ok(());
        };
        match self.compact(&compaction, cancel).await {
            Ok(None) => return Ok(()),
            Ok(summary) => turn.summary = summary,
            Err(error) => {
                tracing::warn!(
                    chat_id = %turn.chat.id(),
                    code = error.code(),
                    error = %error,
                    "core.engine.compact-failed"
                );
                return Ok(());
            }
        }
        let context = context::build(&inputs(turn, &turn.references, &turn.history))?;
        self.contexts
            .save(turn.actor.user_id, turn.chat.id(), &context)
            .await?;
        turn.context = context;
        Ok(())
    }
}

fn add(total: &mut Option<u64>, more: Option<u32>) {
    if let Some(more) = more {
        *total = Some(total.unwrap_or(0) + u64::from(more));
    }
}
