//! Device tool servers: MCP over the link the Copilot desktop app keeps open.
//!
//! [`Devices`] holds the open links. The API route opens one ([`Devices::link`]) and forwards its
//! [`DeviceCommand`]s to the app as server-sent events; the app starts the program the command
//! names, passes messages to its stdin, and posts each line of its stdout back
//! ([`Devices::deliver`]). [`Devices::connect`] makes a session of that look like a pair of pipes, so
//! a device server speaks MCP through the same rmcp transport, lifecycle, and limits as a stdio
//! server on the API host.
//!
//! A link belongs to one user and one session to one link: a reply for another user's link, or
//! for a session the link does not have, is refused. Dropping a link ends its sessions, and with
//! them the calls that wait. Links live in memory (one server process).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use copilot_core::shared::constants::DEVICE_LINKS_PER_USER;
use copilot_core::{DeviceLinks, DomainError, DomainResult, ToolServerId, UserId, offline};
use rmcp::RoleClient;
use rmcp::transport::async_rw::AsyncRwTransport;
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf, duplex, split,
};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::errors::{TOOL_SERVER_FAILED, TOOL_SERVER_PROTOCOL, TOOL_SERVER_TIMEOUT};
use crate::stdio::TOOL_SERVER_START;

/// Commands waiting for the app, and replies waiting for one session.
const QUEUE: usize = 32;
/// The buffer of a session's pipes.
const PIPE_BYTES: usize = 64 * 1024;

/// The MCP transport over a session's pipes.
pub(crate) type Pipes =
    AsyncRwTransport<RoleClient, ReadHalf<DuplexStream>, WriteHalf<DuplexStream>>;

/// What the app is asked to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceCommand {
    /// Start the program of `server_id` as `session`.
    Open {
        session: Uuid,
        server_id: ToolServerId,
    },
    /// Write one line to the session's stdin.
    Message { session: Uuid, data: String },
    /// End the session's program.
    Close { session: Uuid },
}

/// What the app says about a session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceReply {
    /// One line of the program's stdout.
    Message(String),
    /// The program ended or never started.
    Closed(DeviceStop),
}

/// Why a session's program is not running.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceStop {
    /// This computer has no program for the server.
    Unknown,
    NotFound,
    NotStarted,
    Exited,
}

/// A link or session that is not there (any more).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Gone;

/// Every user's open links.
#[derive(Default)]
pub struct Devices {
    /// Oldest first.
    users: Mutex<HashMap<UserId, VecDeque<Link>>>,
}

struct Link {
    id: Uuid,
    servers: HashSet<ToolServerId>,
    commands: mpsc::Sender<DeviceCommand>,
    sessions: HashMap<Uuid, Session>,
}

#[derive(Clone)]
struct Session {
    lines: mpsc::Sender<String>,
    stop: Stop,
}

/// Why the session ended, once the app said so.
pub(crate) type Stop = Arc<OnceLock<DeviceStop>>;

/// One app's open link; dropping it closes the link and its sessions.
pub struct DeviceLink {
    devices: Arc<Devices>,
    user: UserId,
    id: Uuid,
    commands: mpsc::Receiver<DeviceCommand>,
}

impl DeviceLink {
    /// Names the link in [`Devices::deliver`].
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// The next command; `None` once a newer link of the user took this one's place.
    pub async fn next(&mut self) -> Option<DeviceCommand> {
        self.commands.recv().await
    }
}

impl Drop for DeviceLink {
    fn drop(&mut self) {
        let mut users = self.devices.lock();
        if let Some(links) = users.get_mut(&self.user) {
            links.retain(|link| link.id != self.id);
            if links.is_empty() {
                users.remove(&self.user);
            }
        }
        tracing::info!(user_id = %self.user, link_id = %self.id, "mcp.device.unlinked");
    }
}

impl Devices {
    /// Opens a link of `user` for an app that runs `servers`. Past `DEVICE_LINKS_PER_USER` the
    /// user's oldest link ends.
    pub fn link(
        self: &Arc<Self>,
        user: UserId,
        servers: impl IntoIterator<Item = ToolServerId>,
    ) -> DeviceLink {
        let id = Uuid::new_v4();
        let (sender, commands) = mpsc::channel(QUEUE);
        let link = Link {
            id,
            servers: servers.into_iter().collect(),
            commands: sender,
            sessions: HashMap::new(),
        };
        tracing::info!(user_id = %user, link_id = %id, servers = link.servers.len(), "mcp.device.linked");
        let mut users = self.lock();
        let links = users.entry(user).or_default();
        while links.len() >= DEVICE_LINKS_PER_USER {
            links.pop_front();
        }
        links.push_back(link);
        DeviceLink {
            devices: Arc::clone(self),
            user,
            id,
            commands,
        }
    }

    /// Hands the app's `reply` to a session of link `link` of `user`; waits while the session's
    /// queue is full, so a chatty program is slowed down instead of buffered.
    pub async fn deliver(
        &self,
        user: UserId,
        link: Uuid,
        session: Uuid,
        reply: DeviceReply,
    ) -> Result<(), Gone> {
        let found = self
            .with_link(user, link, |link| match reply {
                DeviceReply::Message(_) => link.sessions.get(&session).cloned(),
                // Without its sender the session's stdout ends.
                DeviceReply::Closed(_) => link.sessions.remove(&session),
            })
            .flatten()
            .ok_or(Gone)?;
        match reply {
            DeviceReply::Message(line) => found.lines.send(line).await.map_err(|_| Gone),
            DeviceReply::Closed(stop) => {
                let _ = found.stop.set(stop);
                Ok(())
            }
        }
    }

