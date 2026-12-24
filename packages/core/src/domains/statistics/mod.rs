//! Statistics: how fast, costly, and reliable the user's answers were
//! (docs/adr/015-retention-and-optimizer.md). Sums over what each answer keeps, without its text.

mod entities;
mod extension;
mod past;
mod ports;
mod service;

pub use crate::domains::statistics::entities::{
    AnswerGroup, AnswerTotals, FullChat, Statistics, StatisticsLine, ToolCalls,
};
pub use crate::domains::statistics::extension::READ_STATISTICS;
pub use crate::domains::statistics::past::{PastAnswers, PastCalls, PastUsage};
pub use crate::domains::statistics::ports::StatisticsRepository;
pub use crate::domains::statistics::service::StatisticsService;
