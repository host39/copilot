//! The rsauth adapter: the only module that names `rsauth` (a test below checks this),
//! so a library upgrade touches one place.
//!
//! - [`IdentityConfig`] reads rsauth's `AUTH_*` variables.
//! - [`Identity`] starts rsauth on the database, mounts its routes, and puts its guard in front
//!   of Copilot's `/api` routes.
//! - [`identify`] turns rsauth's `AuthUser` into the [`Caller`] of the handlers.
//! - [`Directory`] is core's `Accounts` port: the owners of scheduled runs, through rsauth's
//!   `AuthService::users`, never by reading the `auth` tables. It also tells a long-lived stream
//!   when its [`Session`] ended.
//! - [`Vault`] knows the key of an encrypted account, never the key itself.
//! - [`to_domain`] maps `AuthError` into [`DomainError`] for the rsauth calls Copilot code makes
//!   (the extractor and the composition root). rsauth's own routes and guard answer with
//!   rsauth's mapping and the same error envelope.
//!
//! See rsauth's `docs/integration.md`.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::RequestExt;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Request};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::middleware::{Next, from_fn};
use axum::response::Response;
use copilot_contracts::ErrorResponse;
use copilot_core::shared::constants::SESSION_RECHECK_SECS;
use copilot_core::{
    Accounts, Actor, DomainError, DomainResult, SealContext, Secret, SecretCipher, UserId,
    unreadable,
};
use copilot_database::{DbPool, Env};
use copilot_middleware::HttpError;
use rsauth::contracts::DisableVaultRequest;
use rsauth::{
    AuthConfig, AuthError, AuthService, AuthUser, BuildError, Place, Principal, Refusal, Role,
    RsAuth, SealedColumn, SealedField, Sealer, User, VaultService,
};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use utoipa_axum::router::OpenApiRouter;

use crate::helpers::caller::{Caller, Session, Sessions};

/// What rsauth's own route does, without the look at what is still sealed with the key.
const RAW_DISABLE: &str = "/auth/vault/disable";

/// How often expired sessions and stale sign-in failure records are deleted.
const PURGE_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The same fixed fields drive normal field operations and key replacement.
/// Only these source-controlled names and row expressions may enter the rotation SQL.
#[derive(Clone, Copy)]
struct ServerField {
    field: SealedField,
    row: &'static str,
}

const VIEWER: &str = "public.tool_server_credentials";

impl ServerField {
    const fn new(purpose: &'static str, table: &'static str, column: &'static str) -> Self {
        Self::by(purpose, table, column, "id")
    }

    const fn by(
        purpose: &'static str,
        table: &'static str,
        column: &'static str,
        row: &'static str,
    ) -> Self {
        Self {
            field: SealedField::new(purpose, table, column),
            row,
        }
    }

    const fn viewer(purpose: &'static str, column: &'static str) -> Self {
        Self::by(purpose, VIEWER, column, "row(tool_server_id,user_id)")
    }

    fn column(self) -> SealedColumn {
        SealedColumn::of_account(self.field, self.row, "user_id")
    }
}

