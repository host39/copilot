//! The two JSON files (docs/schemas): the marketplace file, which lists repositories, and
//! `copilot-plugins.json` at the root of each repository, which lists its plugins. Unknown
//! fields are ignored. One bad entry is reported and leaves the others usable.

use serde_json::{Value, json};
use url::Url;

use crate::domains::plugin::entities::{Catalog, Listed, PluginKind, Repository};
use crate::domains::plugin::module::Module;
use crate::shared::base_url::BaseUrl;
use crate::shared::constants::{
    NAME_MAX_CHARS, PLUGIN_DESCRIPTION_MAX_CHARS, PLUGIN_REPOSITORIES_MAX, PLUGINS_PER_REPOSITORY,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::net::NetworkScope;
use crate::shared::text;

pub const MANIFEST: &str = "copilot-plugins.json";
const SCHEMA_VERSION: u64 = 1;
const KEY_MAX_CHARS: usize = 64;
const PATH_MAX_CHARS: usize = 200;
const REVISION_MAX_CHARS: usize = 100;

/// A marketplace file: its name, its repositories (with the name it gives them), and the
/// entries that cannot be used.
pub struct Marketplace {
    pub name: Option<String>,
    pub repositories: Vec<(Repository, Option<String>)>,
    pub errors: Vec<String>,
}

pub fn marketplace(file: &str) -> DomainResult<Marketplace> {
    let file = document(file)?;
    let entries = list(&file, "repositories", PLUGIN_REPOSITORIES_MAX)?;
    let mut found = Marketplace {
        name: optional(&file, "name", NAME_MAX_CHARS)?,
        repositories: Vec::new(),
        errors: Vec::new(),
    };
    for (index, entry) in entries.iter().enumerate() {
        match repository_entry(entry) {
            Ok(entry)
                if found
                    .repositories
                    .iter()
                    .any(|(other, _)| *other == entry.0) => {}
            Ok(entry) => found.repositories.push(entry),
            Err(error) => found
                .errors
                .push(format!("Repository {}: {error}", index + 1)),
        }
    }
    Ok(found)
}

fn repository_entry(entry: &Value) -> DomainResult<(Repository, Option<String>)> {
    let repository = Repository {
        url: required(entry, "url", usize::MAX)?,
        revision: optional(entry, "ref", REVISION_MAX_CHARS)?,
    };
    // The scope is checked where the repository is read.
    repository.folder(NetworkScope::Private)?;
    Ok((repository, optional(entry, "name", NAME_MAX_CHARS)?))
}

/// A repository's plugins, named by `name` when the marketplace gives one.
pub fn catalog(repository: Repository, name: Option<String>, file: &str) -> DomainResult<Catalog> {
    let file = document(file)?;
    let entries = list(&file, "plugins", PLUGINS_PER_REPOSITORY)?;
    let mut catalog = Catalog {
        name: match name {
            Some(name) => name,
            None => optional(&file, "name", NAME_MAX_CHARS)?.unwrap_or_else(|| repository.title()),
        },
        repository,
        plugins: Vec::new(),
        errors: Vec::new(),
    };
    for (index, entry) in entries.iter().enumerate() {
        match offered(entry) {
            Ok(plugin) if catalog.plugins.iter().any(|other| other.key == plugin.key) => {
                catalog
                    .errors
                    .push(format!("Two plugins have the id {}.", plugin.key));
            }
            Ok(plugin) => catalog.plugins.push(plugin),
            Err(error) => catalog
                .errors
                .push(format!("Plugin {}: {error}", index + 1)),
        }
    }
    Ok(catalog)
}

/// A plugin with its module, which a stored catalog leaves out ([`Catalog::to_json`]).
fn offered(entry: &Value) -> DomainResult<Listed> {
    let mut plugin = listed(entry)?;
    if plugin.kind == PluginKind::Wasm {
        plugin.module = Some(Module::parse(entry)?);
    }
    Ok(plugin)
}

fn listed(entry: &Value) -> DomainResult<Listed> {
    let key = required(entry, "id", KEY_MAX_CHARS)?;
    if !key
        .chars()
        .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '-')
    {
        return Err(DomainError::validation(
            "An id has only lowercase letters, digits, and hyphens.",
        ));
    }
    let kind = required(entry, "type", KEY_MAX_CHARS)?;
    let kind = kind
        .parse::<PluginKind>()
        .map_err(|_| DomainError::validation(format!("Copilot does not know the type {kind}.")))?;
    let location = if kind == PluginKind::Mcp {
        let url = required(entry, "url", usize::MAX)?;
        BaseUrl::parse(&url, NetworkScope::Private)?
            .as_str()
            .to_owned()
    } else {
        path(&required(entry, "path", PATH_MAX_CHARS)?)?
    };
    Ok(Listed {
        key,
        kind,
        name: required(entry, "name", NAME_MAX_CHARS)?,
        description: required(entry, "description", PLUGIN_DESCRIPTION_MAX_CHARS)?,
        version: optional(entry, "version", KEY_MAX_CHARS)?,
        location,
        module: None,
    })
}

