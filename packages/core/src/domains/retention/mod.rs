//! Retention: the limits a user sets on how long chats and messages stay (docs/adr/015-retention-and-optimizer.md).
//! Everything is off until the user turns it on, and no model decides what goes.

mod entities;
mod ports;
mod service;

pub use crate::domains::retention::entities::{
    CoveredMessages, Removed, Retention, RetentionPreview, RetentionRules, StoredChat,
};
pub use crate::domains::retention::ports::RetentionRepository;
pub use crate::domains::retention::service::{Cleaned, RetentionService};
