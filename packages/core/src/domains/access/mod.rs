//! `access`: who may use provider connections and tool servers. The providers file says whether a
//! connection is for everyone or for selected users, and an administrator grants those its
//! models one by one. An administrator shares a tool server with everyone or with selected
//! users. Who may see, use, and change a shared item ([`Access`]), whose rights it runs on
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
