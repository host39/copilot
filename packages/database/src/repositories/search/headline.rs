//! Single-fragment ts_headline with empty selection markers, MinWords=8 and MaxWords=24.
//! Only the few winning message rows need raw tokens and their original capitalization.

use crate::repositories::search::scanner::{Kind, Scanner, whitespace};
use crate::repositories::search::{Clauses, MAX_LEXEME, MAX_POSITION, normalized};

const MIN_WORDS: usize = 8;
const MAX_WORDS: usize = 24;

struct Token<'a> {
    text: &'a str,
    kind: Kind,
    start: usize,
    matched: bool,
}

impl Token<'_> {
    fn word(&self) -> bool {
        !self.kind.aggregate() && !matches!(self.kind, Kind::Tag | Kind::Space)
    }

    fn good_end(&self) -> bool {
        self.word()
            && self.text.len() > 3
            && !matches!(
                self.kind,
                Kind::Scientific
                    | Kind::Version
                    | Kind::Decimal
                    | Kind::Signed
                    | Kind::Unsigned
                    | Kind::Protocol
                    | Kind::Entity
            )
    }
}

/// A token matching several query operands counts several times during selection,
/// but only its first entry is interesting and rendered. Keep one span and virtual
/// offsets rather than allocating a token for every duplicate operand.
struct Document<'a> {
    tokens: Vec<Token<'a>>,
    hits: Vec<(u16, usize, usize)>,
    len: usize,
}

impl<'a> Document<'a> {
    fn parse(plan: &Clauses, text: &'a str) -> (Self, Vec<Vec<u16>>) {
        let mut positions = vec![Vec::new(); plan.terms.len()];
        let mut copies = vec![0; plan.terms.len()];
        for &term in plan.groups.iter().flatten() {
            copies[term] += 1;
        }
        let mut doc = Self {
            tokens: Vec::new(),
            hits: Vec::new(),
            len: 0,
        };
        let mut pos = 0;
        for (kind, raw) in Scanner::new(text).filter(|(_, raw)| raw.len() <= MAX_LEXEME) {
            let mut count = 0;
            if kind.indexed() {
                pos = (pos + 1).min(MAX_POSITION);
                let word = normalized(raw);
                for (i, prefix) in plan.terms.iter().enumerate() {
                    if word.starts_with(prefix) {
                        count += copies[i];
                        if positions[i].last() != Some(&pos) {
                            positions[i].push(pos);
                        }
                    }
                }
            }
            if count > 0 {
                doc.hits.push((pos, doc.len, doc.len + count - 1));
            }
            doc.tokens.push(Token {
                text: raw,
                kind,
                start: doc.len,
                matched: count > 0,
            });
            doc.len += count.max(1);
        }
        (doc, positions)
    }

    fn token(&self, index: usize) -> &Token<'a> {
        &self.tokens[self.tokens.partition_point(|token| token.start <= index) - 1]
    }

    fn interesting(&self, index: usize) -> bool {
        let token = self.token(index);
        token.matched && index == token.start
    }

    fn good(&self, index: usize) -> bool {
        self.interesting(index) || self.token(index).good_end()
    }

    fn render(&self, start: usize, end: usize) -> String {
        let mut result = String::new();
        let mut space = false;
        for token in &self.tokens {
            if token.start > end {
                break;
            }
            if token.start < start || token.kind.aggregate() {
                continue;
            }
            if token.kind == Kind::Tag {
                space = true;
                continue;
            }
            for ch in token.text.chars() {
                if whitespace(ch) {
                    space = true;
                    continue;
                }
                if space && !result.is_empty() {
                    result.push(' ');
                }
                space = false;
                result.push(ch);
            }
        }
        result
    }
}

struct Phrase {
    width: u16,
    ends: Vec<u16>,
}

impl Phrase {
    fn new(group: &[usize], positions: &[Vec<u16>]) -> Self {
        let mut ends = positions[group[0]].clone();
        for &part in &group[1..] {
            ends = positions[part]
                .iter()
                .copied()
                .filter(|pos| ends.binary_search(&(pos - 1)).is_ok())
                .collect();
        }
        Self {
            width: (group.len() - 1) as u16,
            ends,
        }
    }