const SERVER_FIELDS: [ServerField; 64] = [
    ServerField::new("chunk-embedding", "vectors.chunks", "embedding_sealed"),
    ServerField::by(
        "note-embedding",
        "vectors.notes",
        "embedding_sealed",
        "note_id",
    ),
    ServerField::by(
        "settings-instructions",
        "public.user_settings",
        "instructions",
        "user_id",
    ),
    ServerField::new("chat-title", "public.chats", "title"),
    ServerField::new("chat-instructions", "public.chats", "instructions"),
    ServerField::new("chat-tags", "public.chats", "tags"),
    ServerField::new("chat-past-answers", "public.chats", "past_answers"),
    ServerField::new("chat-past-calls", "public.chats", "past_calls"),
    ServerField::new("message-parts", "public.messages", "parts"),
    ServerField::new(
        "message-provider-state",
        "public.messages",
        "provider_state",
    ),
    ServerField::new("message-details", "public.messages", "details"),
    ServerField::new("message-error", "public.messages", "error"),
    ServerField::new("message-text-content", "public.messages", "text_content"),
    ServerField::by("summary-model", "public.chat_summaries", "model", "chat_id"),
    ServerField::by(
        "summary-summary",
        "public.chat_summaries",
        "summary",
        "chat_id",
    ),
    ServerField::new("turn-system", "public.turn_contexts", "system"),
    ServerField::new("turn-summary", "public.turn_contexts", "summary"),
    ServerField::new("turn-tools", "public.turn_contexts", "tools"),
    ServerField::new("turn-files", "public.turn_contexts", "files"),
    ServerField::new("persona-name", "public.personas", "name"),
    ServerField::new("persona-icon", "public.personas", "icon"),
    ServerField::new("persona-purpose", "public.personas", "purpose"),
    ServerField::new("persona-instructions", "public.personas", "instructions"),
    ServerField::new("memory-content", "public.memories", "content"),
    ServerField::new("schedule-name", "public.schedules", "name"),
    ServerField::new("schedule-cron", "public.schedules", "cron"),
    ServerField::new("schedule-timezone", "public.schedules", "timezone"),
    ServerField::new("schedule-prompt", "public.schedules", "prompt"),
    ServerField::new("schedule-last-error", "public.schedules", "last_error"),
    ServerField::new(
        "schedule-disabled-reason",
        "public.schedules",
        "disabled_reason",
    ),
    ServerField::new("tool-name", "public.tool_servers", "name"),
    ServerField::new("tool-slug", "public.tool_servers", "slug"),
    ServerField::new("tool-url", "public.tool_servers", "url"),
    ServerField::new("tool-command", "public.tool_servers", "command"),
    ServerField::new("tool-args", "public.tool_servers", "args"),
    ServerField::new("tool-cwd", "public.tool_servers", "cwd"),
    ServerField::new("tool-device", "public.tool_servers", "device"),
    ServerField::new(
        "tool-oauth-client-id",
        "public.tool_servers",
        "oauth_client_id",
    ),
    ServerField::new(
        "tool-oauth-client-issuer",
        "public.tool_servers",
        "oauth_client_issuer",
    ),
    ServerField::new(
        "tool-protocol-version",
        "public.tool_servers",
        "protocol_version",
    ),
    ServerField::new("tool-tool-modes", "public.tool_servers", "tool_modes"),
    ServerField::new("tool-tools-cached", "public.tool_servers", "tools_cached"),
    ServerField::new("plugin-source-url", "public.plugin_sources", "url"),
    ServerField::new(
        "plugin-source-revision",
        "public.plugin_sources",
        "revision",
    ),
    ServerField::new("plugin-source-name", "public.plugin_sources", "name"),
    ServerField::new("plugin-source-error", "public.plugin_sources", "error"),
    ServerField::new(
        "plugin-source-catalogs",
        "public.plugin_sources",
        "catalogs",
    ),
    ServerField::new("plugin-url", "public.plugins", "url"),
    ServerField::new("plugin-revision", "public.plugins", "revision"),
    ServerField::new("plugin-key", "public.plugins", "key"),
    ServerField::new("plugin-name", "public.plugins", "name"),
    ServerField::new("plugin-description", "public.plugins", "description"),
    ServerField::new("plugin-version", "public.plugins", "version"),
    ServerField::new("plugin-location", "public.plugins", "location"),
    ServerField::new("plugin-content", "public.plugins", "content"),
    ServerField::new("plugin-module", "public.plugins", "module"),
    ServerField::by(
        "plugin-module-file",
        "public.plugin_modules",
        "file",
        "plugin_id",
    ),
    ServerField::new("tool-headers", "public.tool_servers", "headers_sealed"),
    ServerField::new("tool-environment", "public.tool_servers", "env_sealed"),
    ServerField::new(
        "tool-client-secret",
        "public.tool_servers",
        "oauth_client_secret_sealed",
    ),
    ServerField::new("tool-tokens", "public.tool_servers", "oauth_tokens_sealed"),
    ServerField::viewer("viewer-headers", "headers_sealed"),
    ServerField::viewer("viewer-tokens", "oauth_tokens_sealed"),
    ServerField::new("tool-sign-in-flow", "public.oauth_flows", "sealed"),
];

/// A viewer's key is the composite primary key as Postgres writes it with `::text`.
/// The account is always the owner of the value, including on a shared server.
fn place(context: &SealContext) -> DomainResult<Place> {
    let entry = SERVER_FIELDS
        .iter()
        .find(|entry| {
            let table = entry.field.table();
            table.strip_prefix("public.").unwrap_or(table) == context.table
                && entry.field.name() == context.column
        })
        .ok_or_else(|| {
            DomainError::internal("api.sealing.field.unknown", "Unregistered secret field")
        })?;
    let owner = rsauth::UserId::from(context.user_id.uuid());
    let row = if entry.field.table() == VIEWER {
        format!("({},{})", context.row_id, context.user_id)
    } else {
        context.row_id.to_string()
    };
    Ok(entry.field.at(owner, row))
}

#[derive(Debug)]
struct ServerCipher(Sealer);

impl SecretCipher for ServerCipher {
    fn seal(&self, plain: &[u8], context: &SealContext) -> DomainResult<Vec<u8>> {
        Ok(self.0.seal(&place(context)?, plain))
    }

    fn open(&self, sealed: &[u8], context: &SealContext) -> DomainResult<Secret> {
        self.0
            .open(&place(context)?, sealed)
            .map(Secret::new)
            .map_err(|_| unreadable())
    }
}

/// rsauth's settings, from its `AUTH_*` variables (documented in `docs/ENV.md`).
#[derive(Clone, Debug)]
pub struct IdentityConfig {
    auth: AuthConfig,
    cipher: Arc<ServerCipher>,
}

impl IdentityConfig {
    /// Reads the `AUTH_*` variables. Fails with the name of every invalid one.
    pub fn parse(env: &Env) -> Result<Self, Vec<&'static str>> {
        // Each person decides for their own account. Without the vault, the server could not tell
        // an encrypted account from another one and would take its plaintext.
        let mut vars = env.vars().clone();
        let vault = vars.insert("AUTH_VAULT".to_owned(), "true".to_owned());
        let is_off = vault.is_some_and(|value| !matches!(value.trim(), "" | "true"));
        let missing = env.get("AUTH_ENCRYPTION_KEY").is_none();
        let config = AuthConfig::parse(&vars).map_err(|error| error.fields);
        let mut fields = config.as_ref().err().cloned().unwrap_or_default();
        if missing && !fields.contains(&"AUTH_ENCRYPTION_KEY") {
            fields.push("AUTH_ENCRYPTION_KEY");
        }
        if is_off {
            fields.push("AUTH_VAULT");
        }
        if !fields.is_empty() {
            return Err(fields);
        }
        Self::new(config?)
    }

    fn new(config: AuthConfig) -> Result<Self, Vec<&'static str>> {
        let encryption = config
            .encryption()
            .ok_or_else(|| vec!["AUTH_ENCRYPTION_KEY"])?;
        let cipher = ServerCipher(rsauth::sealer(encryption, "copilot"));
        Ok(Self {
            auth: config,
            cipher: Arc::new(cipher),
        })
    }

    pub(crate) fn cipher(&self) -> Arc<dyn SecretCipher> {
        self.cipher.clone()
    }

    /// The caller checks the schema before any protected rows are read.
    pub(crate) async fn reseal(&self, pool: &DbPool) -> DomainResult<()> {
        let _staging = copilot_database::operations::lock_empty_staging(pool).await?;
        let vectors = copilot_database::operations::vectors_for_rotation(pool).await?;
        let columns: Vec<_> = SERVER_FIELDS
            .into_iter()
            .filter(|entry| vectors || !entry.field.table().starts_with("vectors."))
            .map(ServerField::column)
            .collect();
        let report = rsauth::reseal(pool, &self.cipher.0, &columns)
            .await
            .map_err(to_domain)?;
        if report.unreadable > 0 || !report.finished() {
            return Err(DomainError::internal(
                "api.sealing.incomplete",
                format!(
                    "{} values unreadable, {} remaining. Keep the previous key configured, check the keys and rerun server reseal.",
                    report.unreadable, report.remaining
                ),
            ));
        }
        Ok(())
    }
}

