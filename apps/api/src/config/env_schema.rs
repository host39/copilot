//! API configuration parsed from environment variables. See `docs/ENV.md`.

use std::path::{Path, PathBuf};

use url::{Host, Url};

use copilot_core::shared::constants::{DEFAULT_MAX_STORAGE_MB_PER_USER, DEFAULT_MAX_UPLOAD_MB};
use copilot_core::{BoxError, Environment, FileLimits, LogLevel, PrivateNetwork};
use copilot_database::{DbConfig, Env, EnvParser};
use copilot_middleware::origin;
use copilot_security::SecretKey;

use crate::config::providers::{self, Providers};
use crate::helpers::auth::IdentityConfig;

/// Largest `MAX_UPLOAD_MB`: file bytes live in one Postgres `bytea` value, which holds at most
/// 1 GB.
pub const UPLOAD_MB_MAX: u64 = 1_000;
/// Largest `MAX_STORAGE_MB_PER_USER` (1 TiB), so the byte count never overflows.
pub const STORAGE_MB_MAX: u64 = 1_048_576;

/// The optional features this process serves. One the build leaves out (its Cargo feature) is off
/// whatever its variable says.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Features {
    /// `FEATURE_MEMORY` (default `true`).
    pub memory: bool,
    /// `FEATURE_RETRIEVAL` (default `true`).
    pub retrieval: bool,
    /// `FEATURE_RAG` (default `false`), only with `retrieval`.
    pub rag: bool,
    /// `FEATURE_SPECIALISTS` (default `true`).
    pub specialists: bool,
    /// `FEATURE_PLUGINS` (default `true`).
    pub plugins: bool,
}

