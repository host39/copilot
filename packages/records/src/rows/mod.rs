//! One row of each table, to and from its entity. Both databases have the same columns.

mod chat;
mod file;
#[cfg(feature = "memory")]
mod memory;
mod model;
mod note;
#[cfg(feature = "plugins")]
mod plugin;
mod project;
mod retention;
mod schedule;
mod server;
mod settings;
#[cfg(feature = "specialists")]
mod specialist;
mod statistics;
mod summary;

pub use crate::rows::chat::{ChatRow, ContextRow, MessageRow};
pub use crate::rows::file::FileRow;
#[cfg(feature = "memory")]
pub use crate::rows::memory::MemoryRow;
pub use crate::rows::model::ModelRow;
pub use crate::rows::note::{NoteEntryRow, NoteRow};
#[cfg(feature = "plugins")]
pub use crate::rows::plugin::{PluginRow, SourceRow};
pub use crate::rows::project::ProjectRow;
pub use crate::rows::retention::{CoveredRow, RetentionRow, StoredChatRow};
pub use crate::rows::schedule::{ScheduleRow, schedule_review};
pub use crate::rows::server::{FlowRow, ServerRow};
pub use crate::rows::settings::SettingsRow;
#[cfg(feature = "specialists")]
pub use crate::rows::specialist::SpecialistRow;
pub use crate::rows::statistics::{AnswerGroupRow, FullChatRow, ToolCallsRow};
pub use crate::rows::summary::SummaryRow;
