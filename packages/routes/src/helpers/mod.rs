#[cfg(feature = "accounts")]
pub mod auth;
#[cfg(feature = "accounts")]
pub mod bootstrap;
pub mod caller;
pub mod compactions;
#[cfg(feature = "rag")]
pub mod documents;
#[cfg(feature = "accounts")]
pub mod gate;
pub mod models;
#[cfg(feature = "plugins")]
pub mod plugins;
pub mod retention;
pub mod runs;
pub mod scheduler;
#[cfg(feature = "accounts")]
pub mod serve;
pub mod services;
pub mod slots;
#[cfg(feature = "specialists")]
pub mod specialists;
pub mod streams;
pub mod turns;
pub mod worker;

#[cfg(test)]
pub(crate) mod llm_server;
#[cfg(test)]
pub(crate) mod mcp_server;
#[cfg(all(test, feature = "rag"))]
mod search_quality;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
pub(crate) mod unavailable;