/// A new OPAQUE server setup (`AUTH_OPAQUE_SETUP`), the root secret of password sign-in.
pub fn opaque_setup() -> String {
    rsauth::opaque::generate_setup()
}

/// rsauth, started on Copilot's pool. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Identity(RsAuth);

impl Identity {
    /// Starts rsauth: checks that its `auth` migrations are applied (`make migrate` runs them
    /// before Copilot's) and, while no account exists and `AUTH_SETUP_TOKEN` is unset, logs a
    /// setup token once (`rsauth.setup.token-issued`). Needs a reachable database.
    pub async fn start(pool: DbPool, config: &IdentityConfig) -> DomainResult<Self> {
        RsAuth::builder()
            .pool(pool)
            .config(config.auth.clone())
            .build()
            .await
            .map(Self)
            .map_err(build_error)
    }

    /// rsauth's routes (`/auth/*`, `/admin/users*`, with their OpenAPI documentation) plus
    /// Copilot's behind its guard, which answers `401` without a valid bearer token. Mount the
    /// result under `/api`.
    pub fn api<S>(&self, routes: Routes<S>) -> OpenApiRouter<S>
    where
        S: Clone + Send + Sync + 'static,
    {
        let guard = self.0.guard();
        let behind = |routes: OpenApiRouter<S>, guard| {
            routes.route_layer(from_fn(identify)).route_layer(guard)
        };
        let (large, max) = routes.large;
        let own = self.0.router().layer(from_fn(no_raw_disable));
        own.merge(behind(routes.usual, guard.clone()))
            .merge(behind(large, guard.clone()).route_layer(DefaultBodyLimit::max(max)))
            .merge(behind(routes.streamed, guard.stream()))
    }
}

/// Copilot's routes by how their bodies arrive. The guard reads a body before the route does, and
/// checks the session again after it.
pub struct Routes<S> {
    /// Bodies of at most 2 MB.
    pub usual: OpenApiRouter<S>,
    /// Larger bodies, and their limit.
    pub large: (OpenApiRouter<S>, usize),
    /// These read their bodies themselves, and then call [`Sessions::check`].
    pub streamed: OpenApiRouter<S>,
}

/// Refuses rsauth's own route, which would delete a key that is still needed.
async fn no_raw_disable(request: Request, next: Next) -> Result<Response, HttpError> {
    if request.uri().path() == RAW_DISABLE {
        return Err(HttpError::Domain(DomainError::business_rule(
            "Turn encryption off in the app for Linux or Android.",
            "ENCRYPTION_IN_USE",
        )));
    }
    Ok(next.run(request).await)
}

impl Identity {
    /// Core's `Accounts` port on rsauth's service.
    pub fn directory(&self) -> Directory {
        Directory(Arc::clone(self.0.service()))
    }

    /// The keys of encrypted accounts.
    pub fn vault(&self) -> Vault {
        let vault = self.0.vault().expect("IdentityConfig turns the vault on");
        Vault(Arc::clone(vault))
    }

    /// Deletes expired sessions and stale sign-in failure records now and every hour, until
    /// `shutdown` fires. A failed pass is logged (`api.auth.purge.failed`) and retried next hour.
    pub fn purge(&self, shutdown: CancellationToken) -> JoinHandle<()> {
        let service = self.0.service().clone();
        tokio::spawn(async move {
            let mut hourly = tokio::time::interval(PURGE_INTERVAL);
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    _ = hourly.tick() => match service.purge().await {
                        Ok(removed) => tracing::debug!(removed, "api.auth.purged"),
                        Err(error) => tracing::warn!(error = %error, "api.auth.purge.failed"),
                    },
                }
            }
        })
    }
}

/// Puts the [`Caller`] and their [`Session`] on a request that the guard let through.
async fn identify(mut request: Request, next: Next) -> Result<Response, HttpError> {
    let user: Result<AuthUser, _> = request.extract_parts().await;
    let user = user.map_err(rejected)?;
    let caller = Caller(actor(&user));
    // rsauth's own header rules, the ones its guard applied.
    let token = request.headers().get(AUTHORIZATION);
    let token = token.and_then(|value| value.to_str().ok());
    let session = Session(
        token
            .and_then(rsauth::bearer)
            .unwrap_or_default()
            .to_owned(),
    );
    request.extensions_mut().insert(caller);
    request.extensions_mut().insert(session);
    Ok(next.run(request).await)
}

