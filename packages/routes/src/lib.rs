//! Copilot's HTTP adapter, as the server and the app of an encrypted account both run it.
//!
//! [`routes::api`] and [`routes::streamed`] have the routes with a person's own data on an
//! [`AppState`], which [`helpers::services::wire`] builds from any storage. Handlers never build services.
//!
//! The feature `accounts` adds what only the server has. Its one entrypoint is `apps/api`, a
//! long-running process (Copilot runs exactly one API process per install), which starts at
//! [`helpers::bootstrap::ApiContext::create`]. Routing: `/health` and `/health/ready` at the root
//! for probes; every other route under `/api` (rsauth's `/api/auth/*` and `/api/admin/users*`,
//! Copilot's routes behind its guard, and in a `docs` build in `local`, `/api/doc` and
//! `/api/ui`); with `WEB_DIR` set, the web bundle for any other `GET`.

pub mod config;
pub mod helpers;
pub mod routes;
#[cfg(feature = "accounts")]
mod server;
pub mod wire;

pub use crate::config::AppState;
#[cfg(feature = "accounts")]
pub use crate::server::{App, AppDependencies, assemble, create_app};
