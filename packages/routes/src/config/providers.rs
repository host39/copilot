//! The providers file (`PROVIDERS_FILE`): the connections to model providers, in TOML. See
//! `docs/PROVIDERS.md`. It holds API keys, so an error never repeats a value of the file: it
//! names the line, the connection, and the setting.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;

#[cfg(feature = "rag")]
use copilot_core::shared::constants::SCAN_MAX_PAGES;
use copilot_core::{
    Actor, Audience, CapabilityOverrides, Connections, ModelRule, NewProvider, OpenAiApi, Preset,
    Price, PrivateNetwork, Provider, ProviderKind, UserId,
};
#[cfg(feature = "rag")]
use copilot_core::{EmbeddingModel, NewEmbedding, NewScans, ScanModel};
use copilot_database::Env;
use serde::Deserialize;

/// Why the providers file cannot be used, in words an operator can act on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProvidersError(String);

impl std::fmt::Display for ProvidersError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "api.config.providers.invalid {}", self.0)
    }
}

impl std::error::Error for ProvidersError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    default_model: Option<String>,
    #[cfg_attr(
        not(feature = "rag"),
        expect(dead_code, reason = "a light build takes the same file")
    )]
    embedding: Option<EmbeddingEntry>,
    #[cfg_attr(
        not(feature = "rag"),
        expect(dead_code, reason = "a light build takes the same file")
    )]
    scans: Option<ScansEntry>,
    #[serde(default, rename = "connection")]
    connections: Vec<Connection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connection {
    id: String,
    name: Option<String>,
    preset: String,
    kind: Option<String>,
    api: Option<String>,
    base_url: Option<String>,
    api_key: Option<Value>,
    #[serde(default)]
    headers: BTreeMap<String, Value>,
    #[serde(default)]
    tags: Vec<String>,
    access: Option<String>,
    #[serde(default)]
    models: Vec<ModelEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(
    not(feature = "rag"),
    expect(dead_code, reason = "a light build takes the same file")
)]
struct EmbeddingEntry {
    model: String,
    dimensions: u32,
    #[serde(default)]
    query_prefix: String,
    #[serde(default)]
    document_prefix: String,
    #[serde(default)]
    price: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(
    not(feature = "rag"),
    expect(dead_code, reason = "a light build takes the same file")
)]
struct ScansEntry {
    model: String,
    prompt: Option<String>,
    max_pages: Option<u32>,
    #[serde(default)]
    page_price: f64,
}

