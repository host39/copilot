//! A document that was read.

use crate::domains::file::{DocumentPage, Reading, document_text};
use crate::domains::retrieval::{Piece, page_pieces};

/// The text of a document, ready to store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Document {
    /// The pages with text.
    pub pages: Vec<DocumentPage>,
    pub page_count: u32,
    pub pieces: Vec<Piece>,
}

impl Document {
    /// From the text of every page, in order.
    pub fn new(texts: &[String]) -> Self {
        let pages: Vec<DocumentPage> = (1..)
            .zip(texts)
            .filter_map(|(page, text)| {
                // Postgres stores no NUL in text.
                let text = text.replace('\0', "").trim().to_owned();
                (!text.is_empty()).then_some(DocumentPage { page, text })
            })
            .collect();
        Self {
            page_count: u32::try_from(texts.len()).unwrap_or(u32::MAX),
            pieces: page_pieces(&pages),
            pages,
        }
    }

    pub fn reading(&self) -> Reading {
        let with_text = u32::try_from(self.pages.len()).unwrap_or(u32::MAX);
        Reading::Ready {
            text_bytes: document_text(&self.pages).len() as u64,
            blank_pages: self.page_count.saturating_sub(with_text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_pages_without_text() {
        let texts = ["One\0".to_owned(), " \n ".to_owned(), "Three".to_owned()];
        let document = Document::new(&texts);
        assert_eq!(document.page_count, 3);
        let pages: Vec<(u32, &str)> = document
            .pages
            .iter()
            .map(|page| (page.page, page.text.as_str()))
            .collect();
        assert_eq!(pages, [(1, "One"), (3, "Three")]);
        assert_eq!(
            document.reading(),
            Reading::Ready {
                text_bytes: "[Page 1]\nOne\n\n[Page 3]\nThree".len() as u64,
                blank_pages: 1,
            }
        );
        let scan = Document::new(&[String::new()]);
        let blank = Reading::Ready {
            text_bytes: 0,
            blank_pages: 1,
        };
        assert_eq!(scan.reading(), blank);
    }
}
