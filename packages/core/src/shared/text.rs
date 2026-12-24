//! Validation helpers for user-entered text.

use crate::shared::errors::{DomainError, DomainResult};

/// A required single-line name: trimmed, not empty, at most `max` characters.
///
/// `label` names the value in messages ("Persona name"); `field` is the request field.
pub fn name(value: &str, label: &str, field: &str, max: usize) -> DomainResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(DomainError::validation(format!("{label} is required.")).with_field(field));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(
            DomainError::validation(format!("{label} must be a single line.")).with_field(field),
        );
    }
    if trimmed.chars().count() > max {
        return Err(
            DomainError::validation(format!("{label} must be at most {max} characters."))
                .with_field(field)
                .with_context("max", max),
        );
    }
    Ok(trimmed.to_owned())
}

/// Free text such as instructions: trimmed at both ends, may be empty.
pub fn trimmed(value: &str) -> String {
    value.trim().to_owned()
}

/// Text another system sent, without the characters that do not show: control characters
/// (Postgres also refuses NUL in `jsonb`) and Unicode format characters such as bidirectional
/// overrides and zero-width marks, which could make a value read as something else, and variation
/// selectors and fillers, which can carry text a reader does not see.
pub fn visible(value: &str) -> String {
    value
        .chars()
        .filter(|character| {
            !character.is_control() && !is_format(*character) && !is_blank(*character)
        })
        .collect()
}

/// A character without a shape that is not a format character. `U+FE0F` stays: emoji use it.
fn is_blank(character: char) -> bool {
    matches!(
        character,
        '\u{034F}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180D}'
            | '\u{180F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0E}'
            | '\u{FFA0}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// A Unicode format character (general category Cf).
fn is_format(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// Implements `as_str`, `Display`, and `FromStr` for a fieldless enum stored as text.
macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = String;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($text => Ok(Self::$variant),)+
                    other => Err(other.to_owned()),
                }
            }
        }
    };
}

pub(crate) use text_enum;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_drops_control_and_format_characters() {
        assert_eq!(visible("gpt\u{0}-5"), "gpt-5");
        assert_eq!(visible("a\u{202E}b\u{200B}c\u{FEFF}d\u{2066}e"), "abcde");
        assert_eq!(visible("line\nbreak\ttab\u{7F}"), "linebreaktab");
        assert_eq!(visible("a\u{E0101}b\u{FE01}c\u{3164}d\u{E0041}"), "abcd");
        assert_eq!(visible("❤\u{FE0F}"), "❤\u{FE0F}");
        assert_eq!(visible("Grüße 東京 🙂"), "Grüße 東京 🙂");
    }

    fn field(error: &DomainError) -> Option<&str> {
        match error {
            DomainError::Validation { field, .. } => field.as_deref(),
            _ => None,
        }
    }

    #[test]
    fn trims_a_valid_name() {
        assert_eq!(
            name("  Work  ", "Persona name", "name", 10).unwrap(),
            "Work"
        );
    }

    #[test]
    fn rejects_an_empty_name() {
        let error = name("   ", "Persona name", "name", 10).unwrap_err();
        assert_eq!(error.to_string(), "Persona name is required.");
        assert_eq!(field(&error), Some("name"));
    }

    #[test]
    fn rejects_a_long_name() {
        let error = name("abcdefghijk", "Persona name", "name", 10).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Persona name must be at most 10 characters."
        );
    }

    #[test]
    fn counts_characters_not_bytes() {
        assert!(name("éééééééééé", "Name", "name", 10).is_ok());
    }

    #[test]
    fn rejects_line_breaks() {
        let error = name("a\nb", "Name", "name", 10).unwrap_err();
        assert_eq!(error.to_string(), "Name must be a single line.");
    }

    #[test]
    fn trims_free_text() {
        assert_eq!(trimmed("\n  Be brief.\n"), "Be brief.");
    }
}
