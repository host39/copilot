//! Device tool servers: a program on the user's own computer that speaks MCP over its stdin and
//! stdout, started there by the Copilot desktop app.
//!
//! The program, its arguments, and its environment stay on that computer: the server stores only
//! the computer's name, so nothing it holds or sends can choose what the computer runs. While the
//! app is open it keeps a link to the server ([`DeviceLinks`]) that carries the MCP messages.
//! Every user may add their own; a device server is never shared, since other users' chats would
//! then run programs on its owner's computer.
//!
//! A plugin's module (docs/adr/014-plugins-on-your-device.md) answers over the same link, on any
//! of the user's devices that allows it.

use crate::shared::constants::DEVICE_NAME_MAX_CHARS;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ToolServerId, UserId};
use crate::shared::text;

/// The code of a call to a device server whose computer has no open link.
pub const DEVICE_OFFLINE: &str = "DEVICE_OFFLINE";

/// Which devices have the app open now.
pub trait DeviceLinks: Send + Sync {
    /// Whether an app of `user` that runs `server` is linked.
    fn online(&self, user: UserId, server: ToolServerId) -> bool;
}

/// The computer's name as the app sends it, one line.
pub(crate) fn device_name(name: &str) -> DomainResult<String> {
    text::name(name, "Computer name", "device", DEVICE_NAME_MAX_CHARS)
}

/// The failure of a server on a device, while none that runs it has an open link.
pub fn offline() -> DomainError {
    DomainError::upstream(
        "No device that runs this tool server is connected. Open Copilot on one.",
        DEVICE_OFFLINE,
    )
}
