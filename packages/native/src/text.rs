//! Text that a dialog of the app shows, although the page or a server wrote it.

/// Letters to Unicode, but blank on the screen (Hangul fillers).
const BLANK_LETTERS: [char; 4] = ['\u{115F}', '\u{1160}', '\u{3164}', '\u{FFA0}'];
const NAME_MAX_CHARS: usize = 100;

/// Whether a reader sees `character` as it is. Line breaks, invisible marks, and characters that
/// turn the direction of the text could make a dialog read as something else.
pub fn visible(character: char) -> bool {
    character == ' '
        || character.is_ascii_graphic()
        || (character.is_alphanumeric() && !BLANK_LETTERS.contains(&character))
}

/// The name of a tool server as a dialog shows it, on one line.
pub fn shown_name(name: &str) -> String {
    name.chars()
        .filter(|character| visible(*character))
        .take(NAME_MAX_CHARS)
        .collect()
}
