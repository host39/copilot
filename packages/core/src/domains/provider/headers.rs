//! Custom headers a provider connection sends with every request (for example the
//! `CF-Access-Client-Id` and `CF-Access-Client-Secret` of a gateway behind Cloudflare Access).

use std::collections::BTreeMap;

use crate::shared::errors::DomainResult;
use crate::shared::headers;
use crate::shared::secret::Secret;

/// Headers the provider adapters set themselves, compared in lowercase: the key
/// (`Authorization`, `x-api-key`, `x-goog-api-key`), the Anthropic API version, LiteLLM's tags
/// (`x-litellm-tags`, from the connection's or the chat's tags) and its request for the cost on
/// a streamed answer (`x-litellm-include-cost-in-streaming-usage`, sent to own servers), and what
/// HTTP and the request body decide.
const RESERVED: [&str; 18] = [
    "accept",
    "accept-encoding",
    "anthropic-version",
    "authorization",
    "connection",
    "content-encoding",
    "content-length",
    "content-type",
    "host",
    "keep-alive",
    "proxy-authorization",
    "te",
    "transfer-encoding",
    "upgrade",
    "x-api-key",
    "x-goog-api-key",
    "x-litellm-include-cost-in-streaming-usage",
    "x-litellm-tags",
];

/// A connection's custom headers, sealed as one JSON object of name to value (`headers_sealed`).
/// Names and values follow `shared::headers::check`; the adapters' own header names are refused
/// ([`ProviderHeaders::reserved`]), so a custom header never replaces the key or the protocol's
/// headers.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct ProviderHeaders {
    entries: BTreeMap<String, String>,
}

impl ProviderHeaders {
    /// Validates the form input; names and values are trimmed.
    pub fn new(custom: &BTreeMap<String, String>) -> DomainResult<Self> {
        Ok(Self {
            entries: headers::check(custom, Self::reserved)?,
        })
    }

    /// Whether an adapter sets the header `name` itself (any case).
    pub fn reserved(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        RESERVED.contains(&lower.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The JSON object that gets sealed.
    pub fn to_json(&self) -> Vec<u8> {
        headers::to_json(&self.entries)
    }

    /// The header pairs of an opened secret, each value kept a [`Secret`] for the adapter.
    pub fn open(secret: &Secret) -> DomainResult<Vec<(String, Secret)>> {
        Ok(headers::parse(secret)?
            .into_iter()
            .map(|(name, value)| (name, Secret::new(value)))
            .collect())
    }

    /// The header names of an opened secret, in name order.
    pub fn names(secret: &Secret) -> DomainResult<Vec<String>> {
        Ok(headers::parse(secret)?
            .into_iter()
            .map(|(name, _)| name)
            .collect())
    }
}

/// Never prints values.
impl std::fmt::Debug for ProviderHeaders {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.entries.keys()).finish()
    }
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

    #[test]
    fn keeps_cloudflare_access_headers() {
        let headers = ProviderHeaders::new(&custom(&[
            ("CF-Access-Client-Id", " id.access "),
            ("CF-Access-Client-Secret", "s3cret"),
        ]))
        .unwrap();
        let opened = ProviderHeaders::open(&Secret::new(headers.to_json())).unwrap();
        assert_eq!(
            opened,
            [
                ("CF-Access-Client-Id".to_owned(), Secret::new("id.access")),
                ("CF-Access-Client-Secret".to_owned(), Secret::new("s3cret")),
            ]
        );
        assert_eq!(
            ProviderHeaders::names(&Secret::new(headers.to_json())).unwrap(),
            ["CF-Access-Client-Id", "CF-Access-Client-Secret"]
        );
        assert!(ProviderHeaders::new(&BTreeMap::new()).unwrap().is_empty());
    }

    #[test]
    fn refuses_the_adapters_own_headers_in_any_case() {
        for name in [
            "Authorization",
            "AUTHORIZATION",
            "x-api-key",
            "X-Api-Key",
            "X-Goog-Api-Key",
            "anthropic-version",
            "Content-Type",
            "Accept",
            "Host",
            "Content-Length",
            "Transfer-Encoding",
            "X-LiteLLM-Tags",
            "X-LiteLLM-Include-Cost-In-Streaming-Usage",
        ] {
            let error = ProviderHeaders::new(&custom(&[(name, "x")])).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("The {name} header is set by Copilot."),
                "{name}"
            );
            assert!(ProviderHeaders::reserved(name), "{name}");
        }
        assert!(!ProviderHeaders::reserved("CF-Access-Client-Id"));
        assert!(!ProviderHeaders::reserved("anthropic-beta"));
    }

    #[test]
    fn checks_names_and_values() {
        let error = ProviderHeaders::new(&custom(&[("X-Team", "a\nb")])).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The X-Team header must be a single line."
        );
        let error = ProviderHeaders::new(&custom(&[("X-Team", "a"), ("x-TEAM", "b")])).unwrap_err();
        assert_eq!(error.to_string(), "The x-TEAM header is listed twice.");
    }

    #[test]
    fn never_prints_values() {
        let headers =
            ProviderHeaders::new(&custom(&[("CF-Access-Client-Secret", "TOPSECRET")])).unwrap();
        assert_eq!(format!("{headers:?}"), "{\"CF-Access-Client-Secret\"}");
        let opened = ProviderHeaders::open(&Secret::new(headers.to_json())).unwrap();
        let printed = format!("{opened:?}");
        assert!(!printed.contains("TOPSECRET"), "{printed}");
        assert!(printed.contains("CF-Access-Client-Secret"), "{printed}");
    }
}
