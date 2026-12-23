//! Sources of plugins, and installed plugins.

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use crate::domains::plugin::module::Module;
use crate::shared::ids::{PluginId, PluginSourceId, ToolServerId, UserId};
use crate::shared::text::text_enum;

/// What a plugin becomes in Copilot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PluginKind {
    /// Instructions for a kind of task, which the model reads when the task comes up.
    Skill,
    /// Instructions that always apply.
    Rule,
    /// Steps the model follows in order when the user wants that result.
    Workflow,
    /// A remote tool server.
    Mcp,
    /// A tool server that runs on the user's devices.
    Wasm,
}

text_enum!(PluginKind {
    Skill => "skill",
    Rule => "rule",
    Workflow => "workflow",
    Mcp => "mcp",
    Wasm => "wasm",
});

impl PluginKind {
    /// Whether it becomes a tool server, with the switches of one.
    pub fn has_tools(self) -> bool {
        matches!(self, Self::Mcp | Self::Wasm)
    }
}

/// What the user's link points to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SourceKind {
    /// A JSON file that lists repositories.
    Marketplace,
    /// One repository, with `copilot-plugins.json` at its root.
    Repository,
}

text_enum!(SourceKind {
    Marketplace => "marketplace",
    Repository => "repository",
});

/// Where a repository's files are: a GitHub repository, or an HTTPS folder of any host.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Repository {
    pub url: String,
    /// A branch, tag, or commit of a GitHub repository; its default branch without one.
    pub revision: Option<String>,
}

/// One plugin as its repository describes it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Listed {
    /// Names the plugin within its repository.
    pub key: String,
    pub kind: PluginKind,
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    /// The path of its file in the repository, or the URL of an MCP server.
    pub location: String,
    /// What a `Wasm` plugin runs, and what it may do. `None` in the catalogs of a source.
    pub module: Option<Module>,
}

/// The plugins of one repository, and what is wrong with the rest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Catalog {
    pub repository: Repository,
    pub name: String,
    pub plugins: Vec<Listed>,
    pub errors: Vec<String>,
}

/// A marketplace or repository the user added, with what its last refresh found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginSource {
    pub id: PluginSourceId,
    pub user_id: UserId,
    pub kind: SourceKind,
    /// The link, and the revision of a repository.
    pub repository: Repository,
    pub name: String,
    pub catalogs: Vec<Catalog>,
    /// What was wrong with the link's own file at the last refresh. When it could not be read,
    /// the catalogs are the earlier ones.
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// An installed plugin: a copy of what the user reviewed, which only an update they review
/// again replaces.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plugin {
    pub id: PluginId,
    pub user_id: UserId,
    pub repository: Repository,
    pub listed: Listed,
    /// The text a model reads, or the URL of the MCP server. Empty for a `Wasm` plugin, which
    /// `listed.module` describes.
    pub content: String,
    /// The tool server made from an `Mcp` or a `Wasm` plugin.
    pub tool_server_id: Option<ToolServerId>,
    /// Whether it applies where a project does not choose.
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Names exactly what the user saw: everything a model reads of the plugin, its version, and the
/// module it runs.
pub fn digest(listed: &Listed, content: &str) -> String {
    let mut hash = Sha256::new();
    let version = listed.version.as_deref().unwrap_or_default();
    let module = listed.module.as_ref().map(Module::to_json);
    let module = module.map(|module| module.to_string()).unwrap_or_default();
    for part in [
        listed.kind.as_str(),
        &listed.name,
        &listed.description,
        version,
        content,
        &module,
    ] {
        // The length keeps two parts from passing for two others.
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hex(&hash.finalize())
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Plugin {
    pub fn digest(&self) -> String {
        digest(&self.listed, &self.content)
    }
}