    /// Starts `server`'s program on the newest linked computer of `user` that has it, as a pair
    /// of pipes whose lines are capped at `max_bytes`. Dropping the pipes ends the program.
    pub(crate) async fn connect(
        self: &Arc<Self>,
        user: UserId,
        server_id: ToolServerId,
        max_bytes: usize,
    ) -> DomainResult<(Pipes, Stop)> {
        let session = Uuid::new_v4();
        let stop = Stop::default();
        let (lines, replies) = mpsc::channel(QUEUE);
        let (link, commands) = self.serving(user, server_id).ok_or_else(offline)?;
        // The session is added with its command, after the only wait: a caller that gives up on an
        // app that reads no more leaves none behind.
        let place = commands.reserve().await.map_err(|_| offline())?;
        let entry = Session {
            lines,
            stop: Arc::clone(&stop),
        };
        self.with_link(user, link, |link| link.sessions.insert(session, entry))
            .ok_or_else(offline)?;
        place.send(DeviceCommand::Open { session, server_id });
        tracing::info!(server_id = %server_id, link_id = %link, session_id = %session, "mcp.device.opened");

        let (ours, theirs) = duplex(PIPE_BYTES);
        let (stdin, stdout) = split(theirs);
        tokio::spawn(receive(replies, stdout));
        let devices = Arc::clone(self);
        tokio::spawn(async move {
            send(session, stdin, &commands).await;
            devices.with_link(user, link, |link| link.sessions.remove(&session));
            let _ = commands.send(DeviceCommand::Close { session }).await;
            tracing::info!(server_id = %server_id, session_id = %session, "mcp.device.closed");
        });
        let (read, write) = split(ours);
        let pipes = AsyncRwTransport::new_client(read, write).with_max_line_length(max_bytes);
        Ok((pipes, stop))
    }

    /// The newest link of `user` that has `server_id`, and where its commands go.
    fn serving(
        &self,
        user: UserId,
        server_id: ToolServerId,
    ) -> Option<(Uuid, mpsc::Sender<DeviceCommand>)> {
        let users = self.lock();
        let mut links = users.get(&user)?.iter().rev();
        let link = links.find(|link| link.servers.contains(&server_id))?;
        Some((link.id, link.commands.clone()))
    }

    fn with_link<R>(&self, user: UserId, id: Uuid, with: impl FnOnce(&mut Link) -> R) -> Option<R> {
        self.lock()
            .get_mut(&user)?
            .iter_mut()
            .find(|link| link.id == id)
            .map(with)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<UserId, VecDeque<Link>>> {
        self.users.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DeviceLinks for Devices {
    fn online(&self, user: UserId, server: ToolServerId) -> bool {
        self.lock()
            .get(&user)
            .is_some_and(|links| links.iter().any(|link| link.servers.contains(&server)))
    }
}

/// Sends each line rmcp writes as a command, until rmcp closes the pipe or the link ends.
async fn send(
    session: Uuid,
    stdin: ReadHalf<DuplexStream>,
    commands: &mpsc::Sender<DeviceCommand>,
) {
    let mut lines = BufReader::new(stdin).lines();
    while let Ok(Some(data)) = lines.next_line().await {
        let message = DeviceCommand::Message { session, data };
        if commands.send(message).await.is_err() {
            return;
        }
    }
}

/// Writes each reply as a line for rmcp to read; the pipe ends with the session.
async fn receive(mut replies: mpsc::Receiver<String>, mut stdout: WriteHalf<DuplexStream>) {
    while let Some(line) = replies.recv().await {
        let written = async {
            stdout.write_all(line.as_bytes()).await?;
            stdout.write_all(b"\n").await
        };
        if written.await.is_err() {
            return;
        }
    }
    let _ = stdout.shutdown().await;
}

/// Why a session did not become an MCP connection.
pub(crate) fn handshake_failed(
    stop: Option<DeviceStop>,
    timeout: bool,
    protocol: bool,
) -> DomainError {
    let (message, code) = match stop {
        Some(DeviceStop::Unknown) => (
            "The computer no longer has this tool server's program. Add it again there.",
            TOOL_SERVER_START,
        ),
        Some(DeviceStop::NotFound) => (
            "The tool server's program was not found on the computer. Check the command.",
            TOOL_SERVER_START,
        ),
        Some(DeviceStop::NotStarted) => (
            "The tool server's program could not be started on the computer.",
            TOOL_SERVER_START,
        ),
        Some(DeviceStop::Exited) => (
            "The tool server's program on the computer ended before the MCP handshake finished. Run the command in a terminal there to see why.",
            TOOL_SERVER_FAILED,
        ),
        None if timeout => (
            "The tool server's program on the computer did not finish the MCP handshake in time, so it was stopped.",
            TOOL_SERVER_TIMEOUT,
        ),
        None if protocol => (
            "The tool server's program on the computer did not answer with MCP on its standard output. Check its arguments.",
            TOOL_SERVER_PROTOCOL,
        ),
        None => return offline(),
    };
    DomainError::upstream(message, code)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_caller_that_gives_up_on_a_silent_app_leaves_no_session() {
        let devices = Arc::new(Devices::default());
        let (user, server) = (UserId::new(Uuid::now_v7()), ToolServerId::generate());
        let link = devices.link(user, [server]);
        let mut open = Vec::new();
        for _ in 0..QUEUE {
            open.push(devices.connect(user, server, 1_024).await.expect("queued"));
        }
        let waiting = devices.connect(user, server, 1_024);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), waiting)
                .await
                .is_err(),
            "the app reads nothing"
        );
        let sessions = devices.with_link(user, link.id(), |link| link.sessions.len());
        assert_eq!(sessions, Some(QUEUE));
    }
}
