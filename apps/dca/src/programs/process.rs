//! One running program: started without a shell, as the leader of its own process group, in the
//! user's home folder and environment. Lines go to its stdin and come from its stdout; its stderr
//! is the app's own. It ends when its [`Running`] is dropped: its stdin closes, then `SIGTERM`,
//! then `SIGKILL`, each after [`GRACE`], and whatever it started ends with it. [`Groups`] knows
//! every program until it is gone, so quitting also ends one that is still within its grace.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

use crate::programs::store::Program;
use crate::programs::{Event, Stop};

/// How long a program gets to end by itself, and again after `SIGTERM`.
const GRACE: Duration = Duration::from_secs(2);
/// The longest line passed on, the server's own limit for one MCP message
/// (`MCP_RESPONSE_MAX_BYTES`).
const LINE_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Lines waiting for the program to read them.
const QUEUE: usize = 32;

/// The process groups of the programs that run or are ending.
#[derive(Clone, Default)]
pub struct Groups(Arc<Mutex<HashSet<Pid>>>);

impl Groups {
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Kills them all at once, with everything they started: the app is quitting.
    pub fn kill(&self) {
        for group in self.lock().drain() {
            let _ = killpg(group, Signal::SIGKILL);
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashSet<Pid>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A started program; dropping it ends the program.
pub struct Running {
    stdin: mpsc::Sender<String>,
    /// Dropped with this, which tells the program's task to end it.
    _stop: oneshot::Sender<()>,
}

impl Running {
    /// Where its next lines go.
    pub fn stdin(&self) -> mpsc::Sender<String> {
        self.stdin.clone()
    }

    pub fn ended(&self) -> bool {
        self.stdin.is_closed()
    }
}

/// Starts `program` in `folder`, as one of `groups`. `report` hears its lines and, last, its end.
pub fn start(
    program: &Program,
    folder: Option<&Path>,
    groups: &Groups,
    report: impl Fn(Event) + Send + Sync + 'static,
) -> Result<Running, Stop> {
    // Tokio's process driver belongs to a runtime.
    let runtime = tauri::async_runtime::handle();
    let _entered = runtime.inner().enter();
    let mut command = Command::new(&program.command);
    command.args(&program.args);
    let mount = std::env::var_os("APPDIR");
    for name in of_the_appimage(std::env::vars_os(), mount.as_deref()) {
        command.env_remove(name);
    }
    command
        .envs(&program.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        ErrorKind::NotFound => Stop::NotFound,
        _ => Stop::NotStarted,
    })?;
    let group = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .map(Pid::from_raw)
        .ok_or(Stop::NotStarted)?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Stop::NotStarted);
    };
    groups.lock().insert(group);
    let groups = groups.clone();
    let (sender, lines) = mpsc::channel(QUEUE);
    let (stop, stopped) = oneshot::channel();
    tauri::async_runtime::spawn(async move {
        let writer = tauri::async_runtime::spawn(write(stdin, lines));
        tokio::select! {
            () = read(stdout, &report) => {}
            _ = stopped => {}
        }
        // Closes its stdin.
        writer.abort();
        let _ = writer.await;
        end(child, group).await;
        groups.lock().remove(&group);
        report(Event::Closed {
            reason: Stop::Exited,
        });
    });
    Ok(Running {
        stdin: sender,
        _stop: stop,
    })
}

/// The variables an AppImage sets for itself: they point into its mount, and a program that
/// inherited them would load the app's libraries instead of the system's.
fn of_the_appimage(
    variables: impl Iterator<Item = (OsString, OsString)>,
    mount: Option<&std::ffi::OsStr>,
) -> Vec<OsString> {
    let Some(mount) = mount
        .and_then(|mount| mount.to_str())
        .filter(|m| !m.is_empty())
    else {
        return Vec::new();
    };
    variables
        .filter(|(name, value)| name != "PATH" && value.to_string_lossy().contains(mount))
        .map(|(name, _)| name)
        .collect()
}

async fn write(mut stdin: ChildStdin, mut lines: mpsc::Receiver<String>) {
    while let Some(line) = lines.recv().await {
        let written = async {
            stdin.write_all(line.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.flush().await
        };
        if written.await.is_err() {
            return;
        }
    }
}

/// Reports each line until the output ends or a line is longer than [`LINE_MAX_BYTES`].
async fn read(stdout: impl AsyncRead + Unpin, report: &(impl Fn(Event) + Sync)) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        let chunk = match reader.fill_buf().await {
            Ok([]) | Err(_) => return,
            Ok(chunk) => chunk,
        };
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let part = &chunk[..newline.unwrap_or(chunk.len())];
        if line.len() + part.len() > LINE_MAX_BYTES {
            return;
        }
        line.extend_from_slice(part);
        let used = part.len() + usize::from(newline.is_some());
        reader.consume(used);
        if newline.is_some() {
            let data = String::from_utf8_lossy(&line).trim().to_owned();
            line.clear();
            if !data.is_empty() {
                report(Event::Message { data });
            }
        }
    }
}

