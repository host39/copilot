//! The reading process.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use copilot_core::ReadFailure;
use copilot_core::shared::constants::{
    DOCUMENT_MAX_BYTES, DOCUMENT_READER_CPU_SECS, DOCUMENT_READER_MEMORY_BYTES,
};
use nix::sys::resource::{Resource, getrlimit, setrlimit};

use crate::{docx, pdf, picture};

/// Between two pages in the output. A page that holds one gets a line break instead.
pub(crate) const PAGE_BREAK: char = '\u{C}';

/// The exit codes that say why a document has no text.
pub(crate) const FAILURES: [(u8, ReadFailure); 3] = [
    (10, ReadFailure::Damaged),
    (11, ReadFailure::Encrypted),
    (12, ReadFailure::TooLarge),
];

/// Reads the document on stdin and writes its text to stdout, or, with the number of a page as the
/// next argument, the picture of that page. The program's `main` calls it for
/// [`READ_DOCUMENT`](crate::READ_DOCUMENT) before it starts anything else.
pub fn read_document() -> ExitCode {
    match read() {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(failure)) => FAILURES
            .iter()
            .find(|(_, known)| *known == failure)
            .map_or(ExitCode::FAILURE, |(code, _)| ExitCode::from(*code)),
        Err(_) => ExitCode::FAILURE,
    }
}

fn read() -> io::Result<Result<(), ReadFailure>> {
    limit()?;
    // The parser panics on malformed files; the message would hold parts of them.
    std::panic::set_hook(Box::new(|_| {}));
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(DOCUMENT_MAX_BYTES)
        .read_to_end(&mut bytes)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    if let Some(page) = std::env::args().nth(2) {
        let page = page.parse().map_err(io::Error::other)?;
        let Some(picture) = picture::picture(bytes, page) else {
            return Ok(Err(ReadFailure::Damaged));
        };
        out.write_all(&picture)?;
        out.flush()?;
        return Ok(Ok(()));
    }
    let pages = if bytes.starts_with(docx::ZIP) {
        docx::sections(&bytes)
    } else {
        pdf::pages(&bytes)
    };
    let pages = match pages {
        Ok(pages) => pages,
        Err(failure) => return Ok(Err(failure)),
    };
    for (index, page) in pages.iter().enumerate() {
        if index > 0 {
            write!(out, "{PAGE_BREAK}")?;
        }
        out.write_all(page.replace(PAGE_BREAK, "\n").as_bytes())?;
    }
    out.flush()?;
    Ok(Ok(()))
}

/// Limits this process: memory, processor time, no core dump, and no written or newly opened
/// file.
fn limit() -> io::Result<()> {
    // Not the address space: Android's allocator reserves far more of it than it uses.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    lower(Resource::RLIMIT_DATA, DOCUMENT_READER_MEMORY_BYTES)?;
    lower(Resource::RLIMIT_CPU, DOCUMENT_READER_CPU_SECS)?;
    lower(Resource::RLIMIT_CORE, 0)?;
    lower(Resource::RLIMIT_FSIZE, 0)?;
    lower(Resource::RLIMIT_NOFILE, 0)?;
    Ok(())
}

fn lower(resource: Resource, to: u64) -> io::Result<()> {
    let (_, hard) = getrlimit(resource)?;
    let to = to.min(hard);
    setrlimit(resource, to, to)?;
    Ok(())
}
