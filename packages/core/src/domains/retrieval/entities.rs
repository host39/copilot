//! Which chats a chat may read, and what a search finds.

use chrono::{DateTime, Utc};

use crate::domains::chat::{Chat, Role};
use crate::domains::file::DocumentPage;
use crate::shared::constants::{CHUNK_CHARS, CHUNK_OVERLAP_CHARS, HEADING_MAX_CHARS};
use crate::shared::ids::{ChatId, FileId, MessageId, ProjectId};
use crate::shared::text::text_enum;

/// Whose access it is: a chat's own, or what a project's chats have until one has its own.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Reader {
    Chat(ChatId),
    Project(ProjectId),
}

/// Which other chats a chat may read.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ChatAccessMode {
    None,
    /// The chats the user picked.
    Selected,
    /// Every chat of its project.
    Project,
    /// Every chat of the user.
    Account,
}

text_enum!(ChatAccessMode {
    None => "none",
    Selected => "selected",
    Project => "project",
    Account => "account",
});

/// A chat's access to other chats.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatAccess {
    pub mode: ChatAccessMode,
    /// The picked chats, for `Selected`.
    pub chats: Vec<ChatId>,
}

impl ChatAccess {
    /// Without a choice of the user, a chat in `project` reads the project's chats, and any
    /// other chat reads all of the user's.
    pub fn default_in(project: Option<ProjectId>) -> Self {
        Self {
            mode: match project {
                Some(_) => ChatAccessMode::Project,
                None => ChatAccessMode::Account,
            },
            chats: Vec::new(),
        }
    }

    /// What `chat` may read; `None` for nothing.
    pub fn scope(self, chat: &Chat) -> Option<ChatScope> {
        match self.mode {
            ChatAccessMode::None => None,
            ChatAccessMode::Selected if self.chats.is_empty() => None,
            ChatAccessMode::Selected => Some(ChatScope::Chats(self.chats)),
            // A chat moved out of its project has no project to read.
            ChatAccessMode::Project => chat.project_id().map(ChatScope::Project),
            ChatAccessMode::Account => Some(ChatScope::Account),
        }
    }
}

/// The chats a search covers, always of one user and without the searching chat.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChatScope {
    Account,
    Project(ProjectId),
    Chats(Vec<ChatId>),
}

/// What to look for in the chats; the filters combine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatFilter {
    /// Messages with any of these words, best first. `None` takes the latest messages.
    pub query: Option<String>,
    pub chat: Option<ChatId>,
    pub after: Option<DateTime<Utc>>,
    pub before: Option<DateTime<Utc>>,
}

/// Which notes a search looks through, and for what.
#[derive(Clone, Copy, Debug)]
pub struct NoteSearch<'a> {
    /// The chat that asks. Its own notes count, whatever it may read.
    pub reader: ChatId,
    /// The other chats it may read.
    pub scope: Option<&'a ChatScope>,
    pub filter: &'a ChatFilter,
}

/// A message a search found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatPassage {
    pub chat_id: ChatId,
    pub chat_title: String,
    pub message_id: MessageId,
    pub role: Role,
    pub at: DateTime<Utc>,
    pub text: String,
}

/// A piece of a file a search found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilePassage {
    pub file_id: FileId,
    pub name: String,
    /// The piece's place in the file, from 1.
    pub part: u32,
    /// The page of a PDF.
    pub page: Option<u32>,
    /// The heading of a Word file it stands under.
    pub heading: Option<String>,
    pub text: String,
    /// A vision model read it from a scan ([`DocumentPage::scanned`]).
    pub scanned: bool,
}

/// A passage a search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub passage: FilePassage,
    pub score: f32,
}

/// Where reading in a file starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadFrom {
    Part(u32),
    /// The first piece of a page.
    Page(u32),
}

/// A piece of a file as it is stored for search.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Piece {
    pub page: Option<u32>,
    pub heading: Option<String>,
    pub text: String,
    /// Of a page a vision model read ([`DocumentPage::scanned`]).
    pub scanned: bool,
}

