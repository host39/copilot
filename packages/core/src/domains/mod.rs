//! Business domains (bounded contexts), laid out as described in `README.md` next to this file.
//! Each domain's public API is re-exported from `lib.rs`.

pub mod access;
pub mod chat;
pub mod conversation;
#[cfg(feature = "rag")]
pub mod document;
pub mod encryption;
pub mod file;
#[cfg(feature = "memory")]
pub mod memory;
pub mod note;
pub mod persona;
#[cfg(feature = "plugins")]
pub mod plugin;
pub mod provider;
pub mod retention;
#[cfg(feature = "retrieval")]
pub mod retrieval;
pub mod schedule;
pub mod settings;
#[cfg(feature = "specialists")]
pub mod specialist;
pub mod statistics;
pub mod tool;
