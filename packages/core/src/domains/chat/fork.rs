//! Forking: a new chat that starts with a copy of another chat's conversation.

use std::collections::HashMap;

use chrono::{DateTime, Utc};

use crate::domains::chat::context::TurnContext;
use crate::domains::chat::entities::Chat;
use crate::domains::chat::message::{
    CallDecision, Decision, DecisionScope, Message, MessageParts, MessageStatus, Part,
    ResultContent, Role, SKIPPED, skipped_results,
};
use crate::shared::ids::{ChatId, FileId, MessageId};

/// A chat file copied into the fork, so deleting either chat never breaks the other.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileCopy {
    pub from: FileId,
    pub to: FileId,
}

/// Everything a fork stores, in one transaction (`ChatRepository::insert_fork`).
#[derive(Clone, Debug)]
pub struct ChatFork {
    pub chat: Chat,
    /// The copied messages, in order, with ids of their own.
    pub messages: Vec<Message>,
    /// The snapshot of the last copied answer, so Retry continues from it.
    pub context: Option<TurnContext>,
    pub files: Vec<FileCopy>,
}

impl ChatFork {
    /// Copies `history` (what [`forked_history`] kept) of `source` into the new `chat`.
    /// `owned` are the files the source chat owns: those the messages name are copied, and any
    /// other file (one moved to a persona) stays shared by its id.
    pub(super) fn new(
        chat: Chat,
        history: &[Message],
        context: Option<TurnContext>,
        owned: &[FileId],
        now: DateTime<Utc>,
    ) -> Self {
        let mut files = HashMap::new();
        for id in history.iter().flat_map(Message::named_files) {
            if owned.contains(&id) {
                files.entry(id).or_insert_with(FileId::generate);
            }
        }
        let ids: HashMap<MessageId, MessageId> = history
            .iter()
            .map(|message| (message.id(), MessageId::generate()))
            .collect();
        let mut messages = Vec::with_capacity(history.len() + 1);
        for message in history {
            messages.push(copy(message, ids[&message.id()], chat.id(), &files));
        }
        if let Some(open) = messages.pop() {
            messages.extend(closed(open, now));
        }
        Self {
            context: context.map(|context| TurnContext {
                window_start_id: context.window_start_id.and_then(|id| ids.get(&id).copied()),
                ..context
            }),
            files: files
                .into_iter()
                .map(|(from, to)| FileCopy { from, to })
                .collect(),
            chat,
            messages,
        }
    }
}

/// The part of `history` a fork copies: everything up to and including `last` (with the results
/// of its tool calls), or all of it, without an answer that is still streaming. `None` when the
/// chat has no message `last`.
pub(super) fn forked_history(
    mut history: Vec<Message>,
    last: Option<MessageId>,
) -> Option<Vec<Message>> {
    if let Some(last) = last {
        let mut end = history.iter().position(|message| message.id() == last)? + 1;
        if history
            .get(end)
            .is_some_and(|message| message.role() == Role::Tool)
        {
            end += 1;
        }
        history.truncate(end);
    }
    history.retain(|message| message.status() != MessageStatus::Streaming);
    Some(history)
}

/// The turn that `history` ends with: its last question and what answered it.
pub(super) fn last_turn(mut history: Vec<Message>) -> Vec<Message> {
    let asked = history
        .iter()
        .rposition(|message| message.role() == Role::User);
    history.drain(..asked.unwrap_or_default());
    history
}

fn copy(
    message: &Message,
    id: MessageId,
    chat_id: ChatId,
    files: &HashMap<FileId, FileId>,
) -> Message {
    let renamed = |id: &mut FileId| {
        if let Some(copy) = files.get(id) {
            *id = *copy;
        }
    };
    let mut parts = message.to_parts();
    for part in &mut parts.parts {
        match part {
            Part::File { file_id, .. } | Part::Audio { file_id, .. } => renamed(file_id),
            Part::ToolResult(result) => {
                for content in &mut result.content {
                    match content {
                        ResultContent::Image { file_id } | ResultContent::File { file_id, .. } => {
                            renamed(file_id)
                        }
                        ResultContent::Text(_) => {}
                    }
                }
            }
            Part::Text { .. } | Part::Reasoning { .. } | Part::ToolCall(_) | Part::Report(_) => {}
        }
    }
    for source in parts
        .details
        .iter_mut()
        .flat_map(|details| &mut details.sources)
    {
        renamed(&mut source.file_id);
    }
    Message::restore(MessageParts {
        id,
        chat_id,
        ..parts
    })
}

/// The last copied message, and the results of its calls when they have none yet: a call that
/// waits for approval (or was running) in the source never runs in the fork.
fn closed(message: Message, now: DateTime<Utc>) -> Vec<Message> {
    let unanswered = message.role() == Role::Assistant
        && matches!(
            message.status(),
            MessageStatus::AwaitingApproval | MessageStatus::Complete
        )
        && message.calls().next().is_some();
    if !unanswered {
        return vec![message];
    }
    let decisions: Vec<CallDecision> = message
        .pending_calls()
        .map(|call| CallDecision {
            call_id: call.id,
            decision: Decision::Deny,
            scope: DecisionScope::Once,
            reason: Some(SKIPPED.to_owned()),
        })
        .collect();
    let results = Message::tool(
        message.user_id(),
        message.chat_id(),
        skipped_results(&message),
        now,
    );
    vec![message.decided(&decisions, now), results]
}