/// The keys of encrypted accounts, as rsauth keeps them: sealed, with an id.
#[derive(Clone)]
pub struct Vault(Arc<VaultService>);

impl Vault {
    /// The id of the account's key. `None` for an account that is not encrypted.
    pub async fn kid(&self, user: UserId) -> DomainResult<Option<String>> {
        let status = self.0.status(user.uuid().into()).await.map_err(to_domain)?;
        Ok(status.map(|status| status.kid.as_str().to_owned()))
    }

    /// Refuses a record that is not sealed with the account's key.
    pub async fn admit(&self, user: UserId, kids: &[&str]) -> DomainResult<()> {
        let status = self.0.status(user.uuid().into()).await.map_err(to_domain)?;
        for kid in kids {
            rsauth::admit(status.as_ref(), Some(kid)).map_err(refused)?;
        }
        Ok(())
    }

    /// The answer to plaintext from an encrypted account.
    pub fn plaintext() -> DomainError {
        refused(Refusal::Plaintext)
    }

    /// The answer to ciphertext from an account without a key.
    pub fn off() -> DomainError {
        refused(Refusal::Off)
    }

    /// Fails when [`Self::disable`] would.
    pub async fn check_disable(&self, owner: &Owner) -> DomainResult<()> {
        self.0.check_disable(&owner.0).await.map_err(to_domain)
    }

    /// Deletes the key.
    pub async fn disable(&self, owner: &Owner, proof: &VaultProof) -> DomainResult<()> {
        self.0
            .disable(&owner.0, proof.epoch, &proof.proof, &proof.retired_seal)
            .await
            .map_err(to_domain)
    }
}

/// Shows that the caller holds the key, and seals it away for good.
pub type VaultProof = DisableVaultRequest;

fn refused(refusal: Refusal) -> DomainError {
    DomainError::business_rule(refusal.to_string(), refusal.code())
}

/// The signed-in caller with their session, for what rsauth itself has to check.
pub struct Owner(AuthUser);

impl Owner {
    pub fn id(&self) -> UserId {
        actor(&self.0).user_id
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Owner {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await;
        user.map(Self).map_err(rejected)
    }
}

/// base64url without padding, as sealed records travel.
pub mod base64url {
    pub use rsauth::base64url::{decode, encode};
}

/// Core's view of a rsauth caller: `is_admin` only for the role `administrator` (`manager`
/// acts as a plain user in v1).
fn actor(principal: &Principal) -> Actor {
    Actor::new(
        UserId::new(principal.user_id.as_uuid()),
        principal.has_role(Role::Administrator),
    )
}

/// Core's view of an account read for background work, with the same admin rule as [`actor`].
fn account(user: &User) -> Actor {
    Actor::new(
        UserId::new(user.id.as_uuid()),
        user.role == Role::Administrator,
    )
}

/// The `Accounts` port: accounts many at once through rsauth's `AuthService::users` (one
/// query), so Copilot never reads rsauth's tables beyond `auth.users (id)`.
#[derive(Clone)]
pub struct Directory(Arc<AuthService>);

#[async_trait]
impl Sessions for Directory {
    async fn check(&self, session: &Session) -> DomainResult<()> {
        let caller = self.0.verify(&session.0).await;
        caller.map(drop).map_err(to_domain)
    }

    /// Signed out, revoked, expired, or its account disabled or deleted. Checks every
    /// `SESSION_RECHECK_SECS` (the guard has just checked it); a check that fails for another
    /// reason (the database is down) is not an end.
    async fn ended(&self, session: Session) {
        let mut every = tokio::time::interval(Duration::from_secs(SESSION_RECHECK_SECS));
        every.tick().await;
        loop {
            every.tick().await;
            if let Err(AuthError::Unauthorized) = self.0.verify(&session.0).await {
                tracing::info!("api.auth.stream.session-ended");
                return;
            }
        }
    }
}

#[async_trait]
impl Accounts for Directory {
    async fn active(&self, ids: &[UserId]) -> DomainResult<Vec<Actor>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<rsauth::UserId> = ids
            .iter()
            .map(|id| rsauth::UserId::from(id.uuid()))
            .collect();
        let users = self.0.users(&ids).await.map_err(to_domain)?;
        Ok(users
            .iter()
            .filter(|user| !user.is_disabled())
            .map(account)
            .collect())
    }
}

/// Maps an `AuthError` into a [`DomainError`]; codes and waits survive the mapping. Variants
/// added in a later rsauth release fall back on their code.
pub fn to_domain(error: AuthError) -> DomainError {
    let message = error.to_string();
    match error {
        AuthError::InvalidCredentials | AuthError::Unauthorized => DomainError::Unauthorized {
            code: error.code().to_owned(),
            message,
        },
        AuthError::Forbidden { message } => DomainError::forbidden(message),
        AuthError::SetupRequired | AuthError::RegistrationClosed => DomainError::forbidden(message),
        AuthError::Validation { field, message } => {
            DomainError::validation(message).with_field(field)
        }
        AuthError::NotFound { entity } => DomainError::not_found(entity, "unknown"),
        AuthError::UsernameTaken | AuthError::LastAdministrator | AuthError::UserInUse => {
            DomainError::business_rule(message, error.code())
        }
        AuthError::Internal { key, source } => DomainError::Internal { key, source },
        other => match other.retry_after_secs() {
            // `RateLimited` and `AccountLocked`, and any later variant that limits retries.
            Some(retry_after_secs) => DomainError::RateLimited {
                code: other.code().to_owned(),
                message,
                retry_after_secs,
            },
            None => DomainError::new(message, other.code()),
        },
    }
}

