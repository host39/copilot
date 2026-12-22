//! The text of a Word file, section by section.
//!
//! The file is a zip archive of XML parts. Only three are read, by their names, and nothing is
//! written or followed: no macros, embedded objects, images, or links.

use std::collections::HashMap;
use std::io::{BufReader, Cursor, Read};

use copilot_core::ReadFailure;
use copilot_core::shared::constants::{
    DOCUMENT_MAX_PAGES, DOCUMENT_TEXT_MAX_BYTES, DOCUMENT_XML_MAX_BYTES,
};
use quick_xml::Reader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use zip::ZipArchive;
use zip::result::ZipError;

/// Style chains longer than this are a mistake or a trap.
const STYLE_DEPTH: usize = 16;

/// What a file whose archive starts like this is.
pub(crate) const ZIP: &[u8] = b"PK";

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

/// The text before the first heading, if any, and then of each heading's section, which starts
/// with `# ` and the heading.
pub(crate) fn sections(bytes: &[u8]) -> Result<Vec<String>, ReadFailure> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    let main = main_part(&mut archive)?;
    let folder = main.rfind('/').map_or("", |end| &main[..=end]);
    let styles = format!("{folder}styles.xml");
    let headings = if archive.index_for_name(&styles).is_some() {
        Styles::read(&mut archive, &styles)?.headings()
    } else {
        HashMap::new()
    };
    let mut body = Body::new(headings);
    each_event(&mut archive, &main, |event| body.take(event))?;
    body.finish()
}

fn damaged<E>(_: E) -> ReadFailure {
    ReadFailure::Damaged
}

/// Hands every event of a part to `take`. A part that declares a document type is refused: Word
/// writes none, and entities are declared there.
fn each_event(
    archive: &mut Archive<'_>,
    part: &str,
    mut take: impl FnMut(Event<'_>) -> Result<(), ReadFailure>,
) -> Result<(), ReadFailure> {
    let entry = archive.by_name(part).map_err(|error| match error {
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => ReadFailure::Encrypted,
        _ => ReadFailure::Damaged,
    })?;
    let mut reader = Reader::from_reader(BufReader::new(entry.take(DOCUMENT_XML_MAX_BYTES)));
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Eof) => break,
            Ok(Event::DocType(_)) => return Err(ReadFailure::Damaged),
            Ok(event) => take(event)?,
            Err(_) if reader.get_ref().get_ref().limit() == 0 => return Err(ReadFailure::TooLarge),
            Err(_) => return Err(ReadFailure::Damaged),
        }
        buffer.clear();
    }
    if reader.get_ref().get_ref().limit() == 0 {
        return Err(ReadFailure::TooLarge);
    }
    Ok(())
}

/// An attribute by its name without the prefix.
fn attribute(element: &BytesStart<'_>, name: &str) -> Option<String> {
    element
        .attributes()
        .filter_map(Result::ok)
        .find(|attribute| attribute.key.local_name().as_ref() == name)
        .map(|attribute| attribute.value.into_owned())
}

/// The name of the part with the text: `word/document.xml`, unless the archive names another.
fn main_part(archive: &mut Archive<'_>) -> Result<String, ReadFailure> {
    let mut main = None;
    each_event(archive, "_rels/.rels", |event| {
        if let Event::Start(element) | Event::Empty(element) = event
            && attribute(&element, "Type").is_some_and(|kind| kind.ends_with("/officeDocument"))
        {
            main = attribute(&element, "Target");
        }
        Ok(())
    })?;
    let main = main.ok_or(ReadFailure::Damaged)?;
    Ok(main.trim_start_matches('/').to_owned())
}

/// Which paragraph styles are headings. Word translates the ids of its styles, not their names.
#[derive(Default)]
struct Styles {
    current: Option<String>,
    heading: HashMap<String, bool>,
    parent: HashMap<String, String>,
}

impl Styles {
    fn read(archive: &mut Archive<'_>, part: &str) -> Result<Self, ReadFailure> {
        let mut styles = Self::default();
        each_event(archive, part, |event| {
            styles.take(&event);
            Ok(())
        })?;
        Ok(styles)
    }

    fn take(&mut self, event: &Event<'_>) {
        let (Event::Start(element) | Event::Empty(element)) = event else {
            return;
        };
        let name = element.local_name();
        if name.as_ref() == "style" {
            self.current = attribute(element, "styleId");
            return;
        }
        let (Some(style), Some(value)) = (&self.current, attribute(element, "val")) else {
            return;
        };
        match name.as_ref() {
            "name" => {
                let value = value.to_ascii_lowercase();
                if value == "title" || value.starts_with("heading ") {
                    self.heading.insert(style.clone(), true);
                }
            }
            "outlineLvl" => {
                self.heading.insert(style.clone(), outline(&value));
            }
            "basedOn" => {
                self.parent.insert(style.clone(), value);
            }
            _ => {}
        }
    }

    /// Whether each style is a heading, itself or by the style it is based on.
    fn headings(self) -> HashMap<String, bool> {
        self.parent
            .keys()
            .chain(self.heading.keys())
            .map(|style| {
                let mut chain = std::iter::successors(Some(style), |style| self.parent.get(*style));
                let known = chain
                    .by_ref()
                    .take(STYLE_DEPTH)
                    .find_map(|style| self.heading.get(style));
                (style.clone(), known.copied().unwrap_or_default())
            })
            .collect()
    }
}

/// Outline levels 0 to 8 are headings, and 9 is body text.
fn outline(value: &str) -> bool {
    value.parse::<u8>().is_ok_and(|level| level < 9)
}

#[derive(Default)]
struct Paragraph {
    text: String,
    heading: bool,
    list: bool,
}

