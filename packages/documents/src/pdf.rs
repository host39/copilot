//! The text of a PDF, page by page.

use std::panic::{AssertUnwindSafe, catch_unwind};

use copilot_core::ReadFailure;
use copilot_core::shared::constants::{DOCUMENT_MAX_PAGES, DOCUMENT_TEXT_MAX_BYTES};
use pdf_extract::{Document, PlainTextOutput, output_doc_page};

/// The text of every page, in order. The parser panics on some malformed files; a page it cannot
/// read counts as one without text, unless there is no other.
pub(crate) fn pages(bytes: &[u8]) -> Result<Vec<String>, ReadFailure> {
    let document = catch_unwind(|| open(bytes)).unwrap_or(Err(ReadFailure::Damaged))?;
    let numbers: Vec<u32> = document.get_pages().into_keys().collect();
    if numbers.is_empty() {
        return Err(ReadFailure::Damaged);
    }
    if numbers.len() > DOCUMENT_MAX_PAGES {
        return Err(ReadFailure::TooLarge);
    }
    let mut texts = Vec::with_capacity(numbers.len());
    let mut size = 0;
    let mut unreadable = 0;
    for number in numbers {
        let text = catch_unwind(AssertUnwindSafe(|| page(&document, number)))
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                unreadable += 1;
                String::new()
            });
        size += text.len();
        if size > DOCUMENT_TEXT_MAX_BYTES {
            return Err(ReadFailure::TooLarge);
        }
        texts.push(text);
    }
    if unreadable == texts.len() {
        return Err(ReadFailure::Damaged);
    }
    Ok(texts)
}

/// The parsed file. One encrypted with an empty password opens, as in every viewer.
fn open(bytes: &[u8]) -> Result<Document, ReadFailure> {
    let mut document = Document::load_mem(bytes).map_err(|_| ReadFailure::Damaged)?;
    if document.is_encrypted() {
        document.decrypt("").map_err(|_| ReadFailure::Encrypted)?;
    }
    Ok(document)
}

fn page(document: &Document, number: u32) -> Option<String> {
    let mut text = String::new();
    let mut output = PlainTextOutput::new(&mut text);
    output_doc_page(document, &mut output, number).ok()?;
    Some(text)
}
