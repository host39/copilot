//! Tool servers: registered MCP servers (remote over Streamable HTTP, a program on the API host
//! over stdio, or a program on the user's own computer) and their cached tool lists.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::domains::access::{Audience, CredentialMode};
use crate::domains::tool::auth::{AuthMode, ClientConfig, SignIn, SignInState};
use crate::domains::tool::device::device_name;
use crate::domains::tool::stdio::{StdioCommand, Transport};
use crate::domains::tool::values::{ApprovalMode, Slug, ToolMode};
use crate::ports::secret_cipher::SealContext;
use crate::ports::tool_auth::TokenSource;
use crate::ports::tool_host::{RemoteTool, Target, ToolEndpoint, ToolListing};
use crate::shared::base_url::BaseUrl;
use crate::shared::constants::{
    NAME_MAX_CHARS, TOOL_CACHE_DEFAULT_TTL_SECS, TOOL_CACHE_MAX_TTL_SECS,
};
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ToolServerId, UserId};
use crate::shared::net::NetworkScope;
use crate::shared::secret::Secret;
use crate::shared::text;

/// A user's MCP server (`tool_servers`). Credentials are sealed and bound to this row
/// ([`ToolServer::headers_context`], [`ToolServer::client_context`],
/// [`ToolServer::sign_in_context`], [`ToolServer::env_context`]).
///
/// The auth mode says which credentials requests carry. `Headers` holds exactly when headers are
/// stored; the OAuth client and sign-in exist only in `OAuth` mode. A stdio server has no
/// credentials (its program gets them from its environment) and stays in `None`.
///
/// A shared server is read for one user (`viewer`): its sign-in is that user's own
/// (`tool_server_credentials`, bound to them), and so are its bearer token and headers while
/// `credentials` is `PerUser` (`own_headers`). Its own `headers_sealed` serve every user only
/// with `Shared` credentials, and it never holds a sign-in of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolServer {
    id: ToolServerId,
    user_id: UserId,
    name: String,
    slug: Slug,
    location: Location,
    headers_sealed: Option<Vec<u8>>,
    auth: AuthMode,
    client: Option<ClientConfig>,
    sign_in: Option<SignIn>,
    approval: ApprovalMode,
    tool_modes: BTreeMap<String, ToolMode>,
    enabled: bool,
    protocol_version: Option<String>,
    cache: Option<ToolCache>,
    review_required: bool,
    /// Who may use it besides its owner: `None` while it is personal.
    audience: Option<Audience>,
    /// Where a shared server's bearer token and headers come from.
    credentials: CredentialMode,
    /// The user whose own credentials this shared server was read with.
    viewer: Option<UserId>,
    /// That user's sealed bearer token and headers.
    own_headers: Option<Vec<u8>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Every field of a stored tool server, for [`ToolServer::restore`].
#[derive(Clone, Debug)]
pub struct ToolServerParts {
    pub id: ToolServerId,
    pub user_id: UserId,
    pub name: String,
    pub slug: Slug,
    /// `transport` with `url`, or with `command`, `args`, `env_sealed`, and `cwd`.
    pub location: Location,
    pub headers_sealed: Option<Vec<u8>>,
    /// `auth_mode`.
    pub auth: AuthMode,
    /// `oauth_client_id` and `oauth_client_secret_sealed`.
    pub client: Option<ClientConfig>,
    /// `oauth_tokens_sealed`, `oauth_expires_at`, and `oauth_refreshable`.
    pub sign_in: Option<SignIn>,
    pub approval: ApprovalMode,
    pub tool_modes: BTreeMap<String, ToolMode>,
    pub enabled: bool,
    pub protocol_version: Option<String>,
    /// `tools_cached` and `tools_fetched_at`.
    pub cache: Option<ToolCache>,
    /// `tools_review_required`.
    pub review_required: bool,
    pub audience: Option<Audience>,
    pub credentials: CredentialMode,
    /// For a shared server: the user it was read for, whose own sign-in is `sign_in` and whose
    /// own bearer token and headers are `own_headers` (`tool_server_credentials`).
    pub viewer: Option<UserId>,
    pub own_headers: Option<Vec<u8>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Where a server is: its URL, the program that runs it, or the name of the computer that does.
/// Set when the server is added; the transport never changes after that.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Location {
    Http(BaseUrl),
    Stdio(StdioCommand),
    Device(String),
    /// A module that a plugin brought. Which file it is stands in the plugin.
    Plugin,
}