/// Collects the text of the main part. Paragraphs, cells, and rows can hold one another (a table
/// in a cell, a text box in a paragraph), so the open ones are on stacks.
struct Body {
    styles: HashMap<String, bool>,
    sections: Vec<String>,
    paragraphs: Vec<Paragraph>,
    cells: Vec<String>,
    rows: Vec<Vec<String>>,
    /// Inside `t`, the only element whose text counts.
    in_text: bool,
    /// How deep inside an element that repeats or removes text.
    skipped: usize,
    size: usize,
}

impl Body {
    fn new(styles: HashMap<String, bool>) -> Self {
        Self {
            styles,
            sections: vec![String::new()],
            paragraphs: Vec::new(),
            cells: Vec::new(),
            rows: Vec::new(),
            in_text: false,
            skipped: 0,
            size: 0,
        }
    }

    fn take(&mut self, event: Event<'_>) -> Result<(), ReadFailure> {
        match event {
            Event::Start(_) if self.skipped > 0 => self.skipped += 1,
            Event::End(_) if self.skipped > 0 => self.skipped -= 1,
            _ if self.skipped > 0 => {}
            Event::Start(element) => match element.local_name().as_ref() {
                // `Fallback` says again what `Choice` said, for old programs, and the others hold
                // text that was moved away or deleted.
                "Fallback" | "moveFrom" | "del" => self.skipped = 1,
                "p" => self.paragraphs.push(Paragraph::default()),
                "tr" => self.rows.push(Vec::new()),
                "tc" => self.cells.push(String::new()),
                "t" => self.in_text = true,
                _ => self.mark(&element)?,
            },
            Event::Empty(element) => self.mark(&element)?,
            Event::End(element) => match element.local_name().as_ref() {
                "p" => self.end_paragraph()?,
                "tc" => {
                    let cell = self.cells.pop().unwrap_or_default();
                    if let Some(row) = self.rows.last_mut() {
                        row.push(cell.trim().to_owned());
                    }
                }
                "tr" => {
                    let row = self.rows.pop().unwrap_or_default();
                    self.write(&row.join(" | "), "\n")?;
                }
                "t" => self.in_text = false,
                _ => {}
            },
            Event::Text(text) if self.in_text => {
                self.push(&text)?;
            }
            Event::CData(text) if self.in_text => {
                self.push(&text)?;
            }
            Event::GeneralRef(entity) => {
                let text = character(&entity)?;
                if self.in_text {
                    self.push(&text)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// An element that says something about the paragraph, or stands for a character.
    fn mark(&mut self, element: &BytesStart<'_>) -> Result<(), ReadFailure> {
        match element.local_name().as_ref() {
            "tab" => self.push("\t"),
            "br" | "cr" => self.push("\n"),
            "noBreakHyphen" => self.push("-"),
            name => {
                let Some(paragraph) = self.paragraphs.last_mut() else {
                    return Ok(());
                };
                let value = attribute(element, "val").unwrap_or_default();
                match name {
                    "pStyle" => {
                        paragraph.heading = self.styles.get(&value).copied().unwrap_or_default();
                    }
                    "outlineLvl" => paragraph.heading = outline(&value),
                    "numPr" => paragraph.list = true,
                    _ => {}
                }
                Ok(())
            }
        }
    }

    /// Text of the open paragraph.
    fn push(&mut self, text: &str) -> Result<(), ReadFailure> {
        if let Some(paragraph) = self.paragraphs.last_mut() {
            paragraph.text.push_str(text);
            self.count(text.len())?;
        }
        Ok(())
    }

    fn end_paragraph(&mut self) -> Result<(), ReadFailure> {
        let paragraph = self.paragraphs.pop().unwrap_or_default();
        let text = paragraph.text.trim();
        if text.is_empty() {
            return Ok(());
        }
        if !self.cells.is_empty() || !self.paragraphs.is_empty() {
            return self.write(text, " ");
        }
        if paragraph.heading {
            if self.sections.len() >= DOCUMENT_MAX_PAGES {
                return Err(ReadFailure::TooLarge);
            }
            self.sections.push(String::new());
            let heading: Vec<&str> = text.split_whitespace().collect();
            return self.write(&format!("# {}", heading.join(" ")), "\n");
        }
        let list = if paragraph.list { "- " } else { "" };
        self.write(&format!("{list}{text}"), "\n")
    }

    /// Adds finished text to the cell, the paragraph around it, or the section.
    fn write(&mut self, text: &str, end: &str) -> Result<(), ReadFailure> {
        let target = if let Some(cell) = self.cells.last_mut() {
            cell
        } else if let Some(paragraph) = self.paragraphs.last_mut() {
            &mut paragraph.text
        } else if let Some(section) = self.sections.last_mut() {
            section
        } else {
            return Ok(());
        };
        target.push_str(text);
        target.push_str(end);
        self.count(end.len())
    }

    fn count(&mut self, bytes: usize) -> Result<(), ReadFailure> {
        self.size += bytes;
        if self.size > DOCUMENT_TEXT_MAX_BYTES {
            return Err(ReadFailure::TooLarge);
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<String>, ReadFailure> {
        if !self.paragraphs.is_empty() {
            return Err(ReadFailure::Damaged);
        }
        if self.sections[0].is_empty() && self.sections.len() > 1 {
            self.sections.remove(0);
        }
        Ok(self.sections)
    }
}

/// What a reference stands for. Only characters and the five names of XML itself are known.
fn character(entity: &BytesRef<'_>) -> Result<String, ReadFailure> {
    if let Some(character) = entity.resolve_char_ref().map_err(damaged)? {
        return Ok(character.to_string());
    }
    let name: &str = entity;
    resolve_predefined_entity(name)
        .map(str::to_owned)
        .ok_or(ReadFailure::Damaged)
}
