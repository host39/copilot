//! HTTP cross-cutting concerns for axum apps.
//!
//! Layer order in `apps/api` (outermost first): [`cors()`], [`request_id()`],
//! [`request_logger()`], [`security_headers()`], then [`catch_panics()`] around the routes. Handlers return `Result<_, HttpError>` and let
//! [`HttpError`] map domain errors to status codes and the shared error body.
//!
//! Authentication is not here: rsauth's guard protects the `/api` routes (wired in
//! `apps/api`). This crate must not depend on `copilot-database` or any rsauth crate.

pub mod cors;
pub mod error_handler;
pub mod extract;
pub mod headers;
pub mod panics;
pub mod request_id;
pub mod request_logger;

pub use crate::cors::{CorsOptions, cors, origin};
pub use crate::error_handler::{HttpError, method_not_allowed, not_found};
pub use crate::extract::JsonBody;
pub use crate::headers::security_headers;
pub use crate::panics::catch_panics;
pub use crate::request_id::{REQUEST_ID_HEADER, request_id};
pub use crate::request_logger::request_logger;
