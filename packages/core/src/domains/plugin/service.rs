//! Plugin use cases: sources, the review, installing exactly what was reviewed, and updates.

use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::stream;

use crate::domains::persona::PersonaService;
use crate::domains::plugin::entities::{
    Catalog, Listed, Plugin, PluginKind, PluginSource, Repository, SourceKind, digest,
};
use crate::domains::plugin::manifest::{self, MANIFEST};
use crate::domains::plugin::module::Module;
use crate::domains::plugin::ports::{PersonaPlugin, PluginFetcher, PluginRepository};
use crate::domains::tool::{ApprovalMode, NewToolServer, ToolService};
use crate::ports::clock::Clock;
use crate::shared::actor::Actor;
use crate::shared::base_url::BaseUrl;
use crate::shared::constants::{
    NAME_MAX_CHARS, PLUGIN_FILE_BYTES, PLUGIN_MANIFEST_BYTES, PLUGIN_MODULE_BYTES,
    PLUGIN_MODULES_MAX, PLUGIN_RULE_MAX_CHARS, PLUGIN_RULES_MAX, PLUGIN_SOURCES_MAX,
    PLUGIN_TEXT_MAX_CHARS, PLUGINS_MAX, PLUGINS_PER_MARKETPLACE,
};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{PersonaId, PluginId, PluginSourceId, ToolServerId};
use crate::shared::net::{NetworkScope, PrivateNetwork};
use crate::shared::text;

/// Code of a plugin that is no longer what the user reviewed.
pub const PLUGIN_CHANGED: &str = "PLUGIN_CHANGED";
const PLUGIN_LIMIT: &str = "PLUGIN_LIMIT";
const PLUGIN_INSTALLED: &str = "PLUGIN_INSTALLED";
/// Repositories of one marketplace that are read at the same time.
const PARALLEL_READS: usize = 8;

/// Input of [`PluginService::add_source`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewSource {
    pub kind: SourceKind,
    pub repository: Repository,
    /// `None` takes the name in the file.
    pub name: Option<String>,
}

/// One plugin of a source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginChoice {
    pub source: PluginSourceId,
    pub repository: Repository,
    pub key: String,
}

/// What the user approves: everything of the plugin that reaches a model, and what it runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginReview {
    pub repository: Repository,
    pub listed: Listed,
    /// The full text, or the URL of the MCP server. Empty for a `Wasm` plugin.
    pub content: String,
    /// Names all of this; installing or updating needs it back.
    pub digest: String,
}

/// What a repository has now.
struct Fetched {
    review: PluginReview,
    /// The file of a `Wasm` plugin.
    module: Option<Vec<u8>>,
}

/// What a link leads to.
struct Found {
    name: String,
    catalogs: Vec<Catalog>,
    /// The marketplace's entries that cannot be used.
    error: Option<String>,
}

/// The caller's plugin sources and installed plugins.
#[derive(Clone)]
pub struct PluginService {
    store: Arc<dyn PluginRepository>,
    fetcher: Arc<dyn PluginFetcher>,
    personas: PersonaService,
    tools: ToolService,
    clock: Arc<dyn Clock>,
    network: PrivateNetwork,
}

impl PluginService {
    pub fn new(
        store: Arc<dyn PluginRepository>,
        fetcher: Arc<dyn PluginFetcher>,
        personas: PersonaService,
        tools: ToolService,
        clock: Arc<dyn Clock>,
        network: PrivateNetwork,
    ) -> Self {
        Self {
            store,
            fetcher,
            personas,
            tools,
            clock,
            network,
        }
    }

    pub async fn sources(&self, actor: &Actor) -> DomainResult<Vec<PluginSource>> {
        self.store.sources(actor.user_id).await
    }

