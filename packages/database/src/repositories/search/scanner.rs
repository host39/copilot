//! Streaming version of PostgreSQL's default parser. Spans borrow the original UTF-8 bytes:
//! the aggregate URL and hyphenated word overlap the parts subsequently replayed.

use crate::repositories::search::transitions::{DECIMAL_DIGITS, MARKS, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    AsciiWord,
    Word,
    NumWord,
    Email,
    Url,
    Host,
    Scientific,
    Version,
    NumPart,
    WordPart,
    AsciiPart,
    Space,
    Tag,
    Protocol,
    NumCompound,
    AsciiCompound,
    Compound,
    UrlPath,
    File,
    Decimal,
    Signed,
    Unsigned,
    Entity,
}

impl Kind {
    pub(crate) fn indexed(self) -> bool {
        !matches!(
            self,
            Self::Space | Self::Tag | Self::Protocol | Self::Entity
        )
    }

    pub(crate) fn aggregate(self) -> bool {
        matches!(
            self,
            Self::Url | Self::NumCompound | Self::AsciiCompound | Self::Compound
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Check {
    Char(char),
    End,
    AsciiLetter,
    Letter,
    Digit,
    AlphaNum,
    NotAlphaNum,
    White,
    Hex,
    Mark,
    Ignored,
    StopHost,
    Host,
    UrlChar,
    UrlPath,
    Otherwise,
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Read,
    Save,
    Back,
    Discard,
    Merge,
    Retry,
    Tag,
    Version,
    Emit(Kind),
}

/// In the reference libc locale non-breaking spaces are not whitespace.
pub(crate) fn whitespace(ch: char) -> bool {
    ch.is_whitespace() && !matches!(ch, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}')
}

fn includes(ranges: &[(u32, u32)], ch: char) -> bool {
    let code = u32::from(ch);
    ranges
        .binary_search_by(|&(lo, hi)| code.clamp(lo, hi).cmp(&code))
        .is_ok()
}

// In libc's Unicode locale decimal digits outside ASCII are alphabetic,
// but superscripts and fractions do not belong to an alphanumeric word.
fn letter(ch: char) -> bool {
    ch.is_alphabetic() || (!ch.is_ascii() && ch.is_numeric() && includes(DECIMAL_DIGITS, ch))
}

impl Check {
    fn accepts(self, ch: char, cursor: &mut Cursor) -> bool {
        match self {
            Self::Char(want) => ch == want,
            Self::End => ch == '\0',
            Self::AsciiLetter => ch.is_ascii_alphabetic(),
            Self::Letter => letter(ch),
            Self::Digit => ch.is_ascii_digit(),
            Self::AlphaNum => ch.is_ascii_digit() || letter(ch),
            Self::NotAlphaNum => !ch.is_ascii_digit() && !letter(ch),
            Self::White => whitespace(ch),
            Self::Hex => ch.is_ascii_hexdigit(),
            Self::Mark => !ch.is_ascii() && includes(MARKS, ch),
            Self::Ignored => cursor.ignored,
            Self::StopHost => std::mem::take(&mut cursor.host),
            Self::UrlChar => ch.is_ascii_graphic() && !"\"<>\\^`{|}".contains(ch),
            Self::Otherwise | Self::Host | Self::UrlPath => true,
        }
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    state: State,
    pos: usize,
    rule: usize,
    host: bool,
    ignored: bool,
}

impl Cursor {
    fn new(pos: usize) -> Self {
        Self {
            state: State::Base,
            pos,
            rule: 0,
            host: false,
            ignored: false,
        }
    }

    fn remember_failure(&self, failed: &mut Vec<u8>, len: usize, depth: usize) {
        if self.host || (failed.is_empty() && depth < 8) {
            return;
        }
        let flag = host_flag(self.state.rules()[self.rule - 1].2);
        if flag != 0 {
            if failed.is_empty() {
                failed.resize(len, 0);
            }
            failed[self.pos] |= flag;
        }
    }

    fn choose(&mut self, ch: char) -> Option<(Check, Action, State)> {
        let rules = self.state.rules();
        loop {
            let rule = *rules.get(self.rule)?;
            self.rule += 1;
            if rule.0.accepts(ch, self) {
                return Some(rule);
            }
        }
    }

    fn tag(&mut self, text: &str) {
        if text.eq_ignore_ascii_case("<script") || text.eq_ignore_ascii_case("<style") {
            self.ignored = true;
        } else if text.eq_ignore_ascii_case("</script") || text.eq_ignore_ascii_case("</style") {
            self.ignored = false;
        }
    }
}

/// A host or URL path probe needs only its first token. Save its parent explicitly instead
/// of recursively parsing mail addresses. Backtracking never copies the input.
struct Probe {
    parent: Cursor,
    start: usize,
    depth: usize,
    want: Kind,
}

pub(crate) struct Scanner<'a> {
    text: &'a str,
    cursor: Cursor,
    checkpoints: Vec<(State, usize, usize)>,
    probes: Vec<Probe>,
    // Long underscore-separated identifiers may try the same domain suffix
    // at every word. Remember failed host probes only on such deep lookahead.
    failed: Vec<u8>,
}

fn host_flag(state: State) -> u8 {
    match state {
        State::Host => 1,
        State::HostFirstAn => 2,
        State::HostFirstDomain => 4,
        _ => 0,
    }
}

impl<'a> Scanner<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            cursor: Cursor::new(0),
            checkpoints: Vec::new(),
            probes: Vec::new(),
            failed: Vec::new(),
        }
    }

