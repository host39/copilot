//! The WebAssembly module of a `wasm` plugin: an MCP server that runs on the user's devices
//! (docs/adr/014-plugins-on-your-device.md). The manifest names the exact file, the hosts it may
//! call, and its tools, so the review shows all of it before anything runs.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::domains::plugin::entities::hex;
use crate::domains::plugin::manifest::{optional, required};
use crate::ports::tool_host::RemoteTool;
use crate::shared::base_url::BaseUrl;
use crate::shared::constants::{
    NAME_MAX_CHARS, PLUGIN_HOSTS_MAX, PLUGIN_MODULE_BYTES, PLUGIN_SECRETS_MAX, PLUGIN_TOOLS_BYTES,
    PLUGIN_TOOLS_MAX,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::net::NetworkScope;
use crate::shared::text;

/// How every WebAssembly module of version 1 starts.
const MAGIC: &[u8] = b"\0asm\x01\0\0\0";
/// Longest name of a tool, as MCP recommends.
const TOOL_NAME_MAX_CHARS: usize = 128;
const SECRET_NAME_MAX_CHARS: usize = 64;

/// What a manifest says about a module.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Module {
    /// The file's SHA-256, in lowercase hex. A device runs no other file.
    pub sha256: String,
    /// The file's size in bytes.
    pub size: usize,
    /// The origins it may call, such as `https://api.example.com`.
    pub hosts: Vec<String>,
    /// What to ask the user for when the app it belongs to is self-hosted, such as "The address
    /// of your Taskies". The answer stays on the device.
    pub address: Option<String>,
    /// What else to ask the user for, such as an access token. The answers stay on the device.
    pub secrets: Vec<ModuleSecret>,
    /// Its tools, as `tools/list` returns them.
    pub tools: Vec<RemoteTool>,
}

/// A secret the module reads by its name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModuleSecret {
    pub name: String,
    /// What the user reads above the field.
    pub label: String,
    /// The module does without it, or uses it once and deletes it, such as a password.
    pub optional: bool,
}

impl Module {
    /// The module's fields of a manifest entry.
    pub(super) fn parse(entry: &Value) -> DomainResult<Self> {
        let sha256 = required(entry, "sha256", 64)?;
        if sha256.len() != 64
            || !sha256
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(DomainError::validation(
                "sha256 is the file's SHA-256 in lowercase hex.",
            ));
        }
        let size = entry["size"]
            .as_u64()
            .and_then(|size| usize::try_from(size).ok())
            .filter(|size| (MAGIC.len()..=PLUGIN_MODULE_BYTES).contains(size))
            .ok_or_else(|| {
                DomainError::validation(format!(
                    "size is the file's size in bytes, at most {PLUGIN_MODULE_BYTES}."
                ))
            })?;
        Ok(Self {
            sha256,
            size,
            hosts: hosts(&entry["hosts"])?,
            address: optional(entry, "address", NAME_MAX_CHARS)?,
            secrets: secrets(&entry["secrets"])?,
            tools: tools(&entry["tools"])?,
        })
    }

    /// The manifest's own fields, which [`Module::parse`] reads back.
    pub fn to_json(&self) -> Value {
        let tools: Vec<Value> = self
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "title": tool.title,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                    "annotations": { "readOnlyHint": tool.read_only },
                })
            })
            .collect();
        let secrets: Vec<Value> = self
            .secrets
            .iter()
            .map(|secret| {
                json!({
                    "name": secret.name,
                    "label": secret.label,
                    "optional": secret.optional,
                })
            })
            .collect();
        json!({
            "sha256": self.sha256,
            "size": self.size,
            "hosts": self.hosts,
            "address": self.address,
            "secrets": secrets,
            "tools": tools,
        })
    }

    /// The stored text of [`Module::to_json`].
    pub fn from_text(stored: &str) -> DomainResult<Self> {
        let stored = serde_json::from_str(stored)
            .map_err(|error| DomainError::internal("core.plugins.module.invalid", error))?;
        Self::parse(&stored)
    }

    /// Fails unless `file` is the module the manifest names.
    pub(super) fn check(&self, file: &[u8]) -> DomainResult<()> {
        if !file.starts_with(MAGIC) {
            return Err(DomainError::validation(
                "The plugin's file is not a WebAssembly module.",
            ));
        }
        if !self.names(file) {
            return Err(DomainError::validation(
                "The plugin's file is not the one its manifest names. Its publisher has to update sha256 and size.",
            ));
        }
        Ok(())
    }

    pub(super) fn names(&self, file: &[u8]) -> bool {
        file.len() == self.size && hex(&Sha256::digest(file)) == self.sha256
    }
}

