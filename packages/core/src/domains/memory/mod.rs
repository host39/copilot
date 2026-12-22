//! `memory`: short facts Copilot keeps for a user, for every chat or for the chats of one
//! project. The user writes them, or accepts the ones a model proposed.

mod entities;
mod extension;
mod ports;
mod service;

pub use crate::domains::memory::entities::{Memory, MemoryParts, MemorySource};
pub use crate::domains::memory::extension::{MEMORY_NOTE, PROPOSE_MEMORY};
pub use crate::domains::memory::ports::{ChatMemory, MemoryQuery, MemoryRepository};
pub use crate::domains::memory::service::{MemoryService, MemoryUpdate, NewMemory};