    fn token(&mut self, mut start: usize) -> Option<(Kind, &'a str)> {
        let c = &mut self.cursor;
        let mut depth = 0;
        loop {
            let ch = match self.text[c.pos..].chars().next() {
                Some('\0') => ' ',
                Some(ch) => ch,
                None => '\0',
            };
            let (check, action, next) = c.choose(ch)?;
            if matches!(check, Check::Host | Check::UrlPath) {
                if c.pos == self.text.len() {
                    continue;
                }
                let host = matches!(check, Check::Host);
                self.probes.push(Probe {
                    parent: *c,
                    start,
                    depth,
                    want: if host { Kind::Host } else { Kind::UrlPath },
                });
                start = c.pos;
                depth = self.checkpoints.len();
                *c = Cursor::new(start);
                c.host = host;
                if !host {
                    c.state = State::UrlPathFirst;
                }
                continue;
            }

            // Both lookahead predicates finish their parent token on success. A failed
            // probe resumes at the next rule without moving its parent's cursor.
            if let Action::Emit(mut kind) = action {
                let mut resume = false;
                while let Some(probe) = self.probes.pop() {
                    let end = c.pos;
                    self.checkpoints.truncate(depth);
                    *c = probe.parent;
                    start = probe.start;
                    depth = probe.depth;
                    if probe.want != kind {
                        resume = true;
                        break;
                    }
                    c.pos = end;
                    kind = if kind == Kind::Host {
                        Kind::Email
                    } else {
                        Kind::Url
                    };
                }
                if resume {
                    continue;
                }
                let raw = &self.text[start..c.pos];
                c.rule = 0;
                c.state = if matches!(kind, Kind::Email | Kind::Url) {
                    State::Base
                } else {
                    next
                };
                if kind.aggregate() {
                    c.pos = start;
                    c.host = kind == Kind::Url;
                }
                self.checkpoints.clear();
                return Some((kind, raw));
            }

            match action {
                Action::Save => {
                    if !self.failed.is_empty()
                        && !c.host
                        && self.probes.is_empty()
                        && self.failed[c.pos] & host_flag(next) != 0
                    {
                        continue;
                    }
                    self.checkpoints.push((c.state, c.pos, c.rule));
                }
                Action::Back => {
                    if self.checkpoints.len() == depth {
                        let probe = self.probes.pop()?;
                        *c = probe.parent;
                        start = probe.start;
                        depth = probe.depth;
                    } else {
                        (c.state, c.pos, c.rule) = self.checkpoints.pop()?;
                        if self.probes.is_empty() {
                            c.remember_failure(
                                &mut self.failed,
                                self.text.len(),
                                self.checkpoints.len(),
                            );
                        }
                    }
                    continue;
                }
                Action::Discard => {
                    self.checkpoints.pop()?;
                }
                Action::Merge => {
                    (c.state, _, c.rule) = self.checkpoints.pop()?;
                    c.pos += ch.len_utf8();
                    continue;
                }
                Action::Tag => c.tag(&self.text[start..c.pos]),
                Action::Version => c.pos = start,
                Action::Read | Action::Retry | Action::Emit(_) => {}
            }
            c.state = next;
            c.rule = 0;
            if !matches!(action, Action::Retry | Action::Version) {
                if c.pos >= self.text.len() {
                    return None;
                }
                c.pos += ch.len_utf8();
            }
        }
    }
}

impl<'a> Iterator for Scanner<'a> {
    type Item = (Kind, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let start = self.cursor.pos;
        if start >= self.text.len() {
            return None;
        }
        if self.cursor.state == State::Base
            && !self.cursor.ignored
            && !self.cursor.host
            && let Some((kind, len)) = plain_ascii(&self.text.as_bytes()[start..])
        {
            self.cursor.pos += len;
            return Some((kind, &self.text[start..self.cursor.pos]));
        }
        self.token(start)
    }
}

/// Skip the state machine only for unambiguous ASCII alphabetic or integer runs
/// and their whitespace. A following dot can open a host, file, decimal or
/// version unless it ends a sentence. Mixed tokens always use the full parser.
fn plain_ascii(bytes: &[u8]) -> Option<(Kind, usize)> {
    let (kind, len) = if bytes[0].is_ascii_alphabetic() {
        (
            Kind::AsciiWord,
            bytes.iter().take_while(|b| b.is_ascii_alphabetic()).count(),
        )
    } else if bytes[0].is_ascii_digit() {
        (
            Kind::Unsigned,
            bytes.iter().take_while(|b| b.is_ascii_digit()).count(),
        )
    } else if bytes[0].is_ascii_whitespace() {
        let len = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
        return bytes
            .get(len)
            .is_none_or(u8::is_ascii_alphanumeric)
            .then_some((Kind::Space, len));
    } else {
        return None;
    };
    let boundary = match bytes.get(len) {
        None => true,
        Some(b'.') => bytes.get(len + 1).is_none_or(u8::is_ascii_whitespace),
        Some(b) => b.is_ascii_whitespace() || b",!?;)]".contains(b),
    };
    boundary.then_some((kind, len))
}