async fn end(mut child: Child, group: Pid) {
    if tokio::time::timeout(GRACE, child.wait()).await.is_err() {
        let _ = killpg(group, Signal::SIGTERM);
        let _ = tokio::time::timeout(GRACE, child.wait()).await;
    }
    // The program may be gone; what it started may not be.
    let _ = killpg(group, Signal::SIGKILL);
    let _ = child.wait().await;
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    fn shell(script: &str) -> Program {
        Program {
            origin: "https://copilot.example.com".to_owned(),
            command: "sh".to_owned(),
            args: vec!["-c".to_owned(), script.to_owned()],
            env: BTreeMap::from([("GREETING".to_owned(), "hello $HOME".to_owned())]),
        }
    }

    fn started(script: &str) -> (Running, Receiver<Event>) {
        started_in(&Groups::default(), script)
    }

    fn started_in(groups: &Groups, script: &str) -> (Running, Receiver<Event>) {
        let (sender, events) = channel();
        let running = start(&shell(script), None, groups, move |event| {
            let _ = sender.send(event);
        })
        .expect("sh starts");
        (running, events)
    }

    fn message(events: &Receiver<Event>) -> String {
        match events.recv_timeout(WAIT).expect("an event") {
            Event::Message { data } => data,
            closed => panic!("{closed:?}"),
        }
    }

    const CLOSED: Event = Event::Closed {
        reason: Stop::Exited,
    };

    #[test]
    fn passes_lines_both_ways_and_ends_with_its_input() {
        let (running, events) =
            started("echo \"$GREETING\"; while read -r line; do echo \"got $line\"; done");
        assert_eq!(message(&events), "hello $HOME", "no shell expands a value");
        for line in ["one", "two"] {
            running
                .stdin()
                .blocking_send(line.to_owned())
                .expect("it reads");
            assert_eq!(message(&events), format!("got {line}"));
        }
        let dropped = Instant::now();
        drop(running);
        assert_eq!(events.recv_timeout(WAIT).expect("its end"), CLOSED);
        assert!(dropped.elapsed() < GRACE, "it was not waited for");
    }

    #[test]
    fn a_program_that_stays_is_killed_with_what_it_started() {
        let (running, events) = started("trap '' TERM; sleep 60 & echo $!; wait; sleep 60");
        let child: i32 = message(&events).parse().expect("a process id");
        drop(running);
        assert_eq!(events.recv_timeout(WAIT).expect("its end"), CLOSED);
        killed(child, WAIT);
    }

    #[test]
    fn quitting_kills_a_program_that_is_still_ending() {
        let groups = Groups::default();
        let (running, events) = started_in(&groups, "trap '' TERM; echo $$; sleep 60; sleep 60");
        let program: i32 = message(&events).parse().expect("a process id");
        drop(running);
        assert_eq!(groups.len(), 1, "it has its grace");
        groups.kill();
        killed(program, GRACE / 2);
        assert_eq!(events.recv_timeout(WAIT).expect("its end"), CLOSED);
        assert_eq!(groups.len(), 0);
    }

    /// Waits until process `id` is gone; init may take a moment to collect it.
    fn killed(id: i32, limit: Duration) {
        let started = Instant::now();
        while alive(id) {
            assert!(started.elapsed() < limit, "process {id} lives on");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether process `id` runs (a zombie does not).
    fn alive(id: i32) -> bool {
        std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
    }

    #[test]
    fn reports_a_program_that_ends_or_never_starts() {
        let (running, events) = started("echo bye");
        assert_eq!(message(&events), "bye");
        assert_eq!(events.recv_timeout(WAIT).expect("its end"), CLOSED);
        assert!(running.ended());
        let missing = Program {
            command: "copilot-no-such-program".to_owned(),
            ..shell("")
        };
        assert_eq!(
            start(&missing, None, &Groups::default(), |_| ()).err(),
            Some(Stop::NotFound)
        );
    }

    #[test]
    fn leaves_the_appimages_own_variables_out() {
        let variables = || {
            [
                ("LD_LIBRARY_PATH", "/tmp/.mount_abc/usr/lib"),
                ("APPDIR", "/tmp/.mount_abc"),
                ("PATH", "/tmp/.mount_abc/usr/bin:/usr/bin"),
                ("HOME", "/home/me"),
            ]
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .into_iter()
        };
        let mount = OsString::from("/tmp/.mount_abc");
        assert_eq!(
            of_the_appimage(variables(), Some(&mount)),
            ["LD_LIBRARY_PATH", "APPDIR"]
        );
        assert!(of_the_appimage(variables(), None).is_empty());
    }
}
