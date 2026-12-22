//! Starts the reading process and takes its answer.

use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use copilot_core::shared::constants::{
    DOCUMENT_MAX_PAGES, DOCUMENT_READER_TIMEOUT_SECS, DOCUMENT_TEXT_MAX_BYTES,
    SCAN_PICTURE_MAX_BYTES,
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

impl ChildReader {
    /// What a process that gets `bytes` writes, at most `most` bytes.
    async fn run(
        &self,
        page: Option<u32>,
        bytes: Bytes,
        most: usize,
    ) -> DomainResult<Result<Vec<u8>, ReadFailure>> {
        let child = Command::new(&self.program)
            .arg(READ_DOCUMENT)
            .args(page.map(|page| page.to_string()))
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // Also when the server stops in the middle of a document.
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| DomainError::internal("documents.reader.start.failed", error))?;
        match tokio::time::timeout(self.timeout, answer(child, bytes, most)).await {
            Ok(answer) => {
                answer.map_err(|error| DomainError::internal("documents.reader.read.failed", error))
            }
            Err(_) => Ok(Err(ReadFailure::TooComplex)),
        }
    }
}

#[async_trait]
impl DocumentReader for ChildReader {
    async fn read(&self, bytes: Bytes) -> DomainResult<Result<Vec<String>, ReadFailure>> {
        let most = DOCUMENT_TEXT_MAX_BYTES + DOCUMENT_MAX_PAGES;
        let text = self.run(None, bytes, most).await?;
        Ok(text.map(|text| {
            let text = String::from_utf8_lossy(&text);
            text.split(PAGE_BREAK).map(str::to_owned).collect()
        }))
    }

    async fn picture(&self, bytes: Bytes, page: u32) -> DomainResult<Option<Bytes>> {
        let picture = self.run(Some(page), bytes, SCAN_PICTURE_MAX_BYTES).await?;
        Ok(picture.ok().map(Bytes::from))
    }
}

async fn answer(
    mut child: Child,
    bytes: Bytes,
    most: usize,
) -> io::Result<Result<Vec<u8>, ReadFailure>> {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("no pipes"));
    };
    // A process that ends early closes the pipe; how it ended says more than that error.
    let send = async {
        let _ = stdin.write_all(&bytes).await;
        drop(stdin);
        drop(bytes);
    };
    let mut output = Vec::new();
    let mut stdout = stdout.take(most as u64 + 1);
    let receive = stdout.read_to_end(&mut output);
    let ((), received) = tokio::join!(send, receive);
    received?;
    if output.len() > most {
        return Ok(Err(ReadFailure::TooLarge));
    }
    let status = child.wait().await?;
    if status.success() {
        return Ok(Ok(output));
    }
    failure(status).map(Err)
}

/// Why the process gave nothing. A signal is a limit it ran into, or a crash.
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
