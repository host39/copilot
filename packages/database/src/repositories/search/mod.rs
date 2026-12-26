//! PostgreSQL `simple` text search for one already-authorized plaintext row at a time.
//!
//! The parser transitions and mark ranges, scoring and headline selection are adapted from
//! PostgreSQL REL_19_0 (5c839a2a08b9b87a349be97371fac6c5a2873b10), under POSTGRES-LICENSE.
//! See src/backend/tsearch/{wparser_def,ts_parse}.c, src/backend/utils/adt/tsrank.c and
//! src/include/common/unicode_nonspacing_table.h in that tree. Only Copilot's positive,
//! unweighted queries are supported. Filtering, scope, limits and tie order belong to callers.

mod chat;
#[cfg(any(feature = "retrieval", test))]
mod exact;
mod headline;
mod queries;
mod scanner;
mod transitions;

use std::borrow::Cow;

pub(crate) use crate::repositories::search::chat::ChatQuery;
#[cfg(test)]
use crate::repositories::search::exact::FileQuery;
#[cfg(any(feature = "retrieval", test))]
pub(crate) use crate::repositories::search::exact::RetrievalQuery;
pub(crate) use crate::repositories::search::queries::chats;
#[cfg(feature = "retrieval")]
pub(crate) use crate::repositories::search::queries::passages;
use crate::repositories::search::scanner::Scanner;

/// libc en_US.utf8 uses simple, per-character lowercase. Full Unicode lowercase would
/// introduce a combining dot for İ and context-sensitive final sigma in Greek.
pub(crate) fn lowercase(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .map(|ch| ch.to_lowercase().next().unwrap_or(ch))
        .collect()
}

// tsvector has 14 position bits and stores fewer than MAXNUMPOS positions per lexeme.
const MAX_POSITION: u16 = 16_383;
const MAX_OCCURRENCES: usize = 255;
const MAX_LEXEME: usize = 2047;
const WEIGHT: f32 = 0.1;

fn normalized(word: &str) -> Cow<'_, str> {
    if word
        .bytes()
        .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
    {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(lowercase(word))
    }
}

/// Terms outside the query still advance the position.
fn words(text: &str) -> impl Iterator<Item = (u16, Cow<'_, str>)> {
    Scanner::new(text)
        .filter(|(kind, raw)| kind.indexed() && raw.len() <= MAX_LEXEME)
        .enumerate()
        .map(|(index, (_, raw))| {
            (
                (index + 1).min(MAX_POSITION as usize) as u16,
                normalized(raw),
            )
        })
}

#[cfg(any(feature = "retrieval", test))]
fn distinct(text: &str) -> Vec<String> {
    let mut terms: Vec<_> = words(text).map(|(_, word)| word.into_owned()).collect();
    terms.sort_unstable();
    terms.dedup();
    terms
}

/// Both chat and file queries parse the original terms a second time. Chat keeps
/// their order and multiplicity, whereas files start from distinct sorted terms.
struct Clauses {
    terms: Vec<String>,
    groups: Vec<Vec<usize>>,
}

impl Clauses {
    fn new(original: Vec<String>) -> Self {
        let parsed: Vec<Vec<_>> = original
            .iter()
            .map(|term| words(term).map(|(_, word)| word).collect())
            .collect();
        let mut terms: Vec<_> = parsed
            .iter()
            .flatten()
            .map(|term| term.to_string())
            .collect();
        terms.sort_unstable();
        terms.dedup();
        let groups = parsed
            .into_iter()
            .map(|clause| {
                clause
                    .into_iter()
                    .filter_map(|word| terms.binary_search_by(|term| term.as_str().cmp(&word)).ok())
                    .collect()
            })
            .collect();
        Self { terms, groups }
    }
}

#[cfg(test)]
mod tests;
