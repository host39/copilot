//! The rolling summary of a chat's earlier messages (`chat_summaries`), which stands in for them
//! in requests. The messages themselves stay stored and shown as they were.

use chrono::{DateTime, Utc};

use crate::domains::chat::message::Message;
use crate::domains::note::Note;
use crate::shared::ids::{ChatId, MessageId, NoteId, UserId};

/// What a chat's messages up to `through` say, with what writing it cost. A chat has at most
/// one; a newer one covers more messages and replaces it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistorySummary {
    pub chat_id: ChatId,
    pub user_id: UserId,
    /// The last message it covers. Deleting that message (an edit or a regenerate before it)
    /// deletes the summary.
    pub through: MessageId,
    pub text: String,
    /// The remote id of the model that wrote it.
    pub model: String,
    /// The estimated size of the text.
    pub tokens: u64,
    /// The estimated size of what the last compaction read: the messages it folded in and the
    /// summary before it.
    pub source_tokens: u64,
    /// What the provider reported for the last compaction, summed over its requests.
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// How long the last compaction took.
    pub duration_ms: u64,
    pub created_at: DateTime<Utc>,
}

impl HistorySummary {
    /// The index in `history` of the first message it does not cover; `None` when `history`
    /// does not hold its last message.
    pub fn end(&self, history: &[Message]) -> Option<usize> {
        history
            .iter()
            .position(|message| message.id() == self.through)
            .map(|index| index + 1)
    }
}

/// What a compaction leaves, stored in one step: a message never counts as covered without its
/// note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Folded {
    pub summary: HistorySummary,
    /// One for each part of the transcript that had anything worth keeping, oldest first.
    pub notes: Vec<Note>,
    /// When the first message it read was written, if there was no summary to go on from. Notes
    /// from then on that the user did not correct are of an earlier compaction whose summary is
    /// gone, and these take their place.
    pub since: Option<DateTime<Utc>>,
    /// The deleted notes the summary was told to leave out ([`NoteChanges::deleted`]).
    ///
    /// [`NoteChanges::deleted`]: crate::domains::note::NoteChanges::deleted
    pub forgotten: Vec<NoteId>,
}
