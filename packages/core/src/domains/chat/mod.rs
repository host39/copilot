//! `chat`: chats, their messages and turn snapshots, read state, search, save as persona, and
//! turn preparation (`prepare`, which saves the user message and hands the engine a
//! `PreparedTurn`).

mod context;
mod details;
mod entities;
mod fork;
mod message;
mod ports;
mod service;
mod summary;
mod threads;
mod turn;

pub use crate::domains::chat::context::{
    ContextHash, Rendering, SnapshotFile, SnapshotTool, TurnContext,
};
pub use crate::domains::chat::details::{AnswerDetails, DETAIL_MAX_CHARS, Routing, Served, Source};
pub use crate::domains::chat::entities::{ApprovedTool, Chat, ChatParts};
pub use crate::domains::chat::fork::{ChatFork, FileCopy};
pub use crate::domains::chat::message::{
    Approval, CallDecision, Decision, DecisionScope, FinishReason, INTERRUPTED, Message,
    MessageParts, MessageStatus, Part, ReportOutcome, ReportPart, ResultContent, Role, SKIPPED,
    ToolCallPart, ToolResultPart, ToolStatus, Usage, settled, skipped_results,
};
pub use crate::domains::chat::ports::{
    ChatCursor, ChatQuery, ChatRepository, ChatSummary, HistorySummaryRepository, MessagePage,
    MessageRange, MessageRepository, Page, SearchHit, TurnContextRepository,
};
pub use crate::domains::chat::service::{ChatRepositories, ChatService, ChatUpdate, NewChat};
pub use crate::domains::chat::summary::{Folded, HistorySummary};
pub use crate::domains::chat::threads::Threads;
pub use crate::domains::chat::turn::{
    MODEL_UNAVAILABLE, PreparedTurn, RunMode, ScheduledTurn, TurnInput,
};