impl Location {
    pub fn transport(&self) -> Transport {
        match self {
            Self::Http(_) => Transport::Http,
            Self::Stdio(_) => Transport::Stdio,
            Self::Device(_) => Transport::Device,
            Self::Plugin => Transport::Plugin,
        }
    }
}

/// The last `tools/list` result of a server, so building a request does not connect to every
/// server. Stored in `tools_cached` (with `ttlMs`) and `tools_fetched_at`.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCache {
    pub tools: Vec<RemoteTool>,
    pub ttl: Option<Duration>,
    pub fetched_at: DateTime<Utc>,
}

impl ToolCache {
    /// Past `fetched_at` plus the server's `ttlMs` (at most `TOOL_CACHE_MAX_TTL_SECS`), or
    /// `TOOL_CACHE_DEFAULT_TTL_SECS` without one.
    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        let ttl = self
            .ttl
            .unwrap_or(Duration::from_secs(TOOL_CACHE_DEFAULT_TTL_SECS))
            .min(Duration::from_secs(TOOL_CACHE_MAX_TTL_SECS));
        let ttl = chrono::Duration::from_std(ttl).unwrap_or(chrono::Duration::MAX);
        self.fetched_at
            .checked_add_signed(ttl)
            .is_none_or(|expiry| expiry <= now)
    }

    pub fn tool(&self, name: &str) -> Option<&RemoteTool> {
        self.tools.iter().find(|tool| tool.name == name)
    }
}

impl ToolServer {
    /// A new, enabled Streamable HTTP server without credentials or a tool list. Default
    /// approval: `ask`.
    pub fn create(
        user_id: UserId,
        name: &str,
        slug: Slug,
        url: BaseUrl,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        Self::new(user_id, name, slug, Location::Http(url), now)
    }

    /// A new, enabled stdio server without a tool list. A blank `cwd` becomes the server's id, so
    /// every server gets its own directory. Seal the environment with
    /// [`ToolServer::env_context`] once the id exists.
    pub fn create_stdio(
        user_id: UserId,
        name: &str,
        slug: Slug,
        mut command: StdioCommand,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        let blank = command.cwd.is_empty();
        let mut server = Self::new(user_id, name, slug, Location::Stdio(command.clone()), now)?;
        if blank {
            command.cwd = server.id.to_string();
            server.location = Location::Stdio(command);
        }
        Ok(server)
    }

    /// A new, enabled server that runs on the user's computer `device`, without a tool list.
    pub fn create_device(
        user_id: UserId,
        name: &str,
        slug: Slug,
        device: &str,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        let location = Location::Device(device_name(device)?);
        Self::new(user_id, name, slug, location, now)
    }

    /// A new, enabled server that a plugin's module is, with the tools the user reviewed.
    pub fn create_plugin(
        user_id: UserId,
        name: &str,
        slug: Slug,
        tools: Vec<RemoteTool>,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        let mut server = Self::new(user_id, name, slug, Location::Plugin, now)?;
        // Without a protocol version the list does not count as the server's own yet, so the
        // first turn lists the module and compares.
        server.cache = Some(ToolCache {
            tools,
            ttl: None,
            fetched_at: now,
        });
        Ok(server)
    }