/// A rejection of rsauth's `AuthUser` extractor, answered with Copilot's error type.
fn rejected(error: rsauth::HttpError) -> HttpError {
    let status = error.status();
    let body = error.body();
    match error.into_error() {
        Some(error) => HttpError::from(to_domain(error)),
        None => HttpError::Status {
            status,
            body: Box::new(ErrorResponse {
                error: body.error,
                code: body.code,
                field: body.field,
                details: body.details,
                request_id: body.request_id,
            }),
        },
    }
}

fn build_error(error: BuildError) -> DomainError {
    match error {
        BuildError::Auth(error) => to_domain(error),
        // The schema is missing, older, newer, or changed: the message says which.
        other => DomainError::internal("api.auth.start.failed", other),
    }
}

/// rsauth on in-memory fakes with a known setup token, for route tests without Postgres, and the
/// client side of its password sign-in (OPAQUE).
#[cfg(test)]
pub(crate) mod testing {
    use std::sync::Arc;

    use rsauth::base64url::{decode, encode};
    use rsauth::opaque::{Login, Registration, Server};
    use rsauth::testing::Fakes;
    use rsauth::{AuthConfig, EncryptionConfig, RsAuth, bind_to_server, vault};
    use serde_json::Value;

    use crate::helpers::auth::{Identity, IdentityConfig};

    /// The setup token of [`identity`].
    pub const SETUP_TOKEN: &str = "test-setup-token-0123456789";
    const SERVER: &str = "https://copilot.example";
    const OPAQUE_SETUP: &str = "opaque-v1:DWw2ywi8Dh-RJfqFNs_5RsxkbfyeQfn5uUZ6DPW3pkHGIpx6KDC6CMycZvafzNOKMm0cLNC9enf4uefaWHRcnVzp6m0XugmQTKiPo9eiXpGWtTxyqXb22LY1zFzRNIUBaLHB6pTEXh-qd-WVYYuuKi9K78YrnwDT9MRKZbpxPXs";
    pub const ENCRYPTION_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    pub fn config() -> IdentityConfig {
        with_keys(ENCRYPTION_KEY, None)
    }

    pub fn with_keys(current: &str, previous: Option<&str>) -> IdentityConfig {
        let mut keys = EncryptionConfig::new(current).expect("a valid key");
        if let Some(previous) = previous {
            keys = keys.previous(previous).expect("a distinct previous key");
        }
        IdentityConfig::new(
            AuthConfig::builder()
                .public_url(SERVER)
                .setup_token(SETUP_TOKEN)
                .opaque_setup(OPAQUE_SETUP)
                .encryption(keys)
                .vault(true)
                .build()
                .expect("valid auth config"),
        )
        .expect("server key")
    }