/// A secret: written in the file, or read from an environment variable or another file.
#[derive(Deserialize)]
#[serde(untagged)]
enum Value {
    Text(String),
    Env(FromEnv),
    File(FromFile),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromEnv {
    env: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromFile {
    file: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelEntry {
    id: String,
    name: Option<String>,
    context_window: Option<u32>,
    max_output_tokens: Option<u32>,
    vision: Option<bool>,
    pdf: Option<bool>,
    tools: Option<bool>,
    audio_in: Option<bool>,
    audio_out: Option<bool>,
    image_out: Option<bool>,
    image_only: Option<bool>,
    reasoning: Option<bool>,
    price: Option<PriceEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PriceEntry {
    input: f64,
    output: f64,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
}

/// What the providers file sets.
#[derive(Clone, Debug, Default)]
pub struct Providers {
    pub connections: Connections,
    #[cfg(feature = "rag")]
    pub embedding: Option<EmbeddingModel>,
    #[cfg(feature = "rag")]
    pub scans: Option<ScanModel>,
}

/// Reads the file at `path`. The operator wrote it, so its connections reach
/// the addresses an administrator's may (`network`).
pub fn load(path: &Path, env: &Env, network: PrivateNetwork) -> Result<Providers, ProvidersError> {
    let text = read(path)?;
    parse(&text, env, network)
}

fn parse(text: &str, env: &Env, network: PrivateNetwork) -> Result<Providers, ProvidersError> {
    let file: File = toml::from_str(text).map_err(|error| unreadable(text, &error))?;
    let scope = network.scope(&Actor::admin(UserId::new(uuid::Uuid::nil())));
    let providers = file
        .connections
        .into_iter()
        .map(|connection| {
            let id = connection.id.clone();
            connection
                .define(env)
                .and_then(|input| Provider::define(input, scope).map_err(|error| error.to_string()))
                .map_err(|reason| ProvidersError(format!("Connection {id:?}: {reason}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let connections = Connections::new(providers, file.default_model.as_deref())
        .map_err(|error| ProvidersError(error.to_string()))?;
    Ok(Providers {
        #[cfg(feature = "rag")]
        embedding: file
            .embedding
            .map(|embedding| embedding.define(&connections))
            .transpose()?,
        #[cfg(feature = "rag")]
        scans: file
            .scans
            .map(|scans| scans.define(&connections))
            .transpose()?,
        connections,
    })
}

#[cfg(feature = "rag")]
impl EmbeddingEntry {
    fn define(self, connections: &Connections) -> Result<EmbeddingModel, ProvidersError> {
        let input = NewEmbedding {
            model: self.model,
            dimensions: Some(self.dimensions),
            query_prefix: self.query_prefix,
            document_prefix: self.document_prefix,
            price: self.price,
        };
        EmbeddingModel::define(input, connections)
            .map_err(|error| ProvidersError(format!("[embedding]: {error}")))
    }
}

#[cfg(feature = "rag")]
impl ScansEntry {
    fn define(self, connections: &Connections) -> Result<ScanModel, ProvidersError> {
        let input = NewScans {
            model: self.model,
            prompt: self.prompt,
            max_pages: self.max_pages.unwrap_or(SCAN_MAX_PAGES),
            page_price: self.page_price,
        };
        ScanModel::define(input, connections)
            .map_err(|error| ProvidersError(format!("[scans]: {error}")))
    }
}

impl Connection {
    fn define(self, env: &Env) -> Result<NewProvider, String> {
        let preset = choice("preset", &self.preset, &Preset::ALL.map(Preset::as_str))?;
        let mut input = NewProvider::new(&self.id, preset);
        input.name = self.name;
        input.kind = self
            .kind
            .map(|kind| choice::<ProviderKind>("kind", &kind, &["openai", "anthropic"]))
            .transpose()?;
        input.api = self
            .api
            .map(|api| choice("api", &api, &OpenAiApi::ALL.map(OpenAiApi::as_str)))
            .transpose()?;
        input.base_url = self.base_url;
        input.api_key = self
            .api_key
            .map(|key| key.resolve("api_key", env))
            .transpose()?;
        for (name, value) in self.headers {
            let value = value.resolve(&format!("The header {name}"), env)?;
            input.headers.insert(name, value);
        }
        input.tags = self.tags;
        input.audience = match self.access.as_deref() {
            None | Some("everyone") => Audience::Everyone,
            Some("selected") => Audience::Selected,
            Some(_) => return Err("access must be everyone or selected.".to_owned()),
        };
        input.models = self.models.into_iter().map(ModelEntry::rule).collect();
        Ok(input)
    }
}

impl ModelEntry {
    fn rule(self) -> ModelRule {
        ModelRule {
            remote_id: self.id,
            display_name: self.name,
            context_window: self.context_window,
            max_output_tokens: self.max_output_tokens,
            capabilities: CapabilityOverrides {
                vision: self.vision,
                pdf: self.pdf,
                tools: self.tools,
                audio_in: self.audio_in,
                audio_out: self.audio_out,
                image_out: self.image_out,
                image_only: self.image_only,
                reasoning: self.reasoning,
            },
            price: self.price.map(|price| Price {
                input: price.input,
                output: price.output,
                cache_read: price.cache_read,
                cache_write: price.cache_write,
            }),
        }
    }
}

impl Value {
    /// `setting` is what the value is for. A variable or file that is missing or blank is an
    /// error: the connection would silently go without its key.
    fn resolve(self, setting: &str, env: &Env) -> Result<String, String> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Env(FromEnv { env: name }) => env
                .get(&name)
                .map(str::to_owned)
                .ok_or_else(|| format!("{setting} needs the environment variable {name}.")),
            Self::File(FromFile { file }) => {
                let text = read(Path::new(&file)).map_err(|error| error.0)?;
                let text = text.trim();
                if text.is_empty() {
                    Err(format!("{setting} needs the file {file}, which is empty."))
                } else {
                    Ok(text.to_owned())
                }
            }
        }
    }
}

fn read(path: &Path) -> Result<String, ProvidersError> {
    std::fs::read_to_string(path).map_err(|error| {
        ProvidersError(format!("Cannot read {}: {}.", path.display(), error.kind()))
    })
}

fn choice<T: FromStr>(setting: &str, text: &str, options: &[&str]) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("{setting} must be one of {}.", options.join(", ")))
}

/// Where the TOML is wrong. Only messages that name settings are repeated; any other may quote a
/// value, which can be a key.
fn unreadable(text: &str, error: &toml::de::Error) -> ProvidersError {
    let line = error.span().map_or(1, |span| {
        text.bytes()
            .take(span.start)
            .filter(|byte| *byte == b'\n')
            .count()
            + 1
    });
    let message = error.message();
    let reason = if ["unknown field ", "missing field "]
        .iter()
        .any(|start| message.starts_with(start))
    {
        message
    } else {
        "not valid TOML, or a value of the wrong type"
    };
    ProvidersError(format!("Line {line}: {reason}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connections(text: &str) -> Result<Connections, String> {
        let env = Env::from([("GATEWAY_KEY", "sk-from-env"), ("BLANK", " ")]);
        parse(text, &env, PrivateNetwork::Admins)
            .map(|providers| providers.connections)
            .map_err(|error| error.0)
    }

    fn error(text: &str) -> String {
        connections(text).expect_err("invalid")
    }

    #[test]
    fn the_sample_file_is_valid() {
        let sample = include_str!("../../../../apps/api/providers.sample.toml");
        let sample = connections(sample).expect("valid");
        assert!(sample.is_empty(), "every connection is commented out");

        let mut on = String::new();
        for line in include_str!("../../../../apps/api/providers.sample.toml").lines() {
            // Settings are commented with `#`, prose with `# `.
            match line.strip_prefix('#') {
                Some(setting) if !setting.starts_with(' ') => on.push_str(setting),
                _ => on.push_str(line),
            }
            on.push('\n');
        }
        let env = Env::from([("OPENAI_API_KEY", "a"), ("ANTHROPIC_API_KEY", "b")]);
        let all = parse(&on, &env, PrivateNetwork::Admins).expect("valid when uncommented");
        assert!(all.connections.all().len() >= 2);
        #[cfg(feature = "rag")]
        assert!(all.embedding.is_some());
    }

    #[test]
    fn reads_every_setting() {
        let found = connections(
            r#"
            default_model = "gateway/large"

            [[connection]]
            id = "gateway"
            name = "Team gateway"
            preset = "custom"
            api = "responses"
            base_url = "http://192.168.1.20:4000/v1"
            api_key = { env = "GATEWAY_KEY" }
            headers = { X-Team = "core" }
            tags = ["team:core"]
            access = "selected"

            [[connection.models]]
            id = "large"
            name = "Large"
            context_window = 200000
            max_output_tokens = 32000
            vision = false
            price = { input = 3, output = 15.5, cache_read = 0.3 }

            [[connection]]
            id = "claude"
            preset = "anthropic"
            api_key = "sk-ant"
            "#,
        )
        .expect("valid");
        let found = found.all();
        let [gateway, claude] = found.as_slice() else {
            panic!("two connections");
        };
        assert_eq!(gateway.name(), "Team gateway");
        assert_eq!(gateway.api(), Some(OpenAiApi::Responses));
        assert_eq!(gateway.audience(), Audience::Selected);
        assert_eq!(gateway.header_names(), ["X-Team"]);
        assert_eq!(gateway.tags().to_vec(), ["team:core"]);
        let target = gateway.target();
        assert_eq!(target.api_key.expect("a key").expose(), b"sk-from-env");
        let rule = gateway.rule("large").expect("a rule");
        assert_eq!(rule.capabilities.vision, Some(false));
        let price = rule.price.expect("a price");
        assert_eq!((price.input, price.output), (3.0, 15.5));
        assert_eq!((price.cache_read, price.cache_write), (Some(0.3), None));
        assert_eq!(claude.name(), "claude");
        assert_eq!(claude.audience(), Audience::Everyone);
        assert!(claude.models().is_empty(), "every listed model");
    }

    #[cfg(feature = "rag")]
    #[test]
    fn reads_the_embedding_model() {
        let read = |setting: &str| {
            let text = format!(
                "[embedding]\nmodel = \"local/gemma\"\n{setting}\n[[connection]]\nid = \"local\"\n\
                 preset = \"ollama\""
            );
            parse(&text, &Env::from([]), PrivateNetwork::Admins).map_err(|error| error.0)
        };
        let found = read("dimensions = 768\nquery_prefix = \"query: \"\nprice = 1").expect("valid");
        let model = found.embedding.expect("a model");
        assert_eq!(model.target().dimensions, Some(768));
        assert_eq!(model.query("a"), "query: a");
        assert_eq!(
            read("").expect_err("no size"),
            "Line 1: missing field `dimensions`."
        );
        let error = read("dimensions = 0").expect_err("no numbers");
        assert_eq!(error, "[embedding]: dimensions must be from 1 to 4096.");
    }

    #[cfg(feature = "rag")]
    #[test]
    fn reads_the_model_for_scans() {
        let read = |setting: &str| {
            let text = format!(
                "[scans]\nmodel = \"local/reader\"\n{setting}\n[[connection]]\nid = \"local\"\n\
                 preset = \"ollama\""
            );
            parse(&text, &Env::from([]), PrivateNetwork::Admins).map_err(|error| error.0)
        };
        assert!(read("").expect("valid").scans.is_some());
        let all = "prompt = \"OCR:\"\nmax_pages = 5\npage_price = 0.01";
        assert!(read(all).expect("valid").scans.is_some());
        let error = read("page_price = -1").expect_err("no price");
        assert!(error.starts_with("[scans]: page_price"), "{error}");
        assert!(connections("").is_ok(), "off without the setting");
    }

    #[test]
    fn an_empty_file_has_no_connection() {
        assert!(connections("").expect("valid").is_empty());
    }

    #[test]
    fn secrets_come_from_files_too() {
        let path = std::env::temp_dir().join(format!("copilot-key-{}", std::process::id()));
        std::fs::write(&path, "sk-from-file\n").expect("written");
        let text = |path: &Path| {
            format!(
                "[[connection]]\nid = \"o\"\npreset = \"openai\"\napi_key = {{ file = {:?} }}",
                path.display().to_string()
            )
        };
        let found = connections(&text(&path)).expect("valid");
        let key = found.all()[0].target().api_key.expect("a key");
        assert_eq!(key.expose(), b"sk-from-file");
        std::fs::write(&path, "\n").expect("written");
        assert!(error(&text(&path)).contains("which is empty"));
        std::fs::remove_file(&path).expect("removed");
        assert!(error(&text(&path)).contains("Cannot read"));
    }

    #[test]
    fn a_missing_variable_is_named() {
        for name in ["OTHER_KEY", "BLANK"] {
            let text = format!(
                "[[connection]]\nid = \"o\"\npreset = \"openai\"\napi_key = {{ env = \"{name}\" }}"
            );
            assert_eq!(
                error(&text),
                format!("Connection \"o\": api_key needs the environment variable {name}.")
            );
        }
    }

    #[test]
    fn errors_say_where_and_never_repeat_a_value() {
        let connection = "[[connection]]\nid = \"o\"\n";
        for (rest, expected) in [
            (
                "preset = \"openai\"\napikey = \"sk-1\"",
                "Line 4: unknown field `apikey`",
            ),
            ("api_key = \"sk-1\"", "missing field `preset`"),
            (
                "preset = \"sk-1\"",
                "Connection \"o\": preset must be one of openai,",
            ),
            ("preset = \"openai\"\napi = \"sk-1\"", "api must be one of"),
            (
                "preset = \"openai\"\nkind = \"sk-1\"",
                "kind must be one of",
            ),
            (
                "preset = \"openai\"\naccess = \"sk-1\"",
                "access must be everyone or selected",
            ),
            (
                "preset = \"openai\"\ntags = \"sk-1\"",
                "Line 4: not valid TOML, or a value",
            ),
            (
                "preset = \"openai\"\napi_key = \"sk-1",
                "Line 4: not valid TOML, or a value",
            ),
            (
                "preset = \"openai\"\napi_key = { vault = \"sk-1\" }",
                "Line 4: not valid TOML, or a value",
            ),
            (
                "preset = \"custom\"",
                "Connection \"o\": Enter the base URL",
            ),
        ] {
            let error = error(&format!("{connection}{rest}"));
            assert!(error.contains(expected), "{error}");
            assert!(!error.contains("sk-1"), "{error}");
        }
    }

    #[test]
    fn private_addresses_follow_the_network_setting() {
        let text =
            "[[connection]]\nid = \"o\"\npreset = \"custom\"\nbase_url = \"http://127.0.0.1/v1\"";
        assert!(connections(text).is_ok());
        assert!(parse(text, &Env::from([]), PrivateNetwork::None).is_err());
    }
}
