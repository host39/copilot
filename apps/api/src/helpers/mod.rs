pub mod auth;
pub mod bootstrap;
pub mod compactions;
#[cfg(feature = "rag")]
pub mod documents;
pub mod gate;
pub mod models;
#[cfg(feature = "plugins")]
pub mod plugins;
pub mod runs;
pub mod scheduler;
pub mod serve;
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