    /// A password the client registers: the request, then the record for the server's answer.
    pub struct Registering(&'static str, Registration);

    impl Registering {
        pub fn start(password: &'static str) -> (Self, String) {
            let (client, request) = Registration::start(password).expect("a registration");
            (Self(password, client), encode(&request))
        }

        pub fn finish(self, response: &str) -> String {
            let response = decode(response).expect("base64url");
            let registered = self.1.finish(self.0, &response).expect("a record");
            encode(&registered.upload)
        }
    }

    /// A password the client signs in with: the request, then the finalization for the server's
    /// answer and the proof that it is for this server.
    pub struct SigningIn(&'static str, Login);

    impl SigningIn {
        pub fn start(password: &'static str) -> (Self, String) {
            let (client, request) = Login::start(password).expect("a sign-in");
            (Self(password, client), encode(&request))
        }

        pub fn finish(self, response: &str) -> (String, String) {
            let response = decode(response).expect("base64url");
            let signed = self.1.finish(self.0, &response).expect("the password");
            let proof = bind_to_server(SERVER, &encode(&signed.session_key));
            (encode(&signed.finalization), proof)
        }
    }

    /// A key as an app makes it for an account: `POST /auth/vault` with [`Self::body`].
    pub struct Key(vault::Keys, vault::Header, pub Value);

    impl Key {
        pub fn new(epoch: i64) -> Self {
            let random = &mut vault::OsRandom;
            let keys = vault::Keys::generate(random);
            let recovery = vault::RecoveryKey::generate(random);
            let id = vault::new_id(random);
            let slot = keys.recovery(random, &id, "", &recovery).expect("a slot");
            let created = keys.create(vec![slot], epoch).expect("a vault");
            let body = serde_json::to_value(&created).expect("JSON");
            Self(keys, created.header(), body)
        }

        /// A record with its key id, sealed.
        pub fn seal(&self, kind: &str, id: &str, text: &str) -> (String, String) {
            let random = &mut vault::OsRandom;
            let sealed = self.0.seal_json(random, "copilot", kind, id, text);
            let sealed = sealed.expect("sealed");
            (sealed.kid, sealed.sealed)
        }

        pub fn disable(&self) -> Value {
            let proof = self.0.disable(&self.1, None).expect("a proof");
            serde_json::to_value(&proof).expect("JSON")
        }
    }

    pub async fn identity() -> Identity {
        let mut ports = Fakes::new().ports();
        ports.opaque = Some(Arc::new(Server::new()));
        let auth = RsAuth::builder()
            .ports(ports)
            .config(config().auth)
            .build()
            .await
            .expect("rsauth on fakes");
        Identity(auth)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::error::Error as _;
    use std::path::Path;

    use axum::http::{Method, Request, StatusCode};
    use copilot_middleware::error_handler::{format_error, status_code};
    use rsauth::{SessionId, Username};
    use serde_json::Value;
    use uuid::Uuid;

    use super::*;
    use crate::helpers::testing::{request, send};

    #[test]
    fn server_fields_bind_the_row_and_account_across_rotation() {
        let old = testing::config().cipher();
        let next = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
        let both = testing::with_keys(next, Some(testing::ENCRYPTION_KEY)).cipher();
        let new = testing::with_keys(next, None).cipher();
        let context = SealContext {
            table: "tool_servers",
            column: "headers_sealed",
            row_id: Uuid::now_v7(),
            user_id: UserId::new(Uuid::now_v7()),
        };
        let fields = [
            ("vectors.chunks", "embedding_sealed"),
            ("vectors.notes", "embedding_sealed"),
            ("user_settings", "instructions"),
            ("chats", "title"),
            ("chats", "instructions"),
            ("chats", "tags"),
            ("chats", "past_answers"),
            ("chats", "past_calls"),
            ("messages", "parts"),
            ("messages", "provider_state"),
            ("messages", "details"),
            ("messages", "error"),
            ("messages", "text_content"),
            ("chat_summaries", "model"),
            ("chat_summaries", "summary"),
            ("turn_contexts", "system"),
            ("turn_contexts", "summary"),
            ("turn_contexts", "tools"),
            ("turn_contexts", "files"),
            ("personas", "name"),
            ("personas", "icon"),
            ("personas", "purpose"),
            ("personas", "instructions"),
            ("memories", "content"),
            ("schedules", "name"),
            ("schedules", "cron"),
            ("schedules", "timezone"),
            ("schedules", "prompt"),
            ("schedules", "last_error"),
            ("schedules", "disabled_reason"),
            ("tool_servers", "name"),
            ("tool_servers", "slug"),
            ("tool_servers", "url"),
            ("tool_servers", "command"),
            ("tool_servers", "args"),
            ("tool_servers", "cwd"),
            ("tool_servers", "device"),
            ("tool_servers", "oauth_client_id"),
            ("tool_servers", "oauth_client_issuer"),
            ("tool_servers", "protocol_version"),
            ("tool_servers", "tool_modes"),
            ("tool_servers", "tools_cached"),
            ("plugin_sources", "url"),
            ("plugin_sources", "revision"),
            ("plugin_sources", "name"),
            ("plugin_sources", "error"),
            ("plugin_sources", "catalogs"),
            ("plugins", "url"),
            ("plugins", "revision"),
            ("plugins", "key"),
            ("plugins", "name"),
            ("plugins", "description"),
            ("plugins", "version"),
            ("plugins", "location"),
            ("plugins", "content"),
            ("plugins", "module"),
            ("plugin_modules", "file"),
            ("tool_servers", "headers_sealed"),
            ("tool_servers", "env_sealed"),
            ("tool_servers", "oauth_tokens_sealed"),
            ("tool_servers", "oauth_client_secret_sealed"),
            ("tool_server_credentials", "headers_sealed"),
            ("tool_server_credentials", "oauth_tokens_sealed"),
            ("oauth_flows", "sealed"),
        ];
        assert_eq!(fields.len(), SERVER_FIELDS.len());
        for (table, column) in fields {
            let at = SealContext {
                table,
                column,
                ..context
            };
            let original = old.seal(b"fixture", &at).unwrap();
            assert_eq!(both.open(&original, &at).unwrap().expose(), b"fixture");
            assert!(new.open(&original, &at).is_err());
            let fresh = both.seal(b"updated", &at).unwrap();
            assert_eq!(new.open(&fresh, &at).unwrap().expose(), b"updated");
            assert!(old.open(&fresh, &at).is_err());
            for other in [
                SealContext {
                    user_id: UserId::new(Uuid::now_v7()),
                    ..at
                },
                SealContext {
                    row_id: Uuid::now_v7(),
                    ..at
                },
                if at == context {
                    SealContext {
                        table: "tool_server_credentials",
                        ..context
                    }
                } else {
                    context
                },
            ] {
                assert_eq!(
                    both.open(&fresh, &other).unwrap_err().code(),
                    copilot_core::SECRET_UNREADABLE
                );
            }
        }
        let unknown = SealContext {
            column: "other",
            ..context
        };
        assert!(both.seal(b"fixture", &unknown).is_err());
    }

    fn principal(role: Role) -> Principal {
        Principal::new(
            rsauth::UserId::from(Uuid::now_v7()),
            Username::new("alice").expect("valid username"),
            role,
            SessionId::generate(),
        )
    }

    #[tokio::test]
    async fn the_purge_task_stops_on_shutdown() {
        let shutdown = CancellationToken::new();
        let task = testing::identity().await.purge(shutdown.clone());
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("stops promptly")
            .expect("no panic");
    }

    #[test]
    fn only_administrators_act_as_admins() {
        let admin = principal(Role::Administrator);
        let caller = actor(&admin);
        assert!(caller.is_admin);
        assert_eq!(caller.user_id, UserId::new(admin.user_id.as_uuid()));
        assert!(
            !actor(&principal(Role::Manager)).is_admin,
            "manager acts as a user"
        );
        assert!(!actor(&principal(Role::User)).is_admin);
    }

    #[tokio::test]
    async fn caller_without_a_guard_is_a_wiring_mistake() {
        let (mut parts, ()) = Request::new(()).into_parts();
        let error = Caller::from_request_parts(&mut parts, &())
            .await
            .expect_err("no guard ran");
        let HttpError::Domain(error) = error else {
            panic!("a domain error");
        };
        assert_eq!(error.to_string(), "api.caller.missing");
        assert_eq!(status_code(&error), StatusCode::INTERNAL_SERVER_ERROR);
    }

    fn mapped(error: AuthError) -> (StatusCode, ErrorResponse) {
        let error = to_domain(error);
        (status_code(&error), format_error(&error))
    }

    #[test]
    fn maps_sign_in_failures_to_401_with_their_code() {
        let (status, body) = mapped(AuthError::InvalidCredentials);
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body.code.as_deref(), Some("INVALID_CREDENTIALS"));
        assert_eq!(body.error, "Invalid username or password.");

        let (status, body) = mapped(AuthError::Unauthorized);
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body.code.as_deref(), Some("UNAUTHORIZED"));
    }

    #[test]
    fn maps_refusals_to_403() {
        for error in [
            AuthError::forbidden(AuthError::FORBIDDEN),
            AuthError::SetupRequired,
            AuthError::RegistrationClosed,
        ] {
            let message = error.to_string();
            let (status, body) = mapped(error);
            assert_eq!(status, StatusCode::FORBIDDEN);
            assert_eq!(body.error, message);
        }
    }

    #[test]
    fn keeps_the_invalid_field() {
        let (status, body) = mapped(AuthError::validation("username", "Username is too short."));
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body.field.as_deref(), Some("username"));
        assert_eq!(body.code.as_deref(), Some("VALIDATION_ERROR"));
        assert_eq!(body.error, "Username is too short.");
    }

