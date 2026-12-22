//! CORS for browser clients.
//!
//! An origin is allowed when it equals an entry in `allowed_origins` (scheme, host, and port, as
//! the browser sends it), or, with `allow_localhost`, when it is `localhost` / `127.0.0.1` over
//! HTTP on any port.

use axum::http::{HeaderValue, Method};
use tower_http::cors::{AllowHeaders, AllowOrigin, CorsLayer};

use crate::request_id::REQUEST_ID_HEADER;

#[derive(Clone, Debug, Default)]
pub struct CorsOptions {
    /// Allow requests from localhost (useful for local development).
    pub allow_localhost: bool,
    /// Exact origins to allow, each one checked by [`origin`] (for example
    /// `https://app.example.com`).
    pub allowed_origins: Vec<String>,
}

pub fn cors(options: CorsOptions) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(
            move |origin: &HeaderValue, _parts| {
                origin
                    .to_str()
                    .is_ok_and(|origin| is_allowed(origin, &options))
            },
        ))
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::PUT,
            Method::POST,
            Method::DELETE,
            Method::PATCH,
        ])
        .allow_headers(AllowHeaders::mirror_request())
        .expose_headers([REQUEST_ID_HEADER])
}

fn is_allowed(origin: &str, options: &CorsOptions) -> bool {
    options.allowed_origins.iter().any(|entry| entry == origin)
        || (options.allow_localhost && is_localhost(origin))
}

fn is_localhost(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("http://") else {
        return false;
    };
    let (host, port) = authority.split_once(':').unwrap_or((authority, "80"));
    matches!(host, "localhost" | "127.0.0.1") && port.parse::<u16>().is_ok()
}

/// A configured origin in the form browsers send: `scheme://host` or `scheme://host:port`, in
/// lowercase, with no path, query, credentials, or wildcard. `None` for anything else, so a typo
/// stops the server at startup instead of silently allowing nothing or too much.
pub fn origin(entry: &str) -> Option<String> {
    let (scheme, authority) = entry.split_once("://")?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !authority.ends_with(']') => (host, Some(port)),
        _ => (authority, None),
    };
    let named = |text: &str, extra: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|symbol| symbol.is_ascii_alphanumeric() || extra.contains(symbol))
    };
    let address = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'));
    let valid = named(scheme, "+-.")
        && address.map_or_else(|| named(host, "-."), |digits| named(digits, ":"))
        && port.is_none_or(|digits| digits.parse::<u16>().is_ok())
        && !entry.chars().any(|symbol| symbol.is_ascii_uppercase());
    valid.then(|| entry.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(allow_localhost: bool, allowed: &[&str]) -> CorsOptions {
        CorsOptions {
            allow_localhost,
            allowed_origins: allowed.iter().map(|entry| (*entry).to_owned()).collect(),
        }
    }

    #[test]
    fn allows_localhost_only_when_enabled() {
        for origin in [
            "http://localhost:4000",
            "http://127.0.0.1",
            "http://localhost",
        ] {
            assert!(is_allowed(origin, &options(true, &[])), "{origin}");
            assert!(!is_allowed(origin, &options(false, &[])), "{origin}");
        }
    }

    #[test]
    fn localhost_lookalikes_stay_out() {
        for origin in [
            "https://localhost:4000",
            "http://localhost.example.com",
            "http://example.com:80@localhost",
            "http://localhost:4000@example.com",
            "http://127.0.0.1.example.com",
            "null",
        ] {
            assert!(!is_allowed(origin, &options(true, &[])), "{origin}");
        }
    }

    #[test]
    fn matches_scheme_host_and_port() {
        let rules = options(false, &["https://app.example.com", "tauri://localhost"]);
        assert!(is_allowed("https://app.example.com", &rules));
        assert!(is_allowed("tauri://localhost", &rules));
        for origin in [
            "http://app.example.com",
            "https://app.example.com:8443",
            "https://evil.app.example.com",
            "https://app.example.com.evil.test",
        ] {
            assert!(!is_allowed(origin, &rules), "{origin}");
        }
    }

    #[test]
    fn accepts_origins_as_browsers_send_them() {
        for entry in [
            "https://app.example.com",
            "http://localhost:4000",
            "tauri://localhost",
            "http://[::1]:4000",
            "http://[::1]",
        ] {
            assert_eq!(origin(entry).as_deref(), Some(entry));
        }
    }

    #[test]
    fn refuses_anything_that_is_not_an_origin() {
        for entry in [
            "app.example.com",
            ".example.com",
            "https://*.example.com",
            "https://app.example.com/",
            "https://app.example.com/path",
            "https://user@app.example.com",
            "https://App.Example.com",
            "https://app.example.com:port",
            "https://",
            "*",
        ] {
            assert_eq!(origin(entry), None, "{entry}");
        }
    }
}
