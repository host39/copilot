//! `access`: sharing provider connections and tool servers. An administrator shares an item with
//! everyone or with selected users, granted per model (connections) or per server (tool
//! servers). Who may see, use, and change a shared item ([`Access`]), whose rights it runs on
//! ([`Owners`]), and the grants ([`GrantRepository`], [`AccessService`]).

mod owners;
mod ports;
mod service;
mod values;

pub use crate::domains::access::owners::Owners;
pub use crate::domains::access::ports::{GrantRepository, UserGrants};
pub use crate::domains::access::service::{AccessService, ProviderAccess, ServerAccess};
pub use crate::domains::access::values::{Access, Audience, CredentialMode, admin_only};

#[cfg(test)]
mod tests;
