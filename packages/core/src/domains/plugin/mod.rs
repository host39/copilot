//! `plugin`: skills, rules, workflows, and tool servers that others publish. The user adds the
//! link of a marketplace or a repository, reviews what a plugin puts into their chats, and
//! installs exactly that (docs/adr/006-plugin-marketplace.md).

mod entities;
mod extension;
mod manifest;
mod module;
mod ports;
mod service;

pub use crate::domains::plugin::entities::{
    Catalog, Listed, Plugin, PluginKind, PluginSource, Repository, SourceKind,
};
pub use crate::domains::plugin::extension::USE_PLUGIN;
pub use crate::domains::plugin::module::{Module, ModuleSecret};
pub use crate::domains::plugin::ports::{PersonaPlugin, PluginFetcher, PluginRepository};
pub use crate::domains::plugin::service::{
    NewSource, PLUGIN_CHANGED, PluginChoice, PluginReview, PluginService,
};
