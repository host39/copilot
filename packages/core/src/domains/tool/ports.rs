//! Tool server persistence ports.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domains::access::{Audience, CredentialMode};
use crate::domains::tool::auth::{SignIn, SignInFlow};
use crate::domains::tool::entities::{Location, ToolServer};
use crate::ports::tool_host::ToolListing;
use crate::shared::base_url::BaseUrl;
use crate::shared::errors::DomainResult;
use crate::shared::ids::{ToolServerId, UserId};

/// Tool servers. `list` and `get` return what a user may use: their own servers and the shared
/// ones granted to them (or shared with everyone), each shared one read for that user
/// (`ToolServer::viewer`) with the user's own sign-in and credentials. Writes that name a user
/// write that user's view: a shared server's own settings through its owner, a sign-in or own
/// headers as the user's own.
#[async_trait]
pub trait ToolServerRepository: Send + Sync {
    /// The user's servers and the shared ones they may use, oldest first.
    async fn list(&self, user: UserId) -> DomainResult<Vec<ToolServer>>;
    /// One of [`ToolServerRepository::list`].
    async fn get(&self, user: UserId, id: ToolServerId) -> DomainResult<Option<ToolServer>>;
    /// Every shared server, oldest first, read for `viewer` (administrators manage them all).
    async fn shared(&self, viewer: UserId) -> DomainResult<Vec<ToolServer>>;
    /// A shared server, whoever may use it, read for `viewer`.
    async fn get_shared(
        &self,
        viewer: UserId,
        id: ToolServerId,
    ) -> DomainResult<Option<ToolServer>>;
    /// Writes a shared server that `previous` owned with its new owner and secrets
    /// (`ToolServer::with_owner`); every reference follows. `false`, with nothing stored, when
    /// it is no longer shared or `previous`'s.
    async fn take(&self, server: &ToolServer, previous: UserId) -> DomainResult<bool>;
    /// Shares the server with `audience` and `credentials`, or stops sharing it (`None`). Shared,
    /// it keeps no sign-in of its own, nor its own headers with `PerUser` credentials. Unshared,
    /// its grants and every user's own credentials and sign-ins are deleted, and it leaves every
    /// other user's personas, chats, and approvals, in one transaction.
    async fn share(
        &self,
        id: ToolServerId,
        audience: Option<Audience>,
        credentials: CredentialMode,
    ) -> DomainResult<()>;
    /// Stores or clears `user`'s own bearer token and headers of a shared server (the service
    /// checks that `user` may use or manage it). `false`, with nothing stored, when no such
    /// server is shared.
    async fn save_headers(
        &self,
        user: UserId,
        id: ToolServerId,
        sealed: Option<&[u8]>,
    ) -> DomainResult<bool>;
    /// `UNIQUE (user_id, slug)`: the service picks a free slug first.
    async fn insert(&self, server: &ToolServer) -> DomainResult<()>;
    /// Writes the owner's settings: name, URL or stdio program (the transport never changes),
    /// credentials (headers, auth mode, the OAuth client), approval, tool modes, enabled,
    /// protocol version, and any new requirement to review the tools. Clearing it requires
    /// `accept_listing` or installing a reviewed plugin listing. The slug never changes. It never stores a sign-in
    /// ([`ToolServerRepository::save_sign_in`] does): it
    /// clears the stored one when the new auth mode is not `oauth` or the URL changes, and keeps
    /// it otherwise, so a settings save never undoes a sign-in or a refresh that ran meanwhile.
    /// On a shared server the same changes clear every user's own sign-in, and a new URL or a
    /// mode other than `headers` clears every user's own headers too.
    async fn update(&self, server: &ToolServer) -> DomainResult<()>;
    /// Clears the review flag and updates the modification time only if the owner, sharing
    /// status, location and tools still match `expected`. Compare and write atomically, ignoring
    /// cache TTL and fetch time. A mismatch returns `false` and changes nothing.
    async fn accept_listing(&self, expected: &ToolServer, at: DateTime<Utc>) -> DomainResult<bool>;
    /// Cascades to the `persona_tool_servers` and `chat_tool_servers` rows. `false` when the
    /// user has no such server.
    async fn delete(&self, user: UserId, id: ToolServerId) -> DomainResult<bool>;
    /// Stores a `tools/list` result of the server at `location`: `tools_cached` (with `ttlMs`),
    /// `tools_fetched_at = at`, `protocol_version`, and `tools_review_required`. Stores nothing
    /// and returns `false` when the server is no longer at `location` (the user changed its URL,
    /// or its stdio program, arguments, sealed environment, or directory, while the list was
    /// fetched, so the list belongs to the old one) or the user has no such server.
    async fn save_listing(
        &self,
        user: UserId,
        id: ToolServerId,
        location: &Location,
        listing: &ToolListing,
        review_required: bool,
        at: DateTime<Utc>,
    ) -> DomainResult<bool>;
    /// Stores `sign_in`, or clears it with `None`, when the server still has `url` and the auth
    /// mode `oauth`, and, with `previous`, still holds exactly that sealed sign-in (so two
    /// refreshes never both write). `false`, with nothing stored, otherwise. On a shared server
    /// the sign-in is `user`'s own (the service checks that `user` may use or manage it).
    async fn save_sign_in(
        &self,
        user: UserId,
        id: ToolServerId,
        url: &BaseUrl,
        sign_in: Option<&SignIn>,
        previous: Option<&[u8]>,
    ) -> DomainResult<bool>;
    /// Binds the server's pre-registered client to `issuer` (`oauth_client_issuer`) when the
    /// server is in `oauth` mode, still has the client `client_id`, and the client is not bound
    /// yet. `false`, with nothing stored, otherwise.
    async fn bind_client(
        &self,
        user: UserId,
        id: ToolServerId,
        client_id: &str,
        issuer: &str,
    ) -> DomainResult<bool>;
    /// Marks the stored tool list expired (its `ttlMs` becomes 0; `tools_fetched_at` stays), so
    /// the next turn lists the server again and keeps the old list only if that fails. Nothing
    /// happens when the server has no list or the user has no such server.
    async fn stale(&self, user: UserId, id: ToolServerId) -> DomainResult<()>;
}

/// Sign-ins in progress (`oauth_flows`).
#[async_trait]
pub trait SignInRepository: Send + Sync {
    /// Stores `flow`, replacing any other flow of the same server, and deletes expired flows.
    async fn insert(&self, flow: &SignInFlow) -> DomainResult<()>;
    /// Removes and returns the waiting flow (no `confirm_hash`) whose `state_hash` matches, so a
    /// `state` works at most once. Expired flows are returned too; the caller checks
    /// `expires_at`.
    async fn take(&self, state_hash: &[u8]) -> DomainResult<Option<SignInFlow>>;
    /// The user's held flow of the server (one with a `confirm_hash`), expired or not.
    async fn held(&self, user: UserId, server: ToolServerId) -> DomainResult<Option<SignInFlow>>;
    /// Counts a confirmation try against the flow and returns the count, this one included (0
    /// when the flow is gone).
    async fn attempt(&self, id: Uuid) -> DomainResult<u32>;
    /// Deletes the flow; `false` when it was gone already (another request used it).
    async fn remove(&self, id: Uuid) -> DomainResult<bool>;
    /// Brings in what other copies of the data know before a token is renewed: a refresh token
    /// often works once. Never fails, since a token can be renewed without them.
    async fn catch_up(&self) {}
}