impl Default for Features {
    /// Every feature of the build, except the one an operator turns on.
    fn default() -> Self {
        Self {
            memory: cfg!(feature = "memory"),
            retrieval: cfg!(feature = "retrieval"),
            rag: false,
            specialists: cfg!(feature = "specialists"),
            plugins: cfg!(feature = "plugins"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub environment: Environment,
    pub host: String,
    pub port: u16,
    pub log_level: LogLevel,
    /// Hostnames (or `.suffix` patterns) browsers may call the API from, besides localhost.
    pub cors_allowed_origins: Vec<String>,
    pub db: DbConfig,
    /// The connections and the embedding model of `PROVIDERS_FILE`; none without it.
    pub providers: Providers,
    /// `SECRET_KEY`: seals tool server headers and sign-ins. Required everywhere.
    pub secret_key: SecretKey,
    /// `ALLOW_PRIVATE_NETWORK`: whose connections may reach private and loopback addresses.
    pub private_network: PrivateNetwork,
    /// `MAX_UPLOAD_MB` and `MAX_STORAGE_MB_PER_USER`.
    pub files: FileLimits,
    /// `WEB_DIR`: the built web bundle the server serves, with `index.html` for client routes.
    pub web_dir: Option<PathBuf>,
    /// `PUBLIC_URL`: the origin people reach the server at (`https://copilot.example.com`), for
    /// the OAuth sign-in callback and the page it returns to. Unset: tool server sign-in is off.
    pub public_url: Option<Url>,
    /// `OAUTH_CLIENT_METADATA`: whether an `https` `PUBLIC_URL` serves as a Client ID Metadata
    /// Document for authorization servers that support those (default `true`).
    pub client_metadata: bool,
    /// `MCP_STDIO_ENABLED`: whether administrators may add and run stdio tool servers, programs
    /// on this server (default `false`).
    pub stdio_enabled: bool,
    /// `MCP_STDIO_DIR`: the absolute path under which each stdio server gets its working
    /// directory. Required when `MCP_STDIO_ENABLED` is on.
    pub stdio_dir: Option<PathBuf>,
    pub features: Features,
    /// rsauth's `AUTH_*` variables.
    pub identity: IdentityConfig,
}

impl AppConfig {
    /// Reads every variable and fails with the names of all invalid ones at once
    /// (`api.config.env.invalid SECRET_KEY, AUTH_SETUP_TOKEN`), then checks the `DB_*` ones and reads
    /// the providers file.
    pub fn parse(env: &Env) -> Result<Self, BoxError> {
        let mut parser = EnvParser::new(env);
        let environment = parser.parse::<Environment>("ENVIRONMENT");
        let host = parser
            .optional("HOST")
            .unwrap_or_else(|| "127.0.0.1".to_owned());
        let port = parser.parse_or::<u16>("PORT", 3000);
        let log_level = parser.parse_or("LOG_LEVEL", LogLevel::Info);
        let cors_allowed_origins = parser
            .optional("CORS_ALLOWED_ORIGINS")
            .map(|value| comma_list(&value))
            .unwrap_or_default();
        if cors_allowed_origins
            .iter()
            .any(|entry| origin(entry).is_none())
        {
            parser.reject("CORS_ALLOWED_ORIGINS");
        }
        let secret_key = match parser
            .optional("SECRET_KEY")
            .map(|value| SecretKey::parse(&value))
        {
            Some(Ok(key)) => Some(key),
            _ => {
                parser.reject("SECRET_KEY");
                None
            }
        };
        let providers_file = parser.optional("PROVIDERS_FILE").map(PathBuf::from);
        let private_network = parser.parse_or("ALLOW_PRIVATE_NETWORK", PrivateNetwork::Admins);
        let max_upload_mb = parser.parse_or("MAX_UPLOAD_MB", DEFAULT_MAX_UPLOAD_MB);
        let max_storage_mb =
            parser.parse_or("MAX_STORAGE_MB_PER_USER", DEFAULT_MAX_STORAGE_MB_PER_USER);
        let web_dir = parser.optional("WEB_DIR").map(PathBuf::from);
        let public_url = match parser.optional("PUBLIC_URL") {
            Some(text) => {
                let parsed = public_origin(&text);
                if parsed.is_none() {
                    parser.reject("PUBLIC_URL");
                }
                parsed
            }
            None => None,
        };
        let client_metadata = parser.parse_or("OAUTH_CLIENT_METADATA", true);
        let stdio_enabled = parser.parse_or("MCP_STDIO_ENABLED", false);
        let stdio_dir = parser.optional("MCP_STDIO_DIR").map(PathBuf::from);
        let built = Features::default();
        let retrieval = parser.parse_or("FEATURE_RETRIEVAL", true) && built.retrieval;
        let features = Features {
            memory: parser.parse_or("FEATURE_MEMORY", true) && built.memory,
            retrieval,
            rag: parser.parse_or("FEATURE_RAG", false) && cfg!(feature = "rag") && retrieval,
            specialists: parser.parse_or("FEATURE_SPECIALISTS", true) && built.specialists,
            plugins: parser.parse_or("FEATURE_PLUGINS", true) && built.plugins,
        };
        let identity = IdentityConfig::parse(env).map_err(|fields| {
            for field in fields {
                parser.reject(field);
            }
        });

        if port == 0 {
            parser.reject("PORT");
        }
        if !(1..=UPLOAD_MB_MAX).contains(&max_upload_mb) {
            parser.reject("MAX_UPLOAD_MB");
        }
        if !(1..=STORAGE_MB_MAX).contains(&max_storage_mb) {
            parser.reject("MAX_STORAGE_MB_PER_USER");
        }
        if web_dir.as_deref().is_some_and(|dir| !is_bundle(dir)) {
            parser.reject("WEB_DIR");
        }
        let stdio_dir_valid = stdio_dir.as_deref().is_none_or(Path::is_absolute);
        if !stdio_dir_valid || (stdio_enabled && stdio_dir.is_none()) {
            parser.reject("MCP_STDIO_DIR");
        }
        parser.finish("api.config.env.invalid")?;

        Ok(Self {
            environment,
            host,
            port,
            log_level,
            cors_allowed_origins,
            db: DbConfig::parse(env)?,
            secret_key: secret_key.expect("finish() fails when SECRET_KEY is invalid"),
            providers: match providers_file {
                Some(path) => providers::load(&path, env, private_network)?,
                None => Providers::default(),
            },
            private_network,
            files: FileLimits {
                max_upload_mb,
                max_storage_mb,
            },
            web_dir,
            public_url,
            client_metadata,
            stdio_enabled,
            stdio_dir,
            features,
            identity: identity.expect("finish() fails when an AUTH_* variable is invalid"),
        })
    }
}

fn comma_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `PUBLIC_URL` as an origin: `https`, or plain `http` for a loopback host only (redirect URIs
/// must be `https` or `localhost`, MCP authorization Security Considerations); no path beyond
/// `/`, no query, fragment, or credentials.
fn public_origin(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let loopback = match url.host()? {
        Host::Domain(domain) => domain == "localhost",
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    };
    let scheme = url.scheme() == "https" || (url.scheme() == "http" && loopback);
    let bare = url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    (scheme && bare).then_some(url)
}

/// A directory with the bundle's `index.html`, which client routes fall back to.
fn is_bundle(dir: &Path) -> bool {
    dir.join("index.html").is_file()
}

#[cfg(test)]
mod tests {
    use copilot_database::EnvError;

    use super::*;

    /// `openssl rand -base64 32` of 32 zero bytes, for tests only.
    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    /// A `server opaque-setup`, for tests only.
    const OPAQUE_SETUP: &str = "opaque-v1:DWw2ywi8Dh-RJfqFNs_5RsxkbfyeQfn5uUZ6DPW3pkHGIpx6KDC6CMycZvafzNOKMm0cLNC9enf4uefaWHRcnVzp6m0XugmQTKiPo9eiXpGWtTxyqXb22LY1zFzRNIUBaLHB6pTEXh-qd-WVYYuuKi9K78YrnwDT9MRKZbpxPXs";

    const BASE: [(&str, &str); 7] = [
        ("DB_HOST", "localhost"),
        ("DB_PORT", "5432"),
        ("DB_NAME", "copilot"),
        ("DB_USER", "postgres"),
        ("DB_PASSWORD", "postgres"),
        ("SECRET_KEY", KEY),
        ("AUTH_OPAQUE_SETUP", OPAQUE_SETUP),
    ];

    fn env(extra: &[(&str, &str)]) -> Env {
        let mut pairs: Vec<(&str, &str)> = BASE.to_vec();
        for (name, value) in extra {
            pairs.retain(|(existing, _)| existing != name);
            pairs.push((name, value));
        }
        pairs
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }

    fn env_error(parsed: Result<AppConfig, BoxError>) -> EnvError {
        *parsed
            .expect_err("invalid")
            .downcast()
            .expect("a variable's error")
    }

    fn invalid(extra: &[(&str, &str)]) -> Vec<&'static str> {
        let error = env_error(AppConfig::parse(&env(extra)));
        assert_eq!(error.key, "api.config.env.invalid");
        error.fields
    }

    #[test]
    fn applies_defaults() {
        let config = AppConfig::parse(&env(&[("ENVIRONMENT", "local")])).expect("valid");
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.port, 3000);
        assert_eq!(config.log_level, LogLevel::Info);
        assert!(config.cors_allowed_origins.is_empty());
        assert_eq!(config.private_network, PrivateNetwork::Admins);
        assert_eq!(config.files.max_upload_mb, 25);
        assert_eq!(config.files.max_storage_mb, 1_024);
        assert_eq!(config.web_dir, None);
        assert_eq!(config.public_url, None);
        assert!(config.client_metadata);
        assert!(config.providers.connections.is_empty());
    }

    #[test]
    fn public_url_is_an_https_or_loopback_origin() {
        let local = ("ENVIRONMENT", "local");
        for (value, expected) in [
            (
                "https://copilot.example.com",
                "https://copilot.example.com/",
            ),
            (
                "https://copilot.example.com/",
                "https://copilot.example.com/",
            ),
            (
                "https://copilot.example.com:8443",
                "https://copilot.example.com:8443/",
            ),
            ("http://localhost:4000", "http://localhost:4000/"),
            ("http://127.0.0.1:3000/", "http://127.0.0.1:3000/"),
            ("http://[::1]:3000", "http://[::1]:3000/"),
        ] {
            let config = AppConfig::parse(&env(&[local, ("PUBLIC_URL", value)])).expect(value);
            assert_eq!(config.public_url.unwrap().as_str(), expected, "{value}");
        }
        for value in [
            "copilot.example.com",
            "http://copilot.example.com",
            "http://192.168.1.5:3000",
            "https://copilot.example.com/app",
            "https://copilot.example.com/?x=1",
            "https://user:pass@copilot.example.com",
            "ftp://copilot.example.com",
        ] {
            assert_eq!(
                invalid(&[local, ("PUBLIC_URL", value)]),
                ["PUBLIC_URL"],
                "{value}"
            );
        }
        let off =
            AppConfig::parse(&env(&[local, ("OAUTH_CLIENT_METADATA", "false")])).expect("valid");
        assert!(!off.client_metadata);
        assert_eq!(
            invalid(&[local, ("OAUTH_CLIENT_METADATA", "maybe")]),
            ["OAUTH_CLIENT_METADATA"]
        );
    }

    #[test]
    fn stdio_is_off_by_default_and_needs_an_absolute_directory() {
        let config = AppConfig::parse(&env(&[("ENVIRONMENT", "local")])).expect("valid");
        assert!(!config.stdio_enabled);
        assert_eq!(config.stdio_dir, None);

        let local = ("ENVIRONMENT", "local");
        let on = AppConfig::parse(&env(&[
            local,
            ("MCP_STDIO_ENABLED", "true"),
            ("MCP_STDIO_DIR", "/var/lib/copilot/mcp"),
        ]))
        .expect("valid");
        assert!(on.stdio_enabled);
        assert_eq!(on.stdio_dir, Some(PathBuf::from("/var/lib/copilot/mcp")));

        assert_eq!(
            invalid(&[local, ("MCP_STDIO_ENABLED", "true")]),
            ["MCP_STDIO_DIR"],
            "on without a directory"
        );
        assert_eq!(
            invalid(&[local, ("MCP_STDIO_DIR", "relative/mcp")]),
            ["MCP_STDIO_DIR"]
        );
        assert_eq!(
            invalid(&[local, ("MCP_STDIO_ENABLED", "yes please")]),
            ["MCP_STDIO_ENABLED"]
        );
    }

    #[test]
    fn features_are_those_of_the_build_unless_turned_off() {
        let local = ("ENVIRONMENT", "local");
        let config = AppConfig::parse(&env(&[local])).expect("valid");
        assert_eq!(config.features, Features::default());
        let on = env(&[
            local,
            ("FEATURE_MEMORY", "true"),
            ("FEATURE_RETRIEVAL", "false"),
            ("FEATURE_RAG", "true"),
        ]);
        let config = AppConfig::parse(&on).expect("valid");
        assert_eq!(
            config.features,
            Features {
                memory: cfg!(feature = "memory"),
                retrieval: false,
                rag: false,
                specialists: cfg!(feature = "specialists"),
                plugins: cfg!(feature = "plugins"),
            }
        );
        let config = AppConfig::parse(&env(&[local, ("FEATURE_RAG", "true")])).expect("valid");
        assert_eq!(config.features.rag, cfg!(feature = "rag"));
        assert_eq!(
            invalid(&[local, ("FEATURE_MEMORY", "maybe")]),
            ["FEATURE_MEMORY"]
        );
    }

    #[test]
    fn rejects_port_zero() {
        assert_eq!(
            invalid(&[("ENVIRONMENT", "production"), ("PORT", "0")]),
            ["PORT"]
        );
    }

    #[test]
    fn reports_invalid_values() {
        assert_eq!(
            invalid(&[
                ("ENVIRONMENT", "qa"),
                ("PORT", "http"),
                ("LOG_LEVEL", "loud")
            ]),
            ["ENVIRONMENT", "PORT", "LOG_LEVEL"]
        );
    }

    #[test]
    fn takes_exact_cors_origins() {
        let config = AppConfig::parse(&env(&[
            ("ENVIRONMENT", "local"),
            (
                "CORS_ALLOWED_ORIGINS",
                "https://app.example.com, tauri://localhost,",
            ),
        ]))
        .expect("valid");
        assert_eq!(
            config.cors_allowed_origins,
            vec!["https://app.example.com", "tauri://localhost"]
        );
        let suffix = (
            "CORS_ALLOWED_ORIGINS",
            "https://app.example.com,.example.org",
        );
        let fields = invalid(&[("ENVIRONMENT", "local"), suffix]);
        assert_eq!(fields, ["CORS_ALLOWED_ORIGINS"]);
    }

    #[test]
    fn a_providers_file_that_cannot_be_read_is_named() {
        let error = AppConfig::parse(&env(&[
            ("ENVIRONMENT", "local"),
            ("PROVIDERS_FILE", "/nowhere/providers.toml"),
        ]))
        .expect_err("invalid");
        assert_eq!(
            error.to_string(),
            "api.config.providers.invalid Cannot read /nowhere/providers.toml: entity not found."
        );
    }

    #[test]
    fn requires_a_32_byte_base64_secret_key() {
        let local = ("ENVIRONMENT", "local");
        assert_eq!(invalid(&[local, ("SECRET_KEY", "")]), ["SECRET_KEY"]);
        assert_eq!(
            invalid(&[local, ("SECRET_KEY", "not base64!")]),
            ["SECRET_KEY"]
        );
        assert_eq!(
            invalid(&[local, ("SECRET_KEY", "AAAAAAAAAAAAAAAAAAAAAA==")]),
            ["SECRET_KEY"],
            "16 bytes"
        );
        let mut missing = env(&[local]).vars().clone();
        missing.remove("SECRET_KEY");
        let error = env_error(AppConfig::parse(&missing.into_iter().collect()));
        assert_eq!(error.fields, ["SECRET_KEY"]);

        let padded = format!("  {KEY}\n");
        let config = AppConfig::parse(&env(&[local, ("SECRET_KEY", &padded)])).expect("valid");
        assert_eq!(
            config.secret_key.id(),
            SecretKey::parse(KEY).expect("valid").id()
        );
    }

    #[test]
    fn reads_the_private_network_setting() {
        for (value, expected) in [
            ("none", PrivateNetwork::None),
            ("admins", PrivateNetwork::Admins),
            ("all", PrivateNetwork::All),
        ] {
            let config = AppConfig::parse(&env(&[
                ("ENVIRONMENT", "local"),
                ("ALLOW_PRIVATE_NETWORK", value),
            ]))
            .expect("valid");
            assert_eq!(config.private_network, expected);
        }
        assert_eq!(
            invalid(&[
                ("ENVIRONMENT", "local"),
                ("ALLOW_PRIVATE_NETWORK", "everyone")
            ]),
            ["ALLOW_PRIVATE_NETWORK"]
        );
    }

    #[test]
    fn bounds_the_file_limits() {
        let local = ("ENVIRONMENT", "local");
        let config = AppConfig::parse(&env(&[
            local,
            ("MAX_UPLOAD_MB", "1000"),
            ("MAX_STORAGE_MB_PER_USER", "1"),
        ]))
        .expect("valid");
        assert_eq!(config.files.max_upload_mb, 1_000);
        assert_eq!(config.files.max_storage_mb, 1);
        assert_eq!(
            invalid(&[
                local,
                ("MAX_UPLOAD_MB", "0"),
                ("MAX_STORAGE_MB_PER_USER", "0")
            ]),
            ["MAX_UPLOAD_MB", "MAX_STORAGE_MB_PER_USER"]
        );
        assert_eq!(
            invalid(&[
                local,
                ("MAX_UPLOAD_MB", "1001"),
                ("MAX_STORAGE_MB_PER_USER", "1048577")
            ]),
            ["MAX_UPLOAD_MB", "MAX_STORAGE_MB_PER_USER"]
        );
        assert_eq!(
            invalid(&[local, ("MAX_UPLOAD_MB", "-1")]),
            ["MAX_UPLOAD_MB"]
        );
    }

    #[test]
    fn web_dir_must_hold_the_bundle() {
        let dir = std::env::temp_dir().join(format!("copilot-web-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.to_str().expect("utf-8 path");
        let local = ("ENVIRONMENT", "local");
        assert_eq!(
            invalid(&[local, ("WEB_DIR", path)]),
            ["WEB_DIR"],
            "no index.html"
        );

        std::fs::write(dir.join("index.html"), "<!doctype html>").expect("index");
        let config = AppConfig::parse(&env(&[local, ("WEB_DIR", path)])).expect("valid");
        assert_eq!(config.web_dir.as_deref(), Some(dir.as_path()));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn reports_invalid_auth_variables_with_the_others() {
        let fields = invalid(&[
            ("ENVIRONMENT", "local"),
            ("SECRET_KEY", ""),
            ("AUTH_SETUP_TOKEN", "short"),
            ("AUTH_REGISTRATION", "maybe"),
        ]);
        assert!(fields.contains(&"SECRET_KEY"));
        assert!(fields.contains(&"AUTH_SETUP_TOKEN"));
        assert!(fields.contains(&"AUTH_REGISTRATION"));
    }
}
