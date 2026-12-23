//! `/devices`: the link the desktop app keeps open so tool servers that run on the user's own
//! computer (`transport` `device`) can answer. The server sends [`DeviceEvent`]s down the link and
//! the app posts a [`DeviceReply`] for each line a program writes. The server names a tool server,
//! never a program: which one runs is the app's own setting.

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

/// `GET /devices/link`.
#[derive(Clone, Debug, Default, Deserialize, Eq, IntoParams, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[into_params(parameter_in = Query)]
pub struct DeviceLinkQuery {
    /// The ids of the tool servers this computer runs, joined by commas (at most 64).
    pub servers: String,
}

/// One event of a device link.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "type")]
pub enum DeviceEvent {
    /// First on every link: its id, for the replies.
    #[serde(rename = "linked", rename_all = "camelCase")]
    Linked { link_id: Uuid },
    /// Start the program of the tool server as a new session.
    #[serde(rename = "open", rename_all = "camelCase")]
    Open { session_id: Uuid, server_id: Uuid },
    /// Write `data` and a line break to the session's stdin.
    #[serde(rename = "message", rename_all = "camelCase")]
    Message { session_id: Uuid, data: String },
    /// End the session's program.
    #[serde(rename = "close", rename_all = "camelCase")]
    Close { session_id: Uuid },
}

/// `POST /devices/links/{id}/replies`: what a session's program wrote, or that it is gone. Post
/// the replies of one session one after another: they are taken in the order they arrive.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "type")]
pub enum DeviceReply {
    /// One line of the program's stdout, without its line break.
    #[serde(rename = "message", rename_all = "camelCase")]
    Message { session_id: Uuid, data: String },
    #[serde(rename = "closed", rename_all = "camelCase")]
    Closed {
        session_id: Uuid,
        reason: DeviceStop,
    },
}

/// Why a session's program is not running.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum DeviceStop {
    /// This computer has no program for the tool server.
    Unknown,
    /// The program's file does not exist.
    NotFound,
    /// The program could not be started.
    NotStarted,
    /// The program ended.
    Exited,
}

/// Where a `device` or a `plugin` tool server runs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    /// The computer's name, as its app sent it; `null` for a plugin, which runs on any device
    /// that allows it.
    pub name: Option<String>,
    /// Copilot is open there now, so the server's tools can be used.
    pub online: bool,
}
