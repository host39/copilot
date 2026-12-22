//! Starts the reading process and takes its answer.

use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use copilot_core::shared::constants::{
    DOCUMENT_MAX_PAGES, DOCUMENT_READER_TIMEOUT_SECS, DOCUMENT_TEXT_MAX_BYTES,
};
use copilot_core::{DocumentReader, DomainError, DomainResult, ReadFailure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

use crate::child::{FAILURES, PAGE_BREAK};

/// The argument that makes the server's program a reading process.
pub const READ_DOCUMENT: &str = "read-document";

/// The exit code of a Rust program that panicked.
const PANICKED: i32 = 101;

/// Reads each document in a new process of `program`.
#[derive(Clone, Debug)]
pub struct ChildReader {
    program: PathBuf,
    timeout: Duration,
}

impl ChildReader {
    /// `program` runs [`read_document`](crate::read_document) for the argument
    /// [`READ_DOCUMENT`].
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            timeout: Duration::from_secs(DOCUMENT_READER_TIMEOUT_SECS),
        }
    }

    /// The running program.
    pub fn current() -> io::Result<Self> {
        Ok(Self::new(std::env::current_exe()?))
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

#[async_trait]
impl DocumentReader for ChildReader {
    async fn read(&self, bytes: Bytes) -> DomainResult<Result<Vec<String>, ReadFailure>> {
        let child = Command::new(&self.program)
            .arg(READ_DOCUMENT)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // Also when the server stops in the middle of a document.
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| DomainError::internal("documents.reader.start.failed", error))?;
        match tokio::time::timeout(self.timeout, answer(child, bytes)).await {
            Ok(answer) => {
                answer.map_err(|error| DomainError::internal("documents.reader.read.failed", error))
            }
            Err(_) => Ok(Err(ReadFailure::TooComplex)),
        }
    }
}

async fn answer(mut child: Child, bytes: Bytes) -> io::Result<Result<Vec<String>, ReadFailure>> {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("no pipes"));
    };
    // A process that ends early closes the pipe; how it ended says more than that error.
    let send = async {
        let _ = stdin.write_all(&bytes).await;
        drop(stdin);
        drop(bytes);
    };
    let most = DOCUMENT_TEXT_MAX_BYTES + DOCUMENT_MAX_PAGES;
    let mut text = Vec::new();
    let mut stdout = stdout.take(most as u64 + 1);
    let receive = stdout.read_to_end(&mut text);
    let ((), received) = tokio::join!(send, receive);
    received?;
    if text.len() > most {
        return Ok(Err(ReadFailure::TooLarge));
    }
    let status = child.wait().await?;
    if status.success() {
        let text = String::from_utf8_lossy(&text);
        return Ok(Ok(text.split(PAGE_BREAK).map(str::to_owned).collect()));
    }
    failure(status).map(Err)
}

/// Why the process gave no text. A signal is a limit it ran into, or a crash.
fn failure(status: ExitStatus) -> io::Result<ReadFailure> {
    match status.code() {
        None | Some(PANICKED) => Ok(ReadFailure::TooComplex),
        Some(code) => FAILURES
            .iter()
            .find(|(known, _)| i32::from(*known) == code)
            .map(|(_, failure)| *failure)
            .ok_or_else(|| io::Error::other(format!("the reader ended with {code}"))),
    }
}