/// Origins only: a path would promise a limit that nothing checks.
fn hosts(value: &Value) -> DomainResult<Vec<String>> {
    let entries = match value {
        Value::Null => return Ok(Vec::new()),
        value => value.as_array(),
    };
    let entries = entries
        .filter(|entries| entries.len() <= PLUGIN_HOSTS_MAX)
        .ok_or_else(|| {
            DomainError::validation(format!("hosts is a list of at most {PLUGIN_HOSTS_MAX}."))
        })?;
    let mut hosts = Vec::with_capacity(entries.len());
    for entry in entries {
        let host = entry
            .as_str()
            .and_then(|text| BaseUrl::parse(text, NetworkScope::Public).ok())
            .map(|url| url.url().origin().ascii_serialization())
            // The canonical form only, so the review shows the host as the device compares it.
            .filter(|origin| entry.as_str() == Some(origin) && !origin.contains('*'))
            .ok_or_else(|| {
                DomainError::validation(
                    "A host is a public HTTPS origin, such as https://api.example.com.",
                )
            })?;
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    Ok(hosts)
}

fn secrets(value: &Value) -> DomainResult<Vec<ModuleSecret>> {
    let entries = match value {
        Value::Null => return Ok(Vec::new()),
        value => value.as_array(),
    };
    let entries = entries
        .filter(|entries| entries.len() <= PLUGIN_SECRETS_MAX)
        .ok_or_else(|| {
            DomainError::validation(format!(
                "secrets is a list of at most {PLUGIN_SECRETS_MAX}."
            ))
        })?;
    let mut secrets: Vec<ModuleSecret> = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = required(entry, "name", SECRET_NAME_MAX_CHARS)?;
        if !name
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
        {
            return Err(DomainError::validation(
                "The name of a secret has lowercase letters, digits, - and _ only.",
            ));
        }
        if secrets.iter().any(|other| other.name == name) {
            return Err(DomainError::validation(format!(
                "Two secrets have the name {name}."
            )));
        }
        let label = required(entry, "label", NAME_MAX_CHARS)?;
        let optional = match &entry["optional"] {
            Value::Null => false,
            Value::Bool(optional) => *optional,
            _ => {
                return Err(DomainError::validation(
                    "optional of a secret is true or false.",
                ));
            }
        };
        secrets.push(ModuleSecret {
            name,
            label,
            optional,
        });
    }
    Ok(secrets)
}

fn tools(value: &Value) -> DomainResult<Vec<RemoteTool>> {
    let entries = value
        .as_array()
        .filter(|entries| (1..=PLUGIN_TOOLS_MAX).contains(&entries.len()))
        .ok_or_else(|| {
            DomainError::validation(format!("tools is a list of 1 to {PLUGIN_TOOLS_MAX} tools."))
        })?;
    let shown = value.to_string();
    if shown.len() > PLUGIN_TOOLS_BYTES {
        return Err(DomainError::validation(format!(
            "The tools take more than {} KB.",
            PLUGIN_TOOLS_BYTES / 1_024
        )));
    }
    // Refused and not removed: the module lists its tools with the same text.
    if text::visible(&shown) != shown {
        return Err(DomainError::validation(
            "A tool has characters that do not show.",
        ));
    }
    let mut tools: Vec<RemoteTool> = Vec::with_capacity(entries.len());
    for entry in entries {
        let tool = tool(entry)?;
        if tools.iter().any(|other| other.name == tool.name) {
            return Err(DomainError::validation(format!(
                "Two tools have the name {}.",
                tool.name
            )));
        }
        tools.push(tool);
    }
    Ok(tools)
}