    /// Adds a link once its file can be read.
    pub async fn add_source(&self, actor: &Actor, input: NewSource) -> DomainResult<PluginSource> {
        let sources = self.sources(actor).await?;
        if sources.len() >= PLUGIN_SOURCES_MAX {
            return Err(DomainError::business_rule(
                format!("You have {PLUGIN_SOURCES_MAX} sources. Remove one first."),
                PLUGIN_LIMIT,
            ));
        }
        if input.kind == SourceKind::Marketplace && input.repository.revision.is_some() {
            return Err(
                DomainError::validation("Only a repository has a revision.").with_field("ref")
            );
        }
        let same = |source: &PluginSource| {
            source.kind == input.kind && source.repository == input.repository
        };
        if sources.iter().any(same) {
            return Err(DomainError::validation("You already added this link.").with_field("url"));
        }
        let given = input.name.as_deref().map(source_name).transpose()?;
        let found = self.read(actor, input.kind, &input.repository).await?;
        let now = self.clock.now();
        let source = PluginSource {
            id: PluginSourceId::generate(),
            user_id: actor.user_id,
            kind: input.kind,
            repository: input.repository,
            name: given.unwrap_or(found.name),
            catalogs: found.catalogs,
            error: found.error,
            created_at: now,
            updated_at: now,
        };
        self.store.save_source(&source).await?;
        Ok(source)
    }

    pub async fn rename_source(
        &self,
        actor: &Actor,
        id: PluginSourceId,
        name: &str,
    ) -> DomainResult<PluginSource> {
        let mut source = self.source(actor, id).await?;
        source.name = source_name(name)?;
        self.store.save_source(&source).await?;
        Ok(source)
    }

    /// Reads the link again. When it fails, the source keeps its plugins and says why.
    pub async fn refresh_source(
        &self,
        actor: &Actor,
        id: PluginSourceId,
    ) -> DomainResult<PluginSource> {
        let mut source = self.source(actor, id).await?;
        match self.read(actor, source.kind, &source.repository).await {
            Ok(found) => {
                source.catalogs = found.catalogs;
                source.error = found.error;
            }
            Err(error @ DomainError::Internal { .. }) => return Err(error),
            Err(error) => source.error = Some(error.to_string()),
        }
        source.updated_at = self.clock.now();
        self.store.save_source(&source).await?;
        Ok(source)
    }

    /// Its installed plugins stay.
    pub async fn delete_source(&self, actor: &Actor, id: PluginSourceId) -> DomainResult<()> {
        if self.store.delete_source(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(DomainError::not_found("PluginSource", id.to_string()))
        }
    }

    /// What installing the plugin would add, read now.
    pub async fn review(&self, actor: &Actor, choice: &PluginChoice) -> DomainResult<PluginReview> {
        Ok(self.fetch_choice(actor, choice).await?.review)
    }

    async fn fetch_choice(&self, actor: &Actor, choice: &PluginChoice) -> DomainResult<Fetched> {
        let source = self.source(actor, choice.source).await?;
        // Only a repository the source lists, so this reads no address the user did not add.
        let known = |catalog: &&Catalog| catalog.repository == choice.repository;
        let catalog = source.catalogs.iter().find(known).ok_or_else(|| {
            DomainError::not_found("PluginRepository", choice.repository.url.clone())
        })?;
        let scope = self.scope_of(actor, source.kind, &source.repository);
        self.fetch(actor, scope, &catalog.repository, &choice.key)
            .await
    }

    /// Installs what `digest` names, and nothing else: a source that changed since the review
    /// fails with [`PLUGIN_CHANGED`].
    pub async fn install(
        &self,
        actor: &Actor,
        choice: &PluginChoice,
        digest: &str,
    ) -> DomainResult<Plugin> {
        let fetched = self.fetch_choice(actor, choice).await?;
        let review = reviewed(fetched.review, digest)?;
        let installed = self.list(actor).await?;
        let same = |plugin: &Plugin| {
            plugin.repository == review.repository && plugin.listed.key == review.listed.key
        };
        if installed.iter().any(same) {
            return Err(DomainError::business_rule(
                "This plugin is already installed.",
                PLUGIN_INSTALLED,
            ));
        }
        room(&installed, review.listed.kind)?;
        let now = self.clock.now();
        let mut plugin = Plugin {
            id: PluginId::generate(),
            user_id: actor.user_id,
            repository: review.repository,
            listed: review.listed,
            content: review.content,
            tool_server_id: None,
            enabled: true,
            created_at: now,
            updated_at: now,
        };
        plugin.tool_server_id = self.add_server(actor, &plugin).await?;
        if let Err(error) = self.save(&plugin, fetched.module).await {
            if let Some(server) = plugin.tool_server_id {
                self.tools.delete(actor, server).await?;
            }
            return Err(error);
        }
        Ok(plugin)
    }

