//! Retention: how long threads and messages stay (docs/adr/017-lasting-chats.md). What goes left
//! its notes first, its files stay, and no model decides what goes.

mod entities;
mod ports;
mod service;

pub use crate::domains::retention::entities::{
    CoveredMessages, Leftovers, Removed, Retention, RetentionPreview, RetentionRules, StoredChat,
};
pub use crate::domains::retention::ports::RetentionRepository;
pub use crate::domains::retention::service::{Cleaned, RetentionService};
