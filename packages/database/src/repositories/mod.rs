//! `sqlx` implementations of the repository traits (ports) defined in `copilot-core`.
//!
//! [`PgStore`] is the database adapter: one store over the pool that implements every repository
//! port, so the composition root wires it once (`ChatRepositories::shared`). Each port has its
//! own module, and `jsonb` columns go through the versioned records in `copilot-records`.
//!
//! Every port method is implemented. Timestamps a repository sets itself come from the `Clock`
//! given to [`PgStore::new`]. Domain rules stay in core: where a write depends on the row's
//! current state (a decision, a run record), the repository locks the row, applies the core
//! entity's method, and writes the result. Map driver errors with
//! `store::failed("database.<table>.<operation>.failed")` and unreadable stored values with
//! `values::invalid("database.<table>.<column>.invalid")`.

mod chats;
mod content;
#[cfg(feature = "rag")]
mod documents;
mod encryption;
mod files;
mod grants;
#[cfg(feature = "memory")]
mod memories;
mod notes;
mod personas;
#[cfg(feature = "plugins")]
mod plugins;
mod providers;
mod retention;
#[cfg(feature = "retrieval")]
mod retrieval;
mod scan;
mod schedules;
mod search;
mod settings;
mod statistics;
pub mod store;
mod summaries;
mod tool_identity;
mod tools;
#[cfg(feature = "rag")]
mod vectors;

pub use crate::repositories::store::PgStore;