    /// The tool server of a plugin that has tools.
    async fn add_server(
        &self,
        actor: &Actor,
        plugin: &Plugin,
    ) -> DomainResult<Option<ToolServerId>> {
        let name = plugin.listed.name.clone();
        let server = match (plugin.listed.kind, &plugin.listed.module) {
            (PluginKind::Mcp, _) => {
                let server = NewToolServer {
                    name,
                    url: plugin.content.clone(),
                    approval: ApprovalMode::Ask,
                    ..NewToolServer::default()
                };
                self.tools.create(actor, server).await?
            }
            (_, Some(module)) => {
                let tools = module.tools.clone();
                self.tools.create_plugin(actor, &name, tools).await?
            }
            _ => return Ok(None),
        };
        Ok(Some(server.id()))
    }

    async fn save(&self, plugin: &Plugin, module: Option<Vec<u8>>) -> DomainResult<()> {
        self.store.save_plugin(plugin).await?;
        if let Some(file) = module {
            let (user, id) = (plugin.user_id, plugin.id);
            self.store.save_module(user, id, &file).await?;
        }
        Ok(())
    }

    /// The file of a `Wasm` plugin, for a device that runs it: always the one the user reviewed.
    /// It is read from the repository again when the stored one is missing.
    pub async fn module(&self, actor: &Actor, id: PluginId) -> DomainResult<Vec<u8>> {
        let plugin = self.get(actor, id).await?;
        let Some(module) = &plugin.listed.module else {
            return Err(DomainError::validation("This plugin has no module."));
        };
        let stored = self.store.module(actor.user_id, id).await?;
        if let Some(file) = stored.filter(|file| module.names(file)) {
            return Ok(file);
        }
        let scope = self.update_scope(actor, &plugin.repository).await?;
        let file = self.module_file(scope, &plugin.repository, &plugin.listed.location, module);
        let file = file.await?;
        self.store.save_module(actor.user_id, id, &file).await?;
        Ok(file)
    }

    async fn module_file(
        &self,
        scope: NetworkScope,
        repository: &Repository,
        path: &str,
        module: &Module,
    ) -> DomainResult<Vec<u8>> {
        let url = repository.file(path, scope)?;
        let file = self.fetcher.get(&url, scope, PLUGIN_MODULE_BYTES).await?;
        module.check(&file)?;
        Ok(file)
    }

    pub async fn list(&self, actor: &Actor) -> DomainResult<Vec<Plugin>> {
        let plugins = self.store.plugins(actor.user_id, None).await?;
        Ok(plugins.into_iter().map(|entry| entry.plugin).collect())
    }

    pub async fn get(&self, actor: &Actor, id: PluginId) -> DomainResult<Plugin> {
        self.list(actor)
            .await?
            .into_iter()
            .find(|plugin| plugin.id == id)
            .ok_or_else(|| DomainError::not_found("Plugin", id.to_string()))
    }

    /// Turns a plugin on or off wherever a persona does not choose.
    pub async fn set_enabled(
        &self,
        actor: &Actor,
        id: PluginId,
        enabled: bool,
    ) -> DomainResult<Plugin> {
        let mut plugin = self.get(actor, id).await?;
        switchable(&plugin)?;
        plugin.enabled = enabled;
        plugin.updated_at = self.clock.now();
        self.store.save_plugin(&plugin).await?;
        Ok(plugin)
    }