/// The pieces of a text file.
pub fn text_pieces(text: &str) -> Vec<Piece> {
    pieces(None, None, text, false).collect()
}

/// The pieces of a PDF. None crosses a page, so each one has a page to name.
pub fn page_pieces(pages: &[DocumentPage]) -> Vec<Piece> {
    pages
        .iter()
        .flat_map(|page| pieces(Some(page.page), None, &page.text, page.scanned))
        .collect()
}

/// The pieces of a Word file. None crosses a heading, so each one has it to name, if any.
pub fn section_pieces(sections: &[DocumentPage]) -> Vec<Piece> {
    let heading = |text: &str| {
        let heading = text.lines().next()?.strip_prefix("# ")?;
        Some(heading.chars().take(HEADING_MAX_CHARS).collect::<String>())
    };
    sections
        .iter()
        .flat_map(|section| pieces(None, heading(&section.text), &section.text, false))
        .collect()
}

fn pieces(
    page: Option<u32>,
    heading: Option<String>,
    text: &str,
    scanned: bool,
) -> impl Iterator<Item = Piece> {
    chunks(text).into_iter().map(move |text| Piece {
        page,
        heading: heading.clone(),
        text,
        scanned,
    })
}

/// Cuts a text into the pieces a search finds: at most `CHUNK_CHARS` characters, ending at
/// a line or a word where one is near, each repeating the end of the one before.
fn chunks(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().filter(|char| *char != '\0').collect();
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let limit = (start + CHUNK_CHARS).min(chars.len());
        let end = if limit == chars.len() {
            limit
        } else {
            // Only the second half is searched, so every step moves on by more than the overlap.
            let half = start + CHUNK_CHARS / 2;
            let cut = |found: fn(&char) -> bool| {
                chars[half..limit]
                    .iter()
                    .rposition(found)
                    .map(|position| half + position + 1)
            };
            cut(|char| *char == '\n')
                .or_else(|| cut(|char| char.is_whitespace()))
                .unwrap_or(limit)
        };
        let piece: String = chars[start..end].iter().collect();
        let piece = piece.trim();
        if !piece.is_empty() {
            pieces.push(piece.to_owned());
        }
        if end == chars.len() {
            break;
        }
        start = end - CHUNK_OVERLAP_CHARS;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_never_crosses_a_page() {
        let page = |page, text: &str| DocumentPage {
            page,
            text: text.to_owned(),
            scanned: false,
        };
        let long = "word ".repeat(CHUNK_CHARS);
        let pieces = page_pieces(&[page(1, "Short"), page(3, &long), page(4, "End")]);
        let pages: Vec<Option<u32>> = pieces.iter().map(|piece| piece.page).collect();
        assert_eq!(pieces[0].text, "Short");
        assert_eq!(pages.first(), Some(&Some(1)));
        assert_eq!(pages.last(), Some(&Some(4)));
        assert!(
            pages[1..pages.len() - 1]
                .iter()
                .all(|page| *page == Some(3))
        );
        assert_eq!(text_pieces("Hi")[0].page, None);
    }

    #[test]
    fn cuts_at_lines_and_repeats_the_end() {
        assert!(chunks(" \n ").is_empty());
        assert_eq!(chunks("short"), ["short"]);
        let line = "A line of forty characters, more or less.\n";
        let text = line.repeat(200);
        let pieces = chunks(&text);
        assert!(pieces.len() > 5);
        for piece in &pieces {
            assert!(piece.chars().count() <= CHUNK_CHARS);
            assert!(piece.ends_with("less."), "{piece}");
        }
    }

    #[test]
    fn cuts_text_without_spaces_and_loses_nothing() {
        let text: String = (0..5_000u32)
            .map(|index| char::from_u32(0x4E00 + index).unwrap())
            .collect();
        let pieces = chunks(&text);
        let mut joined: String = pieces[0].clone();
        for piece in &pieces[1..] {
            joined.extend(piece.chars().skip(CHUNK_OVERLAP_CHARS));
        }
        assert_eq!(joined, text);
    }
}
