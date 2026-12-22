//! A document that was read.

use crate::domains::file::{DocumentPage, FileKind, MediaType, Reading, document_text, estimate};
use crate::domains::retrieval::{Piece, page_pieces, section_pieces};

/// The text of a document, ready to store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Document {
    media: MediaType,
    /// The pages with text.
    pub pages: Vec<DocumentPage>,
    /// `None` for a Word file, which has no fixed pages.
    pub page_count: Option<u32>,
    pub pieces: Vec<Piece>,
}

impl Document {
    /// From the text of every page or section, in order.
    pub fn new(media: MediaType, texts: &[String]) -> Self {
        let pages: Vec<DocumentPage> = (1..)
            .zip(texts)
            .filter_map(|(page, text)| {
                // Postgres stores no NUL in text.
                let text = text.replace('\0', "").trim().to_owned();
                (!text.is_empty()).then_some(DocumentPage {
                    page,
                    text,
                    scanned: false,
                })
            })
            .collect();
        let word = media.kind() == FileKind::Word;
        Self {
            media,
            page_count: (!word).then(|| u32::try_from(texts.len()).unwrap_or(u32::MAX)),
            pieces: if word {
                section_pieces(&pages)
            } else {
                page_pieces(&pages)
            },
            pages,
        }
    }

    pub fn reading(&self) -> Reading {
        let with_text = u32::try_from(self.pages.len()).unwrap_or(u32::MAX);
        let blank_pages = self
            .page_count
            .map_or(0, |pages| pages.saturating_sub(with_text));
        Reading::Ready {
            text_bytes: self.text_bytes(),
            blank_pages,
            unscanned_pages: blank_pages,
            scan_requested: false,
        }
    }

    /// What the file costs in a model's context, where only its text tells.
    pub fn token_estimate(&self) -> Option<u32> {
        (self.media.kind() == FileKind::Word)
            .then(|| estimate(MediaType::Text, self.text_bytes(), None, None))
    }

    fn text_bytes(&self) -> u64 {
        document_text(self.media, &self.pages).len() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_pages_without_text() {
        let texts = ["One\0".to_owned(), " \n ".to_owned(), "Three".to_owned()];
        let document = Document::new(MediaType::Pdf, &texts);
        assert_eq!(document.page_count, Some(3));
        assert_eq!(document.token_estimate(), None);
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
                unscanned_pages: 1,
                scan_requested: false,
            }
        );
        let scan = Document::new(MediaType::Pdf, &[String::new()]);
        let blank = Reading::Ready {
            text_bytes: 0,
            blank_pages: 1,
            unscanned_pages: 1,
            scan_requested: false,
        };
        assert_eq!(scan.reading(), blank);
    }

    #[test]
    fn a_word_file_has_headings_instead_of_pages() {
        let texts = ["Before".to_owned(), "# Care\nWash it cold.".to_owned()];
        let document = Document::new(MediaType::Docx, &texts);
        assert_eq!(document.page_count, None);
        let headings: Vec<Option<&str>> = document
            .pieces
            .iter()
            .map(|piece| piece.heading.as_deref())
            .collect();
        assert_eq!(headings, [None, Some("Care")]);
        assert_eq!(document.token_estimate(), Some(7));
        let ready = Reading::Ready {
            text_bytes: "Before\n\n# Care\nWash it cold.".len() as u64,
            blank_pages: 0,
            unscanned_pages: 0,
            scan_requested: false,
        };
        assert_eq!(document.reading(), ready);
    }
}