    /// Removes the plugin, and the tool server it made.
    pub async fn uninstall(&self, actor: &Actor, id: PluginId) -> DomainResult<()> {
        let plugin = self.get(actor, id).await?;
        if let Some(server) = plugin.tool_server_id {
            match self.tools.delete(actor, server).await {
                // The plugin went with its server, or the server is an administrator's by now.
                Ok(()) | Err(DomainError::EntityNotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        self.store.delete_plugin(actor.user_id, id).await?;
        Ok(())
    }

    /// What the plugin's repository has now. Its digest is the plugin's own when nothing changed.
    pub async fn review_update(&self, actor: &Actor, id: PluginId) -> DomainResult<PluginReview> {
        let plugin = self.get(actor, id).await?;
        Ok(self.fetch_update(actor, &plugin).await?.review)
    }

    async fn fetch_update(&self, actor: &Actor, plugin: &Plugin) -> DomainResult<Fetched> {
        let scope = self.update_scope(actor, &plugin.repository).await?;
        let fetched = self
            .fetch(actor, scope, &plugin.repository, &plugin.listed.key)
            .await?;
        if fetched.review.listed.kind != plugin.listed.kind {
            return Err(DomainError::business_rule(
                "The plugin has another type now. Uninstall it and install the new one.",
                PLUGIN_CHANGED,
            ));
        }
        Ok(fetched)
    }

    /// Replaces the plugin with what `digest` names.
    pub async fn update(&self, actor: &Actor, id: PluginId, digest: &str) -> DomainResult<Plugin> {
        let mut plugin = self.get(actor, id).await?;
        let fetched = self.fetch_update(actor, &plugin).await?;
        let review = reviewed(fetched.review, digest)?;
        let server = match (plugin.tool_server_id, &review.listed.module) {
            (Some(id), Some(module)) if review.listed.module != plugin.listed.module => Some(
                self.tools
                    .plugin_listing(actor, id, module.tools.clone())
                    .await?,
            ),
            (Some(id), None) if review.content != plugin.content => Some(
                self.tools
                    .plugin_move(actor, id, review.content.clone())
                    .await?,
            ),
            _ => None,
        };
        let previous = plugin.updated_at;
        plugin.listed = review.listed;
        plugin.content = review.content;
        plugin.updated_at = self.clock.now();
        let updated = self
            .store
            .update_plugin(
                &plugin,
                previous,
                server.as_ref(),
                fetched.module.as_deref(),
            )
            .await?;
        if !updated {
            return Err(changed());
        }
        if let Some(server) = server {
            self.tools.reset_failures(server.id());
        }
        Ok(plugin)
    }

    /// The installed plugins with a persona's choices.
    pub async fn of_persona(
        &self,
        actor: &Actor,
        persona: PersonaId,
    ) -> DomainResult<Vec<PersonaPlugin>> {
        self.personas.get(actor, persona).await?;
        self.store.plugins(actor.user_id, Some(persona)).await
    }

    /// Turns a plugin on or off in one persona, or lets it follow the plugin again.
    pub async fn choose(
        &self,
        actor: &Actor,
        persona: PersonaId,
        id: PluginId,
        choice: Option<bool>,
    ) -> DomainResult<Vec<PersonaPlugin>> {
        self.personas.get(actor, persona).await?;
        switchable(&self.get(actor, id).await?)?;
        self.store
            .choose(actor.user_id, persona, id, choice)
            .await?;
        self.of_persona(actor, persona).await
    }

    /// The texts that apply to a chat of `persona`.
    pub(crate) async fn active(
        &self,
        actor: &Actor,
        persona: Option<PersonaId>,
    ) -> DomainResult<Vec<Plugin>> {
        let plugins = self.store.plugins(actor.user_id, persona).await?;
        Ok(plugins
            .into_iter()
            .filter(|entry| entry.enabled() && !entry.plugin.listed.kind.has_tools())
            .map(|entry| entry.plugin)
            .collect())
    }

    async fn source(&self, actor: &Actor, id: PluginSourceId) -> DomainResult<PluginSource> {
        self.sources(actor)
            .await?
            .into_iter()
            .find(|source| source.id == id)
            .ok_or_else(|| DomainError::not_found("PluginSource", id.to_string()))
    }

    /// Where an installed plugin's repository may be: what a source that still lists it allows,
    /// and public addresses without one.
    async fn update_scope(
        &self,
        actor: &Actor,
        repository: &Repository,
    ) -> DomainResult<NetworkScope> {
        let sources = self.sources(actor).await?;
        let private = sources
            .iter()
            .filter(|source| {
                let mut listed = source.catalogs.iter();
                listed.any(|catalog| catalog.repository == *repository)
            })
            .any(|source| {
                self.scope_of(actor, source.kind, &source.repository) == NetworkScope::Private
            });
        Ok(if private {
            NetworkScope::Private
        } else {
            NetworkScope::Public
        })
    }

    /// Where the repositories of a source may be. A public marketplace is someone else's list,
    /// so it cannot send this server to an address in the private network.
    fn scope_of(&self, actor: &Actor, kind: SourceKind, link: &Repository) -> NetworkScope {
        let public = BaseUrl::parse(&link.url, NetworkScope::Public).is_ok();
        if kind == SourceKind::Marketplace && public {
            NetworkScope::Public
        } else {
            self.network.scope(actor)
        }
    }

    /// What is behind a link.
    async fn read(
        &self,
        actor: &Actor,
        kind: SourceKind,
        link: &Repository,
    ) -> DomainResult<Found> {
        let scope = self.network.scope(actor);
        if kind == SourceKind::Repository {
            let mut catalog = self.catalog(scope, link, None).await?;
            catalog.trim();
            return Ok(Found {
                name: catalog.name.clone(),
                catalogs: vec![catalog],
                error: None,
            });
        }
        let url = BaseUrl::parse(&link.url, scope).map_err(|error| error.with_field("url"))?;
        let file = self
            .fetcher
            .get(url.url(), scope, PLUGIN_MANIFEST_BYTES)
            .await?;
        let found = manifest::marketplace(&utf8(file)?)?;
        let scope = self.scope_of(actor, kind, link);
        let mut catalogs: Vec<Catalog> = stream::iter(found.repositories)
            .map(|(repository, name)| async move {
                match self.catalog(scope, &repository, name.clone()).await {
                    Ok(mut catalog) => {
                        catalog.trim();
                        Ok(catalog)
                    }
                    Err(error @ DomainError::Internal { .. }) => Err(error),
                    Err(error) => Ok(Catalog {
                        name: name.unwrap_or_else(|| repository.url.clone()),
                        repository,
                        plugins: Vec::new(),
                        errors: vec![error.to_string()],
                    }),
                }
            })
            .buffered(PARALLEL_READS)
            .collect::<Vec<DomainResult<Catalog>>>()
            .await
            .into_iter()
            .collect::<DomainResult<_>>()?;
        cap(&mut catalogs);
        let host = url.url().host_str().unwrap_or_default().to_owned();
        Ok(Found {
            name: found.name.unwrap_or(host),
            catalogs,
            error: (!found.errors.is_empty()).then(|| found.errors.join(" ")),
        })
    }

    async fn catalog(
        &self,
        scope: NetworkScope,
        repository: &Repository,
        name: Option<String>,
    ) -> DomainResult<Catalog> {
        let url = repository.file(MANIFEST, scope)?;
        let file = self.fetcher.get(&url, scope, PLUGIN_MANIFEST_BYTES).await?;
        manifest::catalog(repository.clone(), name, &utf8(file)?)
    }

    async fn fetch(
        &self,
        actor: &Actor,
        scope: NetworkScope,
        repository: &Repository,
        key: &str,
    ) -> DomainResult<Fetched> {
        let catalog = self.catalog(scope, repository, None).await?;
        let listed = catalog
            .plugins
            .into_iter()
            .find(|plugin| plugin.key == key)
            .ok_or_else(|| DomainError::not_found("Plugin", key))?;
        let mut module = None;
        let content = if let Some(named) = &listed.module {
            let file = self.module_file(scope, repository, &listed.location, named);
            module = Some(file.await?);
            String::new()
        } else if listed.kind == PluginKind::Mcp {
            // The user sees this address before it is used, so their own rights decide.
            BaseUrl::parse(&listed.location, self.network.scope(actor))?
                .as_str()
                .to_owned()
        } else {
            let url = repository.file(&listed.location, scope)?;
            let file = self.fetcher.get(&url, scope, PLUGIN_FILE_BYTES).await?;
            content(&utf8(file)?, listed.kind)?
        };
        let review = PluginReview {
            repository: repository.clone(),
            digest: digest(&listed, &content),
            listed,
            content,
        };
        Ok(Fetched { review, module })
    }
}

/// Leaves out the plugins of the repositories past [`PLUGINS_PER_MARKETPLACE`].
fn cap(catalogs: &mut [Catalog]) {
    let mut shown = 0;
    for catalog in catalogs {
        if shown + catalog.plugins.len() > PLUGINS_PER_MARKETPLACE {
            catalog.plugins.clear();
            catalog.errors = vec![format!(
                "The marketplace has more than {PLUGINS_PER_MARKETPLACE} plugins. Add this \
                 repository by its own link."
            )];
        }
        shown += catalog.plugins.len();
    }
}

fn source_name(name: &str) -> DomainResult<String> {
    text::name(name, "Name", "name", NAME_MAX_CHARS)
}

fn reviewed(review: PluginReview, digest: &str) -> DomainResult<PluginReview> {
    if review.digest == digest {
        Ok(review)
    } else {
        Err(changed())
    }
}

fn changed() -> DomainError {
    DomainError::business_rule(
        "The plugin changed since you read it. Review it again.",
        PLUGIN_CHANGED,
    )
}

fn utf8(file: Vec<u8>) -> DomainResult<String> {
    String::from_utf8(file).map_err(|_| DomainError::validation("The file is not UTF-8 text."))
}

/// The text without characters that do not show, which the review could not show either.
fn content(file: &str, kind: PluginKind) -> DomainResult<String> {
    let lines: Vec<String> = file
        .lines()
        .map(|line| {
            text::visible(&line.replace('\t', "    "))
                .trim_end()
                .to_owned()
        })
        .collect();
    let content = lines.join("\n").trim().to_owned();
    let max = match kind {
        // Every rule is part of every prompt.
        PluginKind::Rule => PLUGIN_RULE_MAX_CHARS,
        _ => PLUGIN_TEXT_MAX_CHARS,
    };
    if content.is_empty() {
        return Err(DomainError::validation("The plugin's file is empty."));
    }
    if content.chars().count() > max {
        return Err(DomainError::validation(format!(
            "The plugin's text has more than {max} characters."
        )));
    }
    Ok(content)
}

fn room(installed: &[Plugin], kind: PluginKind) -> DomainResult<()> {
    let has = |kind: PluginKind, max: usize| {
        let same = installed.iter().filter(|plugin| plugin.listed.kind == kind);
        same.count() >= max
    };
    let full = if installed.len() >= PLUGINS_MAX {
        format!("You have {PLUGINS_MAX} plugins. Uninstall one first.")
    } else if kind == PluginKind::Rule && has(kind, PLUGIN_RULES_MAX) {
        format!("You have {PLUGIN_RULES_MAX} rules. Uninstall one first.")
    } else if kind == PluginKind::Wasm && has(kind, PLUGIN_MODULES_MAX) {
        format!(
            "You have {PLUGIN_MODULES_MAX} plugins that run on your devices. Uninstall one first."
        )
    } else {
        return Ok(());
    };
    Err(DomainError::business_rule(full, PLUGIN_LIMIT))
}

/// Tool servers have switches of their own, in chats, personas, and settings.
fn switchable(plugin: &Plugin) -> DomainResult<()> {
    if plugin.listed.kind.has_tools() {
        Err(DomainError::validation(
            "Turn this plugin on or off as a tool server.",
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