    fn new(
        user_id: UserId,
        name: &str,
        slug: Slug,
        location: Location,
        now: DateTime<Utc>,
    ) -> DomainResult<Self> {
        Ok(Self {
            id: ToolServerId::generate(),
            user_id,
            name: server_name(name)?,
            slug,
            location,
            headers_sealed: None,
            auth: AuthMode::None,
            client: None,
            sign_in: None,
            approval: ApprovalMode::Ask,
            tool_modes: BTreeMap::new(),
            enabled: true,
            protocol_version: None,
            cache: None,
            review_required: false,
            audience: None,
            credentials: CredentialMode::default(),
            viewer: None,
            own_headers: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// A row read back from storage.
    pub fn restore(parts: ToolServerParts) -> Self {
        Self {
            id: parts.id,
            user_id: parts.user_id,
            name: parts.name,
            slug: parts.slug,
            location: parts.location,
            headers_sealed: parts.headers_sealed,
            auth: parts.auth,
            client: parts.client,
            sign_in: parts.sign_in,
            approval: parts.approval,
            tool_modes: parts.tool_modes,
            enabled: parts.enabled,
            protocol_version: parts.protocol_version,
            cache: parts.cache,
            review_required: parts.review_required,
            audience: parts.audience,
            credentials: parts.credentials,
            viewer: parts.viewer.filter(|_| parts.audience.is_some()),
            own_headers: parts.own_headers.filter(|_| parts.audience.is_some()),
            created_at: parts.created_at,
            updated_at: parts.updated_at,
        }
    }

    /// Every field, for [`ToolServer::restore`].
    pub fn to_parts(&self) -> ToolServerParts {
        ToolServerParts {
            id: self.id,
            user_id: self.user_id,
            name: self.name.clone(),
            slug: self.slug.clone(),
            location: self.location.clone(),
            headers_sealed: self.headers_sealed.clone(),
            auth: self.auth,
            client: self.client.clone(),
            sign_in: self.sign_in.clone(),
            approval: self.approval,
            tool_modes: self.tool_modes.clone(),
            enabled: self.enabled,
            protocol_version: self.protocol_version.clone(),
            cache: self.cache.clone(),
            review_required: self.review_required,
            audience: self.audience,
            credentials: self.credentials,
            viewer: self.viewer,
            own_headers: self.own_headers.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    pub fn with_name(mut self, name: &str) -> DomainResult<Self> {
        self.name = server_name(name)?;
        Ok(self)
    }

    /// A new URL may be another server: it forgets the negotiated protocol version, so the
    /// cached tool list no longer counts as this URL's ([`ToolServer::listed`]) and the next turn
    /// lists the new URL first, and every tool asks until the user reviews the server again. The
    /// cached list stays only so the next listing can show what changed. It also ends the OAuth
    /// sign-in: its tokens were issued for the old URL (the `resource`). A stdio server keeps
    /// its program (the service refuses a URL for it).
    #[must_use]
    pub fn with_url(mut self, url: BaseUrl) -> Self {
        if let Location::Http(current) = &self.location {
            if url != *current {
                self.moved();
                self.sign_in = None;
            }
            self.location = Location::Http(url);
        }
        self
    }

    /// A changed program, argument, environment, or directory may be another server, as a new
    /// URL may: the same rules as [`ToolServer::with_url`]. A Streamable HTTP server keeps its
    /// URL (the service refuses a program for it).
    #[must_use]
    pub fn with_stdio(mut self, command: StdioCommand) -> Self {
        if let Location::Stdio(current) = &self.location {
            if command != *current {
                self.moved();
            }
            self.location = Location::Stdio(command);
        }
        self
    }

    /// The app saved the program of a device server (again), on computer `device`. The server
    /// never sees the program, so every save counts as another one: the same rules as
    /// [`ToolServer::with_url`]. A server of another transport stays as it is.
    pub fn with_device(mut self, device: &str) -> DomainResult<Self> {
        if let Location::Device(current) = &mut self.location {
            *current = device_name(device)?;
            self.moved();
        }
        Ok(self)
    }

    /// Sets the sealed environment of a stdio server that is not stored yet (it needs the row's
    /// id to be sealed, see [`ToolServer::env_context`]). Changes go through
    /// [`ToolServer::with_stdio`].
    #[must_use]
    pub fn with_env(mut self, sealed: Option<Vec<u8>>) -> Self {
        if let Location::Stdio(command) = &mut self.location {
            command.env_sealed = sealed;
        }
        self
    }

    /// The server may be another one now.
    fn moved(&mut self) {
        self.protocol_version = None;
        self.review_required = true;
    }

    /// Sets or clears the sealed bearer token and headers. Seal them with
    /// [`ToolServer::headers_context`]. Stored headers switch the server to `Headers` (ending any
    /// OAuth sign-in); clearing them leaves `Headers` for `None`.
    #[must_use]
    pub fn with_headers(mut self, sealed: Option<Vec<u8>>) -> Self {
        let stored = sealed.is_some();
        self.headers_sealed = sealed;
        if stored {
            self.with_auth(AuthMode::Headers)
        } else if self.auth == AuthMode::Headers && !self.headers_per_user() {
            self.with_auth(AuthMode::None)
        } else {
            self
        }
    }

    /// Switches the auth mode, dropping the credentials of the other modes: headers outside
    /// `Headers`, the OAuth client and sign-in outside `OAuth`. Switching to `Headers` without
    /// headers leaves `None` (store them with [`ToolServer::with_headers`]).
    #[must_use]
    pub fn with_auth(mut self, mode: AuthMode) -> Self {
        if mode != AuthMode::Headers {
            self.headers_sealed = None;
        }
        if mode != AuthMode::OAuth {
            self.client = None;
            self.sign_in = None;
        }
        // A shared server whose users enter their own bearer token and headers needs none itself.
        let per_user = self.audience.is_some() && self.credentials == CredentialMode::PerUser;
        self.auth = if mode == AuthMode::Headers && self.headers_sealed.is_none() && !per_user {
            AuthMode::None
        } else {
            mode
        };
        self
    }

    /// Sets or clears the pre-registered OAuth client (`OAuth` mode only; see
    /// [`ToolServer::with_auth`]). Seal its secret with [`ToolServer::client_context`].
    #[must_use]
    pub fn with_client(mut self, client: Option<ClientConfig>) -> Self {
        if self.auth == AuthMode::OAuth {
            self.client = client;
        }
        self
    }

    /// Sets or clears the sign-in (`OAuth` mode only). Seal it with
    /// [`ToolServer::sign_in_context`].
    #[must_use]
    pub fn with_sign_in(mut self, sign_in: Option<SignIn>) -> Self {
        if self.auth == AuthMode::OAuth {
            self.sign_in = sign_in;
        }
        self
    }

    #[must_use]
    pub fn with_approval(mut self, approval: ApprovalMode) -> Self {
        self.approval = approval;
        self
    }

    /// Replaces the per-tool modes. Check the names against the tool list first.
    #[must_use]
    pub fn with_tool_modes(mut self, modes: BTreeMap<String, ToolMode>) -> Self {
        self.tool_modes = modes;
        self
    }

    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// What `ToolServerRepository::save_listing` stores.
    #[must_use]
    pub fn with_listing(
        mut self,
        listing: &ToolListing,
        review_required: bool,
        at: DateTime<Utc>,
    ) -> Self {
        self.cache = Some(ToolCache {
            tools: listing.tools.clone(),
            ttl: listing.ttl,
            fetched_at: at,
        });
        self.protocol_version = Some(listing.protocol_version.clone());
        self.review_required = review_required;
        self
    }

    /// The stored list may be out of date (a call named a tool the server no longer lists): it
    /// expires now, so the next turn lists the server again, and stays as the fallback.
    #[must_use]
    pub fn stale(mut self) -> Self {
        if let Some(cache) = &mut self.cache {
            cache.ttl = Some(Duration::ZERO);
        }
        self
    }

    /// The user accepted a changed tool list.
    #[must_use]
    pub fn reviewed(mut self) -> Self {
        self.review_required = false;
        self
    }

    #[must_use]
    pub fn touched(mut self, now: DateTime<Utc>) -> Self {
        self.updated_at = now;
        self
    }

    /// The associated data that binds the sealed credentials to this row.
    pub fn headers_context(&self) -> SealContext {
        SealContext {
            table: "tool_servers",
            column: "headers_sealed",
            row_id: self.id.uuid(),
            user_id: self.user_id,
        }
    }

    /// The associated data of the pre-registered client's secret.
    pub fn client_context(&self) -> SealContext {
        SealContext {
            column: "oauth_client_secret_sealed",
            ..self.headers_context()
        }
    }

    /// The associated data of the sealed sign-in: the server's own, or for a shared server the
    /// viewer's own, bound to them.
    pub fn sign_in_context(&self) -> SealContext {
        match self.viewer {
            Some(viewer) => SealContext {
                table: "tool_server_credentials",
                column: "oauth_tokens_sealed",
                row_id: self.id.uuid(),
                user_id: viewer,
            },
            None => SealContext {
                column: "oauth_tokens_sealed",
                ..self.headers_context()
            },
        }
    }

    /// The associated data of the viewer's own bearer token and headers of a shared server,
    /// bound to them; `None` for a personal server.
    pub fn own_headers_context(&self) -> Option<SealContext> {
        self.viewer.map(|viewer| SealContext {
            table: "tool_server_credentials",
            column: "headers_sealed",
            row_id: self.id.uuid(),
            user_id: viewer,
        })
    }

    /// The bearer token and headers requests carry, with the data that binds them: the
    /// viewer's own on a shared server whose users enter their own, else the server's.
    pub fn request_headers(&self) -> Option<(&[u8], SealContext)> {
        if self.headers_per_user() {
            let context = self.own_headers_context()?;
            return self.own_headers.as_deref().map(|sealed| (sealed, context));
        }
        self.headers_sealed
            .as_deref()
            .map(|sealed| (sealed, self.headers_context()))
    }

    /// A shared server in `Headers` mode whose users each enter their own bearer token and
    /// headers.
    pub fn headers_per_user(&self) -> bool {
        self.audience.is_some()
            && self.credentials == CredentialMode::PerUser
            && self.auth == AuthMode::Headers
    }

    /// Whether the viewer of a shared server enters credentials of their own: their own bearer
    /// token and headers ([`ToolServer::headers_per_user`]) or their own OAuth sign-in.
    pub fn per_user(&self) -> bool {
        self.audience.is_some() && (self.headers_per_user() || self.auth == AuthMode::OAuth)
    }

    /// The viewer's own sealed bearer token and headers (seal them with
    /// [`ToolServer::own_headers_context`]).
    #[must_use]
    pub fn with_own_headers(mut self, sealed: Option<Vec<u8>>) -> Self {
        if self.viewer.is_some() {
            self.own_headers = sealed;
        }
        self
    }

    /// Hands a shared server to another administrator, with its own secrets sealed again for
    /// the new owner (`headers`, the client's secret, the stdio environment: the old seals are
    /// bound to the old owner and no longer open).
    #[must_use]
    pub fn with_owner(
        mut self,
        owner: UserId,
        headers: Option<Vec<u8>>,
        client_secret: Option<Vec<u8>>,
        env: Option<Vec<u8>>,
    ) -> Self {
        self.user_id = owner;
        self.headers_sealed = headers;
        if let Some(client) = &mut self.client {
            client.secret_sealed = client_secret;
        }
        if let Location::Stdio(command) = &mut self.location {
            command.env_sealed = env;
        }
        self
    }

    /// The associated data of a stdio server's sealed environment.
    pub fn env_context(&self) -> SealContext {
        SealContext {
            column: "env_sealed",
            ..self.headers_context()
        }
    }

    /// What the settings show for an `OAuth` server; `None` in the other modes.
    pub fn sign_in_state(&self, now: DateTime<Utc>) -> Option<SignInState> {
        (self.auth == AuthMode::OAuth).then(|| {
            self.sign_in
                .as_ref()
                .map_or(SignInState::NeedsSignIn, |sign_in| sign_in.state(now))
        })
    }

    /// The mode of tool `name`: its own mode, else the server's approval mode.
    pub fn mode(&self, name: &str) -> ToolMode {
        self.tool_modes
            .get(name)
            .copied()
            .unwrap_or_else(|| self.approval.into())
    }

    /// The mode the tool list suggests for a tool without its own mode: `auto` for tools
    /// annotated `readOnlyHint` (a hint only), else the server's approval mode.
    pub fn suggested_mode(&self, tool: &RemoteTool) -> ToolMode {
        if tool.read_only {
            ToolMode::Auto
        } else {
            self.approval.into()
        }
    }

    /// The adapter's view of this server at `target`, with the opened headers or the sign-in's
    /// tokens.
    pub fn endpoint(
        &self,
        target: Target,
        headers: Option<Secret>,
        tokens: Option<TokenSource>,
        network: NetworkScope,
    ) -> ToolEndpoint {
        ToolEndpoint {
            server_id: self.id,
            target,
            headers,
            tokens,
            protocol_version: self.protocol_version.clone(),
            network,
        }
    }

    /// No tool list from the current URL yet, or the cached one expired.
    pub fn needs_refresh(&self, now: DateTime<Utc>) -> bool {
        !self.listed() || self.cache.as_ref().is_none_or(|cache| cache.expired(now))
    }

    /// The cached tool list came from the current URL. A listing always stores the protocol
    /// version and a new URL clears it, so a cache without one belongs to an old URL.
    pub fn listed(&self) -> bool {
        self.cache.is_some() && self.protocol_version.is_some()
    }

    pub fn id(&self) -> ToolServerId {
        self.id
    }

    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn slug(&self) -> &Slug {
        &self.slug
    }

    /// Where the server is.
    pub fn location(&self) -> &Location {
        &self.location
    }

    pub fn transport(&self) -> Transport {
        self.location.transport()
    }

    /// The URL of a Streamable HTTP server; `None` for any other.
    pub fn url(&self) -> Option<&BaseUrl> {
        match &self.location {
            Location::Http(url) => Some(url),
            Location::Stdio(_) | Location::Device(_) | Location::Plugin => None,
        }
    }

    /// The program of a stdio server; `None` for any other.
    pub fn stdio(&self) -> Option<&StdioCommand> {
        match &self.location {
            Location::Http(_) | Location::Device(_) | Location::Plugin => None,
            Location::Stdio(command) => Some(command),
        }
    }

    /// The computer that runs a device server; `None` for any other.
    pub fn device(&self) -> Option<&str> {
        match &self.location {
            Location::Http(_) | Location::Stdio(_) | Location::Plugin => None,
            Location::Device(name) => Some(name),
        }
    }

    pub fn headers_sealed(&self) -> Option<&[u8]> {
        self.headers_sealed.as_deref()
    }

    pub fn auth(&self) -> AuthMode {
        self.auth
    }

    pub fn client(&self) -> Option<&ClientConfig> {
        self.client.as_ref()
    }

    pub fn sign_in(&self) -> Option<&SignIn> {
        self.sign_in.as_ref()
    }

    pub fn approval(&self) -> ApprovalMode {
        self.approval
    }

    pub fn tool_modes(&self) -> &BTreeMap<String, ToolMode> {
        &self.tool_modes
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn protocol_version(&self) -> Option<&str> {
        self.protocol_version.as_deref()
    }

    pub fn cache(&self) -> Option<&ToolCache> {
        self.cache.as_ref()
    }

    /// Identifies the server and its complete listing independently of fetch time and TTL.
    /// A move can leave the old list cached for comparison, so bind the location too.
    pub fn review_token(&self) -> String {
        let program = self
            .stdio()
            .map(|stdio| (&stdio.command, &stdio.args, &stdio.env_sealed, &stdio.cwd));
        let mut digest = Sha256::new();
        digest.update(
            json!([
                self.id.uuid(),
                self.user_id.uuid(),
                self.shared(),
                self.transport().as_str(),
                self.url().map(BaseUrl::as_str),
                program,
                self.device(),
                self.listed(),
                self.cache.is_some()
            ])
            .to_string(),
        );
        if let Some(cache) = &self.cache {
            for tool in &cache.tools {
                let mut definition = json!([
                    tool.name,
                    tool.title,
                    tool.description,
                    tool.input_schema,
                    tool.read_only
                ]);
                // A database round trip can change the order of object keys.
                definition.sort_all_objects();
                digest.update(definition.to_string());
            }
        }
        URL_SAFE_NO_PAD.encode(digest.finalize())
    }

    /// A refresh changed the tool list and the user has not reviewed it: every tool asks.
    pub fn review_required(&self) -> bool {
        self.review_required
    }

    /// Who may use it besides its owner; `None` while it is personal.
    pub fn audience(&self) -> Option<Audience> {
        self.audience
    }

    pub fn shared(&self) -> bool {
        self.audience.is_some()
    }

    /// Where a shared server's bearer token and headers come from.
    pub fn credentials(&self) -> CredentialMode {
        self.credentials
    }

    /// The user a shared server was read for.
    pub fn viewer(&self) -> Option<UserId> {
        self.viewer
    }

    /// The viewer's own sealed bearer token and headers of a shared server.
    pub fn own_headers(&self) -> Option<&[u8]> {
        self.own_headers.as_deref()
    }

    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }
}

fn server_name(name: &str) -> DomainResult<String> {
    text::name(name, "Tool server name", "name", NAME_MAX_CHARS)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()
    }

    fn server() -> ToolServer {
        let url = BaseUrl::parse("https://mcp.example.com/mcp", NetworkScope::Public).unwrap();
        ToolServer::create(
            UserId::new(Uuid::now_v7()),
            "GitHub",
            Slug::parse("github").unwrap(),
            url,
            now(),
        )
        .unwrap()
    }

    fn tool(name: &str, read_only: bool) -> RemoteTool {
        RemoteTool {
            name: name.to_owned(),
            title: None,
            description: String::new(),
            input_schema: json!({"type": "object"}),
            read_only,
        }
    }

    fn listing(ttl: Option<Duration>) -> ToolListing {
        ToolListing {
            tools: vec![tool("search", true)],
            protocol_version: "2026-07-28".to_owned(),
            ttl,
        }
    }

    #[test]
    fn starts_enabled_with_ask_and_no_tools() {
        let server = server();
        assert_eq!(server.approval(), ApprovalMode::Ask);
        assert!(server.enabled());
        assert!(server.cache().is_none());
        assert!(server.needs_refresh(now()));
        assert!(!server.review_required());
    }

    #[test]
    fn falls_back_to_the_server_mode() {
        let server =
            server().with_tool_modes(BTreeMap::from([("delete".to_owned(), ToolMode::Off)]));
        assert_eq!(server.mode("delete"), ToolMode::Off);
        assert_eq!(server.mode("search"), ToolMode::Ask);
        let server = server.with_approval(ApprovalMode::Auto);
        assert_eq!(server.mode("search"), ToolMode::Auto);
    }

    #[test]
    fn suggests_auto_for_read_only_tools_only() {
        let server = server();
        assert_eq!(server.suggested_mode(&tool("search", true)), ToolMode::Auto);
        assert_eq!(server.suggested_mode(&tool("delete", false)), ToolMode::Ask);
    }

    #[test]
    fn expires_the_cache_after_the_server_ttl_or_one_hour() {
        let server = server().with_listing(&listing(None), false, now());
        assert_eq!(server.protocol_version(), Some("2026-07-28"));
        assert!(!server.needs_refresh(now() + chrono::Duration::minutes(59)));
        assert!(server.needs_refresh(now() + chrono::Duration::hours(1)));

        let short = server.with_listing(&listing(Some(Duration::from_secs(60))), false, now());
        assert!(!short.needs_refresh(now() + chrono::Duration::seconds(59)));
        assert!(short.needs_refresh(now() + chrono::Duration::seconds(60)));

        let day = short.with_listing(&listing(Some(Duration::from_secs(172_800))), false, now());
        assert!(!day.needs_refresh(now() + chrono::Duration::hours(23)));
        assert!(
            day.needs_refresh(now() + chrono::Duration::hours(24)),
            "a server cannot keep its list for longer than a day"
        );
        let huge = day.with_listing(&listing(Some(Duration::MAX)), false, now());
        assert!(huge.needs_refresh(now() + chrono::Duration::days(365)));
    }

    #[test]
    fn a_new_url_needs_a_new_listing_and_a_review() {
        let server = server().with_listing(&listing(None), false, now());
        let same = server.clone().with_url(server.url().unwrap().clone());
        assert_eq!(same.protocol_version(), Some("2026-07-28"));
        assert!(!same.review_required());
        assert!(!same.needs_refresh(now()));
        let other = BaseUrl::parse("https://other.example.com/mcp", NetworkScope::Public).unwrap();
        let moved = server.with_url(other);
        assert_eq!(moved.protocol_version(), None);
        assert!(moved.cache().is_some(), "kept to show what changed");
        assert!(!moved.listed());
        assert!(moved.needs_refresh(now()));
        assert!(moved.review_required(), "every tool asks until a review");
    }

    fn signed_in() -> ToolServer {
        server()
            .with_auth(AuthMode::OAuth)
            .with_client(Some(ClientConfig {
                id: "client-1".to_owned(),
                secret_sealed: None,
                issuer: None,
            }))
            .with_sign_in(Some(SignIn {
                sealed: vec![1, 2, 3],
                expires_at: None,
                refreshable: true,
            }))
    }

    #[test]
    fn headers_and_oauth_exclude_each_other() {
        let server = server();
        assert_eq!(server.auth(), AuthMode::None);
        assert_eq!(server.sign_in_state(now()), None);

        let headers = server.clone().with_headers(Some(vec![9]));
        assert_eq!(headers.auth(), AuthMode::Headers);
        let cleared = headers.clone().with_headers(None);
        assert_eq!(
            cleared.auth(),
            AuthMode::None,
            "no headers, no headers mode"
        );

        let oauth = signed_in();
        assert_eq!(oauth.auth(), AuthMode::OAuth);
        assert_eq!(oauth.headers_sealed(), None);
        assert_eq!(oauth.sign_in_state(now()), Some(SignInState::SignedIn));
        let switched = oauth.clone().with_headers(Some(vec![9]));
        assert_eq!(switched.auth(), AuthMode::Headers);
        assert!(switched.client().is_none() && switched.sign_in().is_none());

        let back = headers.with_auth(AuthMode::OAuth);
        assert_eq!(back.headers_sealed(), None, "OAuth drops the headers");
        assert_eq!(back.sign_in_state(now()), Some(SignInState::NeedsSignIn));
        assert_eq!(
            server.clone().with_auth(AuthMode::Headers).auth(),
            AuthMode::None,
            "headers mode needs headers"
        );
        let none = oauth.with_auth(AuthMode::None);
        assert!(none.client().is_none() && none.sign_in().is_none());
        assert!(
            server
                .with_sign_in(Some(SignIn {
                    sealed: vec![1],
                    expires_at: None,
                    refreshable: false,
                }))
                .sign_in()
                .is_none(),
            "only an OAuth server keeps a sign-in"
        );
    }

    #[test]
    fn a_new_url_ends_the_sign_in_but_keeps_the_client() {
        let server = signed_in();
        let same = server.clone().with_url(server.url().unwrap().clone());
        assert!(same.sign_in().is_some());
        let other = BaseUrl::parse("https://other.example.com/mcp", NetworkScope::Public).unwrap();
        let moved = server.with_url(other);
        assert!(moved.sign_in().is_none());
        assert!(moved.client().is_some());
        assert_eq!(moved.sign_in_state(now()), Some(SignInState::NeedsSignIn));
    }

    #[test]
    fn binds_each_sealed_column_to_the_row() {
        let server = server();
        assert_eq!(server.headers_context().column, "headers_sealed");
        assert_eq!(server.client_context().column, "oauth_client_secret_sealed");
        assert_eq!(server.sign_in_context().column, "oauth_tokens_sealed");
        assert_eq!(server.env_context().column, "env_sealed");
        assert_eq!(server.sign_in_context().row_id, server.id().uuid());
        assert_eq!(server.sign_in_context().user_id, server.user_id());
    }

    #[test]
    fn review_flag_is_set_by_a_listing_and_cleared_by_a_review() {
        let server = server().with_listing(&listing(None), true, now());
        assert!(server.review_required());
        assert!(!server.reviewed().review_required());
    }

    fn program() -> StdioCommand {
        StdioCommand {
            command: "/usr/local/bin/files-mcp".to_owned(),
            args: vec!["--root".to_owned(), "/srv".to_owned()],
            env_sealed: None,
            cwd: String::new(),
        }
    }

    fn stdio_server() -> ToolServer {
        ToolServer::create_stdio(
            UserId::new(Uuid::now_v7()),
            "Files",
            Slug::parse("files").unwrap(),
            program(),
            now(),
        )
        .unwrap()
    }

    #[test]
    fn a_stdio_server_gets_its_own_directory_and_no_url() {
        let server = stdio_server();
        assert_eq!(server.transport(), Transport::Stdio);
        assert_eq!(server.url(), None);
        assert_eq!(server.stdio().unwrap().cwd, server.id().to_string());
        assert_eq!(server.auth(), AuthMode::None);
        let named = ToolServer::create_stdio(
            server.user_id(),
            "Files",
            Slug::parse("files").unwrap(),
            StdioCommand {
                cwd: "files".to_owned(),
                ..program()
            },
            now(),
        )
        .unwrap();
        assert_eq!(named.stdio().unwrap().cwd, "files");
        let with_env = server.clone().with_env(Some(vec![1, 2, 3]));
        assert_eq!(with_env.stdio().unwrap().env_sealed, Some(vec![1, 2, 3]));
        assert!(
            !with_env.review_required(),
            "a new server has nothing to review"
        );
        let url = BaseUrl::parse("https://mcp.example.com/mcp", NetworkScope::Public).unwrap();
        assert_eq!(
            server.clone().with_url(url),
            server,
            "no URL for a stdio server"
        );
        let http = ToolServer::create(
            server.user_id(),
            "Web",
            Slug::parse("web").unwrap(),
            BaseUrl::parse("https://mcp.example.com/mcp", NetworkScope::Public).unwrap(),
            now(),
        )
        .unwrap();
        assert_eq!(
            http.with_stdio(program()).stdio(),
            None,
            "no program for HTTP"
        );
    }

    #[test]
    fn a_new_program_needs_a_new_listing_and_a_review() {
        let server = stdio_server().with_listing(&listing(None), false, now());
        assert!(server.listed());
        let same = server.clone().with_stdio(server.stdio().unwrap().clone());
        assert!(same.listed());
        assert!(!same.review_required());
        let changes = [
            StdioCommand {
                command: "/usr/bin/other".to_owned(),
                ..server.stdio().unwrap().clone()
            },
            StdioCommand {
                args: vec![],
                ..server.stdio().unwrap().clone()
            },
            StdioCommand {
                env_sealed: Some(vec![9]),
                ..server.stdio().unwrap().clone()
            },
            StdioCommand {
                cwd: "elsewhere".to_owned(),
                ..server.stdio().unwrap().clone()
            },
        ];
        for command in changes {
            let moved = server.clone().with_stdio(command.clone());
            assert!(!moved.listed(), "{command:?}");
            assert!(moved.review_required());
            assert_eq!(moved.stdio(), Some(&command));
            assert!(moved.cache().is_some(), "kept to show what changed");
        }
    }
}
