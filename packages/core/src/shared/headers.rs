//! Custom request headers a user enters for an outbound connection (a tool server, a provider):
//! the rules every name and value follows, the JSON object they are sealed as, and a `Debug`
//! helper that prints names only.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde_json::{Map, Value};

use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::secret::{REDACTED, Secret};

/// At most this many custom headers per connection.
pub const HEADERS_MAX: usize = 32;
/// The longest header name, in bytes.
pub const HEADER_NAME_MAX_BYTES: usize = 256;
/// The longest header value, in bytes.
pub const HEADER_VALUE_MAX_BYTES: usize = 4096;
/// All names and values together, in bytes (servers commonly refuse much more than 8 KiB).
pub const HEADERS_MAX_BYTES: usize = 8192;

/// Checks custom headers as the user entered them and returns them trimmed. Each name must be
/// an HTTP token (RFC 9110) that `reserved` does not claim (it gets the lowercase name) and that
/// appears once, ignoring case; each value must be one non-empty line. Errors name the `headers`
/// field.
pub fn check(
    custom: &BTreeMap<String, String>,
    reserved: impl Fn(&str) -> bool,
) -> DomainResult<BTreeMap<String, String>> {
    if custom.len() > HEADERS_MAX {
        return Err(DomainError::validation(format!(
            "Enter at most {HEADERS_MAX} custom headers."
        ))
        .with_field("headers"));
    }
    let mut entries = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut total = 0;
    for (name, value) in custom {
        let name = name.trim();
        check_name(name)?;
        let lower = name.to_ascii_lowercase();
        if reserved(&lower) {
            return Err(
                DomainError::validation(format!("The {name} header is set by Copilot."))
                    .with_field("headers"),
            );
        }
        if seen.contains(&lower) {
            return Err(
                DomainError::validation(format!("The {name} header is listed twice."))
                    .with_field("headers"),
            );
        }
        let value = value.trim();
        check_value(name, value)?;
        total += name.len() + value.len();
        if total > HEADERS_MAX_BYTES {
            return Err(DomainError::validation(format!(
                "Custom headers may hold at most {HEADERS_MAX_BYTES} bytes in all."
            ))
            .with_field("headers"));
        }
        seen.insert(lower);
        entries.insert(name.to_owned(), value.to_owned());
    }
    Ok(entries)
}

/// The JSON object of header name to value that gets sealed.
pub fn to_json(entries: &BTreeMap<String, String>) -> Vec<u8> {
    let object: Map<String, Value> = entries
        .iter()
        .map(|(name, value)| (name.clone(), Value::String(value.clone())))
        .collect();
    serde_json::to_vec(&Value::Object(object)).expect("a string map serializes")
}

/// The header pairs of an opened secret, in name order.
pub fn parse(secret: &Secret) -> DomainResult<Vec<(String, String)>> {
    let invalid = || DomainError::Internal {
        key: "core.headers.invalid".to_owned(),
        source: None,
    };
    let value: Value = serde_json::from_slice(secret.expose()).map_err(|_| invalid())?;
    let Value::Object(object) = value else {
        return Err(invalid());
    };
    object
        .into_iter()
        .map(|(name, value)| match value {
            Value::String(text) => Ok((name, text)),
            _ => Err(invalid()),
        })
        .collect()
}

/// Header names with `***` for each value, for the `Debug` output of form input.
pub struct Redacted<'a>(pub &'a BTreeMap<String, String>);

impl fmt::Debug for Redacted<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_map()
            .entries(self.0.keys().map(|name| (name, REDACTED)))
            .finish()
    }
}

/// An HTTP token (RFC 9110): letters, digits, and ``!#$%&'*+-.^_`|~``.
fn check_name(name: &str) -> DomainResult<()> {
    let valid = !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(character)
        });
    if name.len() > HEADER_NAME_MAX_BYTES {
        return Err(DomainError::validation(format!(
            "Header names may be at most {HEADER_NAME_MAX_BYTES} characters long."
        ))
        .with_field("headers"));
    }
    if valid {
        Ok(())
    } else {
        Err(DomainError::validation(
            "Header names may contain only letters, digits, and !#$%&'*+-.^_`|~.",
        )
        .with_field("headers"))
    }
}