fn tool(entry: &Value) -> DomainResult<RemoteTool> {
    let description = entry["description"].as_str().map(str::trim);
    let description = description
        .filter(|description| !description.is_empty())
        .ok_or_else(|| DomainError::validation("Every tool has a description."))?;
    if !entry["inputSchema"].is_object() {
        return Err(DomainError::validation(
            "Every tool has an inputSchema, a JSON Schema object.",
        ));
    }
    Ok(RemoteTool {
        name: required(entry, "name", TOOL_NAME_MAX_CHARS)?,
        title: optional(entry, "title", NAME_MAX_CHARS)?,
        description: description.to_owned(),
        input_schema: entry["inputSchema"].clone(),
        read_only: entry["annotations"]["readOnlyHint"].as_bool() == Some(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(file: &[u8]) -> Value {
        json!({
            "sha256": hex(&Sha256::digest(file)),
            "size": file.len(),
            "hosts": ["https://api.example.com", "https://api.example.com"],
            "address": "The address of your app",
            "secrets": [
                { "name": "token", "label": "Access Token" },
                { "name": "code", "label": "Code", "optional": true },
            ],
            "tools": [{
                "name": "find",
                "description": "Finds a task.\nSay which one.",
                "inputSchema": { "type": "object" },
                "annotations": { "readOnlyHint": true },
            }],
        })
    }

    #[test]
    fn a_module_survives_storage_and_names_one_file() {
        let file = [MAGIC, b"code"].concat();
        let module = Module::parse(&entry(&file)).unwrap();
        assert_eq!(module.hosts, ["https://api.example.com"]);
        assert!(module.tools[0].read_only);
        assert!(!module.secrets[0].optional && module.secrets[1].optional);
        let stored = module.to_json().to_string();
        assert_eq!(Module::from_text(&stored).unwrap(), module);

        module.check(&file).unwrap();
        assert!(module.check(&[MAGIC, b"c0de"].concat()).is_err());
        assert!(module.check(b"<html>").is_err());
    }

    #[test]
    fn a_module_says_exactly_what_it_may_do() {
        let file = [MAGIC, b"code"].concat();
        let refused = [
            ("sha256", json!("ABC")),
            ("sha256", json!("A".repeat(64))),
            ("size", json!(PLUGIN_MODULE_BYTES + 1)),
            ("size", json!(-1)),
            ("hosts", json!("https://api.example.com")),
            ("hosts", json!(["http://api.example.com"])),
            ("hosts", json!(["https://api.example.com/v1"])),
            ("hosts", json!(["https://*.example.com"])),
            ("hosts", json!(["https://192.168.1.4"])),
            (
                "hosts",
                json!(vec!["https://example.com"; PLUGIN_HOSTS_MAX + 1]),
            ),
            ("secrets", json!("token")),
            ("secrets", json!([{ "name": "token" }])),
            ("secrets", json!([{ "name": "To ken", "label": "Token" }])),
            (
                "secrets",
                json!([{ "name": "token", "label": "Token", "optional": "yes" }]),
            ),
            (
                "secrets",
                json!(vec![json!({ "name": "token", "label": "Token" }); 2]),
            ),
            (
                "secrets",
                (0..=PLUGIN_SECRETS_MAX)
                    .map(|index| json!({ "name": index.to_string(), "label": "Token" }))
                    .collect(),
            ),
            ("tools", json!([])),
            ("tools", json!([{ "name": "find", "description": "Finds" }])),
            ("tools", json!([{ "name": "find", "inputSchema": {} }])),
            (
                "tools",
                json!([{ "name": "find", "description": "Finds\u{200B}", "inputSchema": {} }]),
            ),
            (
                "tools",
                json!([{ "name": "find", "description": "Finds", "inputSchema": { "title": "\u{202E}" } }]),
            ),
            (
                "tools",
                json!([
                    { "name": "find", "description": "Finds", "inputSchema": {} },
                    { "name": "find", "description": "Finds", "inputSchema": {} },
                ]),
            ),
        ];
        for (field, value) in refused {
            let mut entry = entry(&file);
            entry[field] = value;
            assert!(Module::parse(&entry).is_err(), "{field}: {}", entry[field]);
        }
    }
}
