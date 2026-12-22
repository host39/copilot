//! `settings`: a user's personal settings (personal instructions, summaries of long
//! chats).

mod entities;
mod ports;
mod service;

pub use crate::domains::settings::entities::{Switches, UserSettings};
pub use crate::domains::settings::ports::SettingsRepository;
pub use crate::domains::settings::service::{SettingsService, SettingsUpdate};