/// A file below the repository's root. Plain segments only, so it cannot leave the folder or
/// add a query.
fn path(value: &str) -> DomainResult<String> {
    let value = value.strip_prefix("./").unwrap_or(value);
    let plain = |segment: &str| {
        !segment.is_empty()
            && !segment.starts_with('.')
            && segment
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || matches!(char, '-' | '_' | '.'))
    };
    if value.split('/').all(plain) {
        Ok(value.to_owned())
    } else {
        Err(DomainError::validation(
            "A path names a file in the repository, such as skills/notes/SKILL.md.",
        ))
    }
}

impl Repository {
    /// What to call it without a name of its own.
    fn title(&self) -> String {
        let short = self.url.trim_end_matches('/');
        let short = short.split_once("://").map_or(short, |(_, rest)| rest);
        short.chars().take(NAME_MAX_CHARS).collect()
    }

    /// The folder its files are read from, for a connection with `scope`.
    pub fn folder(&self, scope: NetworkScope) -> DomainResult<BaseUrl> {
        let url = BaseUrl::parse(&self.url, scope).map_err(|error| error.with_field("url"))?;
        let segments: Vec<&str> = url.url().path_segments().into_iter().flatten().collect();
        let segments: Vec<&str> = segments
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if url.url().host_str() != Some("github.com") {
            return match self.revision {
                None => Ok(url),
                Some(_) => Err(DomainError::validation(
                    "Only a GitHub repository has a revision. Put it in the folder's link instead.",
                )
                .with_field("ref")),
            };
        }
        let [owner, name] = segments[..] else {
            return Err(DomainError::validation(
                "Use the repository's link, such as https://github.com/owner/name.",
            )
            .with_field("url"));
        };
        let revision = self.revision.as_deref().unwrap_or("HEAD");
        let name = name.strip_suffix(".git").unwrap_or(name);
        let raw = format!("https://raw.githubusercontent.com/{owner}/{name}");
        path(revision).map_err(|_| {
            DomainError::validation("Enter a branch, tag, or commit.").with_field("ref")
        })?;
        BaseUrl::parse(&format!("{raw}/{revision}"), scope)
    }

    /// The URL of `path` in the repository.
    pub fn file(&self, path: &str, scope: NetworkScope) -> DomainResult<Url> {
        let folder = self.folder(scope)?;
        Url::parse(&format!("{}/{path}", folder.as_str()))
            .map_err(|error| DomainError::internal("core.plugins.file.invalid", error))
    }
}

impl Catalog {
    /// Without the modules, whose tools could make a marketplace large. The review reads them.
    pub(super) fn trim(&mut self) {
        for plugin in &mut self.plugins {
            plugin.module = None;
        }
    }

    /// The stored form of a trimmed catalog: the manifest's own fields, with where it came from.
    pub fn to_json(&self) -> Value {
        let plugins: Vec<Value> = self
            .plugins
            .iter()
            .map(|plugin| {
                let place = match plugin.kind {
                    PluginKind::Mcp => "url",
                    _ => "path",
                };
                json!({
                    "id": plugin.key,
                    "type": plugin.kind.as_str(),
                    "name": plugin.name,
                    "description": plugin.description,
                    "version": plugin.version,
                    place: plugin.location,
                })
            })
            .collect();
        json!({
            "url": self.repository.url,
            "ref": self.repository.revision,
            "name": self.name,
            "plugins": plugins,
            "errors": self.errors,
        })
    }

    pub fn from_json(stored: &Value) -> DomainResult<Self> {
        let (repository, name) = repository_entry(stored)?;
        let plugins = stored["plugins"].as_array().into_iter().flatten();
        let errors = stored["errors"].as_array().into_iter().flatten();
        Ok(Self {
            name: name.unwrap_or_else(|| repository.title()),
            repository,
            plugins: plugins.map(listed).collect::<DomainResult<_>>()?,
            errors: errors
                .filter_map(|error| error.as_str().map(str::to_owned))
                .collect(),
        })
    }
}

fn document(file: &str) -> DomainResult<Value> {
    let value: Value = serde_json::from_str(file).map_err(|_| {
        DomainError::validation("The file is not JSON. Use the link to the file itself.")
    })?;
    match value["schemaVersion"].as_u64() {
        Some(SCHEMA_VERSION) => Ok(value),
        Some(version) => Err(DomainError::validation(format!(
            "The file has schema version {version}, and Copilot reads version {SCHEMA_VERSION}."
        ))),
        None => Err(DomainError::validation("The file has no schemaVersion.")),
    }
}

fn list<'a>(file: &'a Value, name: &str, max: usize) -> DomainResult<&'a [Value]> {
    let entries = file[name]
        .as_array()
        .ok_or_else(|| DomainError::validation(format!("The file has no list of {name}.")))?;
    if entries.len() > max {
        return Err(DomainError::validation(format!(
            "The file lists more than {max} {name}."
        )));
    }
    Ok(entries)
}

/// One line without invisible characters, which would hide text from the review.
pub(super) fn required(entry: &Value, name: &str, max: usize) -> DomainResult<String> {
    let value = entry[name]
        .as_str()
        .ok_or_else(|| DomainError::validation(format!("{name} is missing.")))?;
    text::name(&text::visible(value), name, name, max)
}

