//! Cross-cutting domain types: ids, the caller, errors, constants, secrets, network policy,
//! response size caps, base URLs, custom request headers, reasoning levels, LiteLLM tags, replaceable settings, and list options.

pub mod actor;
pub mod base_url;
pub mod builtin_tool;
pub mod caps;
pub mod constants;
pub mod errors;
pub mod headers;
pub mod ids;
pub mod net;
pub mod reasoning;
pub mod secret;
pub mod slot;
pub mod tags;
pub mod text;
pub mod types;