    #[test]
    fn maps_not_found_to_404_with_the_entity() {
        let (status, body) = mapped(AuthError::not_found("User"));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body.code.as_deref(), Some("ENTITY_NOT_FOUND"));
        assert_eq!(
            body.details
                .as_ref()
                .and_then(|details| details.get("entityName")),
            Some(&Value::from("User"))
        );
    }

    #[test]
    fn keeps_the_code_of_account_rules() {
        for error in [
            AuthError::UsernameTaken,
            AuthError::LastAdministrator,
            AuthError::UserInUse,
        ] {
            let code = error.code();
            let message = error.to_string();
            let (status, body) = mapped(error);
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(body.code.as_deref(), Some(code));
            assert_eq!(body.error, message);
        }
    }

    #[test]
    fn keeps_the_wait_of_rate_limits_and_lockouts() {
        for error in [
            AuthError::RateLimited {
                retry_after_secs: 9,
            },
            AuthError::AccountLocked {
                retry_after_secs: 9,
            },
        ] {
            let code = error.code();
            let message = error.to_string();
            let domain = to_domain(error);
            assert_eq!(domain.code(), code);
            assert_eq!(domain.to_string(), message);
            assert_eq!(domain.retry_after_secs(), Some(9));
            assert_eq!(status_code(&domain), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(
                format_error(&domain).details,
                Some(BTreeMap::from([(
                    "retryAfterSecs".to_owned(),
                    Value::from(9)
                )]))
            );
        }
    }

    #[test]
    fn keeps_the_dotted_key_and_source_of_internal_errors() {
        let error = to_domain(AuthError::internal("rsauth.sessions.insert.failed", "boom"));
        assert_eq!(error.to_string(), "rsauth.sessions.insert.failed");
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("boom")
        );
        let (status, body) = mapped(AuthError::internal("rsauth.sessions.insert.failed", "boom"));
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body.code.as_deref(), Some("INTERNAL_ERROR"));
    }

    #[test]
    fn a_missing_auth_schema_fails_startup_with_its_reason() {
        let error = build_error(BuildError::SchemaOutdated { pending: vec![1] });
        assert_eq!(error.to_string(), "api.auth.start.failed");
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("Auth schema is out of date: run migrations")
        );
        let error = build_error(BuildError::Auth(AuthError::internal(
            "rsauth.users.count.failed",
            "down",
        )));
        assert_eq!(error.to_string(), "rsauth.users.count.failed");
    }

    #[test]
    fn rejects_invalid_auth_variables_by_name() {
        let env = Env::from([
            ("AUTH_SESSION_TTL_DAYS", "0"),
            ("AUTH_SETUP_TOKEN", "short"),
            ("AUTH_REGISTRATION", "maybe"),
            ("AUTH_OPAQUE_SETUP", "opaque-v1:short"),
            ("AUTH_PUBLIC_URL", "copilot.example"),
        ]);
        let mut fields = IdentityConfig::parse(&env).expect_err("invalid");
        fields.sort_unstable();
        assert_eq!(
            fields,
            [
                "AUTH_ENCRYPTION_KEY",
                "AUTH_OPAQUE_SETUP",
                "AUTH_PUBLIC_URL",
                "AUTH_REGISTRATION",
                "AUTH_SESSION_TTL_DAYS",
                "AUTH_SETUP_TOKEN"
            ]
        );
        let public_url = ("AUTH_PUBLIC_URL", "https://copilot.example");
        let env = Env::from([
            public_url,
            ("AUTH_VAULT", "false"),
            ("AUTH_REGISTRATION", "maybe"),
        ]);
        let mut fields = IdentityConfig::parse(&env).expect_err("invalid");
        fields.sort_unstable();
        assert_eq!(
            fields,
            [
                "AUTH_ENCRYPTION_KEY",
                "AUTH_OPAQUE_SETUP",
                "AUTH_REGISTRATION",
                "AUTH_VAULT"
            ]
        );
        let setup = opaque_setup();
        let env = Env::from([
            public_url,
            ("AUTH_VAULT", "false"),
            ("AUTH_OPAQUE_SETUP", setup.as_str()),
            ("AUTH_ENCRYPTION_KEY", testing::ENCRYPTION_KEY),
        ]);
        let fields = IdentityConfig::parse(&env).expect_err("cannot be turned off");
        assert_eq!(fields, ["AUTH_VAULT"]);
        let env = Env::from([
            public_url,
            ("AUTH_REGISTRATION", "open"),
            ("AUTH_OPAQUE_SETUP", setup.as_str()),
            ("AUTH_ENCRYPTION_KEY", testing::ENCRYPTION_KEY),
        ]);
        assert!(IdentityConfig::parse(&env).is_ok());
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn rotation_checks_optional_vectors_even_without_search(pool: DbPool) {
        copilot_database::operations::migrate::run(&pool)
            .await
            .unwrap();
        let old = testing::config().cipher();
        let next = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
        let both = testing::with_keys(next, Some(testing::ENCRYPTION_KEY));
        let current = testing::with_keys(next, None).cipher();
        both.reseal(&pool).await.expect("absent schema");
        sqlx::query("CREATE SCHEMA vectors")
            .execute(&pool)
            .await
            .unwrap();
        assert!(both.reseal(&pool).await.is_err(), "missing tables");
        let account = UserId::new(Uuid::now_v7());
        let mut contexts = Vec::new();
        for (table, key) in [("vectors.chunks", "id"), ("vectors.notes", "note_id")] {
            let at = SealContext {
                table,
                column: "embedding_sealed",
                user_id: account,
                row_id: Uuid::now_v7(),
            };
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "CREATE TABLE {table} ({key} uuid PRIMARY KEY, user_id uuid NOT NULL, embedding_sealed bytea)"
            ))).execute(&pool).await.unwrap();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO {table} VALUES ($1, $2, $3)"
            )))
            .bind(at.row_id)
            .bind(account.uuid())
            .bind(old.seal(b"sample", &at).unwrap())
            .execute(&pool)
            .await
            .unwrap();
            contexts.push(at);
        }
        both.reseal(&pool).await.unwrap();
        for at in contexts {
            let stored: Vec<u8> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT embedding_sealed FROM {}",
                at.table
            )))
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(current.open(&stored, &at).unwrap().expose(), b"sample");
        }
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn starts_on_postgres_once_the_auth_schema_is_migrated(pool: DbPool) {
        let error = Identity::start(pool.clone(), &testing::config())
            .await
            .expect_err("no auth schema yet");
        assert_eq!(error.to_string(), "api.auth.start.failed");
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("Auth schema is out of date: run migrations")
        );

        copilot_database::operations::migrate::run(&pool)
            .await
            .expect("migrated");
        let identity = Identity::start(pool.clone(), &testing::config())
            .await
            .expect("started on Postgres");
        let app = crate::helpers::testing::app_on_identity(
            crate::helpers::testing::config(),
            pool,
            identity,
        );

        let token = crate::helpers::testing::register(&app, "admin").await;
        let me = send(
            app.clone(),
            request(Method::GET, "/api/auth/me", Some(&token), None),
        )
        .await;
        assert_eq!(me.status, StatusCode::OK);
        assert_eq!(me.body["data"]["role"], "administrator");

        let signed_in = send(
            app.clone(),
            request(Method::GET, "/api/settings", Some(&token), None),
        )
        .await;
        assert_eq!(signed_in.status, StatusCode::OK, "past the guard");
        let anonymous = send(app, request(Method::GET, "/api/settings", None, None)).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires Postgres; see the local checks in CLAUDE.md"]
    async fn the_directory_resolves_active_accounts_with_the_admin_rule(pool: DbPool) {
        copilot_database::operations::migrate::run(&pool)
            .await
            .expect("migrated");
        let identity = Identity::start(pool.clone(), &testing::config())
            .await
            .expect("started on Postgres");
        let directory = identity.directory();
        let app = crate::helpers::testing::app_on_identity(
            crate::helpers::testing::config(),
            pool.clone(),
            identity,
        );
        let token = crate::helpers::testing::register(&app, "admin").await;
        crate::helpers::testing::other_user(&app, &token, "plain").await;
        crate::helpers::testing::other_user(&app, &token, "gone").await;
        let ids: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, username FROM auth.users")
            .fetch_all(&pool)
            .await
            .unwrap();
        let id = |name: &str| {
            let found = ids.iter().find(|(_, username)| username == name).unwrap();
            UserId::new(found.0)
        };
        sqlx::query("UPDATE auth.users SET disabled_at = now() WHERE username = 'gone'")
            .execute(&pool)
            .await
            .unwrap();

        let missing = UserId::new(Uuid::now_v7());
        let mut active = directory
            .active(&[id("admin"), id("plain"), id("gone"), missing])
            .await
            .unwrap();
        active.sort_by_key(|actor| actor.is_admin);
        assert_eq!(
            active,
            [Actor::user(id("plain")), Actor::admin(id("admin"))],
            "disabled and missing accounts are left out"
        );
        assert!(directory.active(&[]).await.unwrap().is_empty());
    }

    /// Every rsauth use stays in this module, so a library upgrade touches one place.
    #[test]
    fn no_other_module_names_rsauth() {
        fn visit(dir: &Path, offenders: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("source directory") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    visit(&path, offenders);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && !path.ends_with("helpers/auth.rs")
                {
                    let source = std::fs::read_to_string(&path).expect("source file");
                    if source.contains("rsauth::") || source.contains("use rsauth") {
                        offenders.push(path.display().to_string());
                    }
                }
            }
        }
        let mut offenders = Vec::new();
        visit(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut offenders,
        );
        assert!(
            offenders.is_empty(),
            "rsauth used outside helpers/auth.rs: {offenders:?}"
        );
    }
}
