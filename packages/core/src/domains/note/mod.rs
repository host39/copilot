//! Notes: what mattered in one stretch of a chat. They are written when its messages are folded
//! into the summary, and stay when the messages go.

pub mod entities;
pub mod ports;
pub mod service;

pub use crate::domains::note::entities::{Note, NoteChanges, NoteEntry};
pub use crate::domains::note::ports::{NoteQuery, NoteRepository};
pub use crate::domains::note::service::NoteService;
