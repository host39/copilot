//! The reading process as a program of its own, for the Android app: an app there is a library, so it
//! cannot start itself.

use std::process::ExitCode;

fn main() -> ExitCode {
    copilot_documents::read_document()
}