pub(super) fn optional(entry: &Value, name: &str, max: usize) -> DomainResult<Option<String>> {
    match &entry[name] {
        Value::Null => Ok(None),
        _ => required(entry, name, max).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn github(url: &str, revision: Option<&str>) -> Repository {
        Repository {
            url: url.to_owned(),
            revision: revision.map(str::to_owned),
        }
    }

    #[test]
    fn a_repository_is_read_from_its_raw_files() {
        let file = |repository: Repository| {
            repository
                .file("skills/a/SKILL.md", NetworkScope::Public)
                .map(String::from)
        };
        let raw = "https://raw.githubusercontent.com/acme/tools";
        assert_eq!(
            file(github("https://github.com/acme/tools.git", None)).unwrap(),
            format!("{raw}/HEAD/skills/a/SKILL.md")
        );
        assert_eq!(
            file(github("https://github.com/acme/tools/", Some("release/v2"))).unwrap(),
            format!("{raw}/release/v2/skills/a/SKILL.md")
        );
        assert_eq!(
            file(github("https://gitlab.com/acme/tools/-/raw/main/", None)).unwrap(),
            "https://gitlab.com/acme/tools/-/raw/main/skills/a/SKILL.md"
        );
        for refused in [
            github("https://github.com/acme", None),
            github("https://github.com/acme/tools/tree/main", None),
            github("https://github.com/acme/tools", Some("../other")),
            github("https://example.com/tools", Some("main")),
            github("http://192.168.1.4/tools", None),
        ] {
            assert!(file(refused.clone()).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn a_marketplace_lists_repositories_and_reports_bad_ones() {
        let file = json!({
            "schemaVersion": 1,
            "name": "Home",
            "later": true,
            "repositories": [
                { "url": "https://github.com/acme/tools", "ref": "v1", "name": "Acme" },
                { "url": "https://github.com/acme/tools", "ref": "v1" },
                { "url": "ftp://example.com" },
                {},
            ],
        });
        let found = marketplace(&file.to_string()).unwrap();
        assert_eq!(found.name.as_deref(), Some("Home"));
        assert_eq!(
            found.repositories,
            [(
                github("https://github.com/acme/tools", Some("v1")),
                Some("Acme".to_owned())
            )]
        );
        assert_eq!(found.errors.len(), 2, "{:?}", found.errors);
        assert!(found.errors[0].starts_with("Repository 3: "));

        for refused in ["<html>", "{}", r#"{"schemaVersion":2,"repositories":[]}"#] {
            assert!(marketplace(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_catalog_keeps_the_good_plugins_and_survives_storage() {
        let skill = json!({
            "id": "notes", "type": "skill", "name": "No\u{202E}tes", "description": "Takes notes",
            "path": "./skills/notes/SKILL.md",
        });
        let with = |field: &str, value: Value| {
            let mut changed = skill.clone();
            changed["id"] = json!(format!("bad-{field}"));
            changed[field] = value;
            changed
        };
        let server = json!({
            "id": "home", "type": "mcp", "name": "Home", "description": "Lights",
            "url": "https://mcp.example.com/mcp/", "version": "1.2.0",
        });
        let bad = [
            skill.clone(),
            with("id", json!("Not An Id")),
            with("type", json!("hook")),
            with("description", json!("two\nlines and more".repeat(100))),
            with("path", json!("../../etc/passwd")),
            with("path", json!("skills/%2e%2e/x")),
            with("path", json!("notes.md?token=1")),
            with("path", json!("/notes.md")),
            // A module without what the review has to show.
            with("type", json!("wasm")),
        ];
        let module = json!({
            "id": "tasks", "type": "wasm", "name": "Tasks", "description": "Reads tasks",
            "path": "tasks.wasm", "sha256": "0".repeat(64), "size": 100,
            "hosts": ["https://api.example.com"],
            "tools": [{ "name": "find", "description": "Finds", "inputSchema": {} }],
        });
        let mut plugins = vec![skill.clone(), server, module];
        plugins.extend(bad.iter().cloned());
        let file = json!({ "schemaVersion": 1, "plugins": plugins });
        let repository = github("https://github.com/acme/tools", None);
        let mut catalog = catalog(repository, None, &file.to_string()).unwrap();
        assert_eq!(catalog.name, "github.com/acme/tools");
        assert_eq!(catalog.errors.len(), bad.len(), "{:?}", catalog.errors);
        let [notes, home, tasks] = &catalog.plugins[..] else {
            panic!("{:?}", catalog.plugins);
        };
        assert_eq!(
            (notes.name.as_str(), notes.kind),
            ("Notes", PluginKind::Skill)
        );
        assert_eq!(notes.location, "skills/notes/SKILL.md");
        assert_eq!(home.location, "https://mcp.example.com/mcp");
        assert_eq!(home.version.as_deref(), Some("1.2.0"));
        assert_eq!(tasks.module.as_ref().map(|module| module.size), Some(100));
        catalog.trim();
        assert_eq!(Catalog::from_json(&catalog.to_json()).unwrap(), catalog);
    }
}