    fn first(&self, pos: u16) -> Option<u16> {
        self.ends
            .get(self.ends.partition_point(|&p| p < pos))
            .copied()
    }

    fn last_start(&self, pos: u16) -> u16 {
        let index = self.ends.partition_point(|&p| p - self.width <= pos);
        self.ends[index - 1] - self.width
    }
}

/// The earliest complete cover has the earliest possible end, then the latest
/// possible start. Advance past the start to consider overlapping covers.
fn cover(phrases: &[Phrase], doc: &Document<'_>, next: &mut u16) -> Option<(usize, usize)> {
    loop {
        let mut end = 0;
        for phrase in phrases {
            end = end.max(phrase.first(*next)?);
        }
        let start = phrases
            .iter()
            .map(|phrase| phrase.last_start(end))
            .min()?
            .max(*next);
        *next = start + 1;
        if phrases
            .iter()
            .any(|phrase| phrase.first(start + phrase.width).is_none_or(|p| p > end))
        {
            continue;
        }
        let first = doc.hits.partition_point(|&(p, _, _)| p < start);
        let last = doc.hits.partition_point(|&(p, _, _)| p <= end) - 1;
        return Some((doc.hits[first].1, doc.hits[last].2));
    }
}

#[derive(Default)]
struct Window {
    start: usize,
    end: usize,
    words: usize,
    interesting: usize,
}

impl Window {
    fn include(&mut self, doc: &Document<'_>, i: usize) {
        self.words += usize::from(doc.token(i).word());
        self.interesting += usize::from(doc.interesting(i));
    }

    fn around(doc: &Document<'_>, first: usize, last: usize) -> Self {
        let mut w = Window {
            start: first,
            ..Self::default()
        };
        let mut i = first;
        while i <= last && w.words < MAX_WORDS {
            w.include(doc, i);
            w.end = i;
            i += 1;
        }
        if w.words == MAX_WORDS {
            // The upstream selector reconsiders the next token when the cover
            // was cut short. Stop at a good endpoint or the minimum width.
            i = i.min(last);
            while w.words > MIN_WORDS && !doc.good(i) {
                w.words -= usize::from(doc.token(i).word());
                i -= 1;
                w.end = i;
            }
        } else {
            while w.end + 1 < doc.len
                && w.words < MAX_WORDS
                && (w.words < MIN_WORDS || !doc.good(w.end))
            {
                w.end += 1;
                w.include(doc, w.end);
            }
            if w.words < MIN_WORDS {
                while w.start > 0 && w.words < MAX_WORDS {
                    w.start -= 1;
                    w.include(doc, w.start);
                    if w.words >= MIN_WORDS && doc.good(w.start) {
                        break;
                    }
                }
            }
        }
        w
    }
}

pub(crate) fn snippet(plan: &Clauses, text: &str) -> String {
    let (doc, positions) = Document::parse(plan, text);
    if doc.len == 0 {
        return String::new();
    }
    let phrases: Vec<_> = plan
        .groups
        .iter()
        .filter(|group| !group.is_empty())
        .map(|group| Phrase::new(group, &positions))
        .collect();
    let mut next = 0;
    let mut best = None;
    while let Some((first, last)) = cover(&phrases, &doc, &mut next) {
        let w = Window::around(&doc, first, last);
        let priority = (w.end >= last, w.interesting, doc.good(w.end));
        if best.is_none_or(|(old, _, _)| priority > old) {
            best = Some((priority, w.start, w.end));
        }
    }
    if let Some((_, start, end)) = best {
        return doc.render(start, end);
    }
    let mut initial = Window::default();
    for i in 0..doc.len {
        initial.include(&doc, i);
        initial.end = i;
        if initial.words == MIN_WORDS {
            break;
        }
    }
    doc.render(0, initial.end)
}
