//! `conversation`: the conversation engine. It builds each model request from a turn snapshot
//! (`context`), decides which tool calls run, ask, or are refused (`approval`), and runs a
//! prepared turn round by round (`ChatEngine`), reporting live through a `TurnSink`.
//! It owns no repository ports; it uses the chat, tool, file, and schedule domains.

pub mod approval;
mod compaction;
pub mod context;
mod draft;
mod engine;
mod events;
mod extension;
mod hash;
mod lowering;
mod replay;

pub use crate::domains::conversation::approval::{Policy, Verdict, decide};
pub use crate::domains::conversation::compaction::{Compaction, CompactionTrigger};
pub use crate::domains::conversation::context::{
    ContextInputs, DATA_NOTE, REPORT_NOTE, SCHEDULE_NOTE, build, output_limit, references, request,
};
pub use crate::domains::conversation::draft::Draft;
pub use crate::domains::conversation::engine::{ChatEngine, RUN_STOPPED, TurnOutcome};
pub use crate::domains::conversation::events::TurnEvent;
pub use crate::domains::conversation::extension::{
    ChatRuns, Delegation, Extension, ExtensionTurn, Extensions, Offer,
};
