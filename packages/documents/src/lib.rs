//! Reads the text of untrusted documents (`copilot_core::DocumentReader`).
//!
//! A crafted file can make a parser crash, hang, or fill the memory. So [`ChildReader`] starts a
//! process for each document, the server's own program with the argument [`READ_DOCUMENT`], and
//! that process ([`read_document`]) limits itself, takes the bytes from its stdin, and writes the
//! text, or the picture of one page, to its stdout. It has an empty environment and opens no file. Whatever happens to it, the
//! server only sees how it ended.

mod child;
mod docx;
mod parent;
mod pdf;
mod picture;

pub use crate::child::read_document;
pub use crate::parent::{ChildReader, READ_DOCUMENT};