fn check_value(name: &str, value: &str) -> DomainResult<()> {
    if value.is_empty() {
        return Err(
            DomainError::validation(format!("Enter a value for the {name} header."))
                .with_field("headers"),
        );
    }
    if value.len() > HEADER_VALUE_MAX_BYTES {
        return Err(DomainError::validation(format!(
            "The {name} header may be at most {HEADER_VALUE_MAX_BYTES} bytes long."
        ))
        .with_field("headers"));
    }
    if value
        .chars()
        .any(|character| character.is_control() && character != '\t')
    {
        return Err(
            DomainError::validation(format!("The {name} header must be a single line."))
                .with_field("headers"),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn host(name: &str) -> bool {
        name == "host"
    }

    #[test]
    fn the_count_and_sizes_are_bounded() {
        let many: BTreeMap<String, String> = (0..=HEADERS_MAX)
            .map(|index| (format!("x-{index}"), "v".to_owned()))
            .collect();
        let error = check(&many, host).unwrap_err();
        assert!(error.to_string().contains("at most 32"), "{error}");

        let long_name = "n".repeat(HEADER_NAME_MAX_BYTES + 1);
        assert!(check(&custom(&[(&long_name, "v")]), host).is_err());

        let long_value = "v".repeat(HEADER_VALUE_MAX_BYTES + 1);
        assert!(check(&custom(&[("x-one", &long_value)]), host).is_err());

        let big = "v".repeat(HEADER_VALUE_MAX_BYTES - 10);
        let three = custom(&[("x-a", &big), ("x-b", &big), ("x-c", &big)]);
        let error = check(&three, host).unwrap_err();
        assert!(error.to_string().contains("in all"), "{error}");

        let fits = custom(&[("x-a", &big), ("x-b", "short")]);
        assert_eq!(check(&fits, host).unwrap().len(), 2);
    }

    #[test]
    fn trims_names_and_values() {
        let entries = check(&custom(&[(" X-Team ", " core ")]), host).unwrap();
        assert_eq!(entries, custom(&[("X-Team", "core")]));
    }

    #[test]
    fn rejects_reserved_invalid_duplicate_and_empty_headers() {
        let cases = [
            (
                custom(&[("HOST", "x")]),
                "The HOST header is set by Copilot.",
            ),
            (
                custom(&[("X Team", "x")]),
                "Header names may contain only letters, digits, and !#$%&'*+-.^_`|~.",
            ),
            (
                custom(&[(" ", "x")]),
                "Header names may contain only letters, digits, and !#$%&'*+-.^_`|~.",
            ),
            (
                custom(&[("X-Team", " ")]),
                "Enter a value for the X-Team header.",
            ),
            (
                custom(&[("X-Team", "a\r\nInjected: 1")]),
                "The X-Team header must be a single line.",
            ),
            (
                custom(&[("X-Team", "a"), ("x-team", "b")]),
                "The x-team header is listed twice.",
            ),
        ];
        for (input, message) in cases {
            let error = check(&input, host).unwrap_err();
            assert_eq!(error.to_string(), message);
            assert!(
                matches!(error, DomainError::Validation { field: Some(ref field), .. } if field == "headers")
            );
        }
        assert!(check(&custom(&[("X-Tab", "a\tb")]), host).is_ok());
    }

    #[test]
    fn round_trips_through_json() {
        let entries = custom(&[("B", "2"), ("A", "1")]);
        let pairs = parse(&Secret::new(to_json(&entries))).unwrap();
        assert_eq!(
            pairs,
            [
                ("A".to_owned(), "1".to_owned()),
                ("B".to_owned(), "2".to_owned())
            ]
        );
    }

    #[test]
    fn rejects_a_secret_that_is_not_a_string_map() {
        assert!(parse(&Secret::new("[1]")).is_err());
        assert!(parse(&Secret::new("{\"a\": 1}")).is_err());
        assert!(parse(&Secret::new("not json")).is_err());
    }

    #[test]
    fn redacted_prints_names_only() {
        let entries = custom(&[("X-Key", "TOPSECRET")]);
        assert_eq!(format!("{:?}", Redacted(&entries)), "{\"X-Key\": \"***\"}");
    }
}
