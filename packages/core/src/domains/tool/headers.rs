//! Tool server credentials: a bearer token and custom headers, sealed together.

use std::collections::BTreeMap;

use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::headers;
use crate::shared::secret::Secret;

/// Headers the MCP client sets itself, compared in lowercase. Names starting with `mcp-` are
/// reserved too (`Mcp-Session-Id`, `Mcp-Method`, `Mcp-Name`, `Mcp-Param-*`).
const RESERVED: [&str; 8] = [
    "accept",
    "connection",
    "content-length",
    "content-type",
    "host",
    "last-event-id",
    "mcp-protocol-version",
    "transfer-encoding",
];
const AUTHORIZATION: &str = "Authorization";

/// The credentials a tool server request carries: an optional bearer token and custom headers.
///
/// They are sealed as one JSON object of header name to value (`headers_sealed`), with the
/// bearer token stored as `Authorization: Bearer <token>`, so the MCP adapter only copies
/// [`ToolHeaders::entries`] onto each request. A custom `Authorization` header is rejected when
/// the bearer field is set. Names and values follow `shared::headers::check`.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct ToolHeaders {
    entries: BTreeMap<String, String>,
}

impl ToolHeaders {
    /// Validates the form input. A blank bearer token means none; header values are trimmed.
    pub fn new(bearer: Option<&str>, custom: &BTreeMap<String, String>) -> DomainResult<Self> {
        let bearer = bearer.map(str::trim).filter(|token| !token.is_empty());
        let mut entries = headers::check(custom, reserved)?;
        if bearer.is_some()
            && entries
                .keys()
                .any(|name| name.eq_ignore_ascii_case(AUTHORIZATION))
        {
            return Err(DomainError::validation(
                "Set either a bearer token or a custom Authorization header, not both.",
            )
            .with_field("headers"));
        }
        if let Some(token) = bearer {
            if token
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
            {
                return Err(DomainError::validation(
                    "The bearer token must not contain spaces or line breaks.",
                )
                .with_field("bearer"));
            }
            entries.insert(AUTHORIZATION.to_owned(), format!("Bearer {token}"));
        }
        Ok(Self { entries })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The JSON object that gets sealed.
    pub fn to_json(&self) -> Vec<u8> {
        headers::to_json(&self.entries)
    }

    /// The header pairs of an opened secret, for the MCP adapter.
    pub fn entries(secret: &Secret) -> DomainResult<Vec<(String, String)>> {
        headers::parse(secret)
    }
}

/// Never prints values.
impl std::fmt::Debug for ToolHeaders {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.entries.keys()).finish()
    }
}

/// The MCP client's own headers (`lower` is lowercase).
fn reserved(lower: &str) -> bool {
    RESERVED.contains(&lower) || lower.starts_with("mcp-")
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

    fn round_trip(headers: &ToolHeaders) -> Vec<(String, String)> {
        ToolHeaders::entries(&Secret::new(headers.to_json())).unwrap()
    }

    #[test]
    fn stores_the_bearer_token_as_an_authorization_header() {
        let headers = ToolHeaders::new(Some("  tok-1 "), &custom(&[("X-Team", " core ")])).unwrap();
        assert_eq!(
            round_trip(&headers),
            [
                ("Authorization".to_owned(), "Bearer tok-1".to_owned()),
                ("X-Team".to_owned(), "core".to_owned()),
            ]
        );
        assert!(
            ToolHeaders::new(Some("  "), &BTreeMap::new())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn allows_a_custom_authorization_header_without_a_bearer_token() {
        let headers = ToolHeaders::new(None, &custom(&[("authorization", "Token abc")])).unwrap();
        assert_eq!(
            round_trip(&headers),
            [("authorization".to_owned(), "Token abc".to_owned())]
        );
    }

    #[test]
    fn rejects_a_custom_authorization_header_with_a_bearer_token() {
        let error =
            ToolHeaders::new(Some("tok"), &custom(&[("AUTHORIZATION", "Token abc")])).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Set either a bearer token or a custom Authorization header, not both."
        );
    }

    #[test]
    fn rejects_reserved_invalid_and_duplicate_headers() {
        let cases = [
            (
                custom(&[("Host", "x")]),
                "The Host header is set by Copilot.",
            ),
            (
                custom(&[("Mcp-Session-Id", "x")]),
                "The Mcp-Session-Id header is set by Copilot.",
            ),
            (
                custom(&[("X Team", "x")]),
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
            let error = ToolHeaders::new(None, &input).unwrap_err();
            assert_eq!(error.to_string(), message);
        }
        let error = ToolHeaders::new(Some("a b"), &BTreeMap::new()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The bearer token must not contain spaces or line breaks."
        );
    }

    #[test]
    fn never_prints_values() {
        let headers = ToolHeaders::new(Some("secret-token"), &BTreeMap::new()).unwrap();
        assert_eq!(format!("{headers:?}"), "{\"Authorization\"}");
    }

    #[test]
    fn rejects_a_secret_that_is_not_a_string_map() {
        assert!(ToolHeaders::entries(&Secret::new("[1]")).is_err());
        assert!(ToolHeaders::entries(&Secret::new("{\"a\": 1}")).is_err());
        assert!(ToolHeaders::entries(&Secret::new("not json")).is_err());
    }
}
