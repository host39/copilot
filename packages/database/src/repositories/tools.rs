//! `ToolServerRepository` on Postgres (`tool_servers`) and `SignInRepository` (`oauth_flows`).
//! A server is at a `url` (Streamable HTTP), runs a program (`command`, `args`, `env_sealed`,
//! `cwd`; stdio), or runs on its owner's computer (`device`); `transport` says which and never
//! changes.
//! Deleting a server cascades to its `persona_tool_servers`, `chat_tool_servers`,
//! `chat_tool_approvals`, and `oauth_flows` rows. Only the user's review clears
//! `tools_review_required`: a listing saved while a settings write was in flight keeps the flag
//! it set, so a changed tool list always asks until the user has seen it. Only `save_sign_in`
//! writes a sign-in: a settings write keeps the stored one unless it leaves `oauth` or changes
//! the URL, so it never undoes a sign-in or a refresh that ran meanwhile.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    Audience, BaseUrl, CredentialMode, DomainError, DomainResult, Location, SignIn, SignInFlow,
    SignInRepository, ToolCache, ToolListing, ToolServer, ToolServerId, ToolServerRepository,
    UserId,
};
use copilot_records::rows::{FlowRow, ServerRow};
use copilot_records::values::text;
use copilot_records::{ToolCacheRecord, modes};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed, json};

const COLUMNS: &str = "created_at, updated_at, tools_fetched_at, oauth_expires_at, id, user_id, \
     enabled, tools_review_required, oauth_refreshable, name, slug, url, approval, headers_sealed, \
     protocol_version, tool_modes, tools_cached, auth_mode, oauth_client_id, \
     oauth_client_secret_sealed, oauth_tokens_sealed, transport, command, env_sealed, cwd, args, \
     oauth_client_issuer, device";

/// [`COLUMNS`] of `tool_servers s`, with the sharing columns and the viewer's (`$1`) own
/// credentials from `tool_server_credentials c`.
fn view_columns() -> String {
    let own: Vec<String> = COLUMNS
        .split(", ")
        .map(|column| format!("s.{}", column.trim()))
        .collect();
    format!(
        "{}, s.audience, s.credentials, $1::uuid AS viewer, c.headers_sealed AS own_headers, \
         c.oauth_tokens_sealed AS own_tokens, c.oauth_expires_at AS own_expires_at, \
         coalesce(c.oauth_refreshable, false) AS own_refreshable",
        own.join(", ")
    )
}

/// `tool_servers s` with the viewer's (`$1`) own credentials.
const VIEW_FROM: &str = "tool_servers s LEFT JOIN tool_server_credentials c \
     ON c.tool_server_id = s.id AND c.user_id = $1";

/// The servers user `$1` may use: their own, and the shared ones granted to them (or shared with
/// everyone).
const USABLE: &str = "(s.user_id = $1 OR (s.shared AND (s.audience = 'everyone' OR EXISTS ( \
     SELECT 1 FROM tool_server_grants g WHERE g.tool_server_id = s.id AND g.user_id = $1))))";

/// What unsharing server `$1` of owner `$2` clears first: its grants, every user's own
/// credentials, and other users' references to it.
const UNSHARE: &[&str] = &[
    "DELETE FROM tool_server_grants WHERE tool_server_id = $1 AND tool_server_owner_id = $2",
    "DELETE FROM tool_server_credentials WHERE tool_server_id = $1 AND tool_server_owner_id = $2",
    "DELETE FROM persona_tool_servers WHERE tool_server_id = $1 AND user_id <> $2",
    "DELETE FROM chat_tool_servers WHERE tool_server_id = $1 AND user_id <> $2",
    "DELETE FROM plugins WHERE tool_server_id = $1 AND user_id <> $2",
    "DELETE FROM chat_tool_approvals WHERE tool_server_id = $1 AND user_id <> $2",
    "DELETE FROM oauth_flows WHERE tool_server_id = $1 AND user_id <> $2",
];

/// The SQL condition that the row's server is where the parameters say: the URL at `$url`, the
/// program's `command`, `args`, `env_sealed`, and `cwd` at `$program` to `$program + 3` (null for
/// the other transport). The sealed environment counts too: a new one may change the tools.
fn same_place(url: usize, program: usize) -> String {
    format!(
        "url IS NOT DISTINCT FROM ${url} AND command IS NOT DISTINCT FROM ${program} \
         AND args IS NOT DISTINCT FROM ${} AND env_sealed IS NOT DISTINCT FROM ${} \
         AND cwd IS NOT DISTINCT FROM ${}",
        program + 1,
        program + 2,
        program + 3,
    )
}

/// A server as one user sees it: [`ServerRow`] with its sharing and that user's own credentials.
#[derive(sqlx::FromRow)]
struct ViewRow {
    #[sqlx(flatten)]
    server: ServerRow,
    audience: Option<String>,
    credentials: String,
    viewer: Uuid,
    own_headers: Option<Vec<u8>>,
    own_tokens: Option<Vec<u8>>,
    own_expires_at: Option<DateTime<Utc>>,
    own_refreshable: bool,
}

impl TryFrom<ViewRow> for ToolServer {
    type Error = DomainError;

    fn try_from(row: ViewRow) -> DomainResult<Self> {
        let audience = row
            .audience
            .as_deref()
            .map(|value| text::<Audience>(value, "database.tool-servers.audience.invalid"))
            .transpose()?;
        let credentials = text::<CredentialMode>(
            &row.credentials,
            "database.tool-servers.credentials.invalid",
        )?;
        let mut parts = ToolServer::try_from(row.server)?.to_parts();
        parts.audience = audience;
        parts.credentials = credentials;
        if audience.is_some() {
            // A shared server keeps no sign-in of its own: the viewer's is theirs.
            parts.viewer = Some(UserId::new(row.viewer));
            parts.own_headers = row.own_headers;
            parts.sign_in = row.own_tokens.map(|sealed| SignIn {
                sealed,
                expires_at: row.own_expires_at,
                refreshable: row.own_refreshable,
            });
        }
        Ok(ToolServer::restore(parts))
    }
}

pub(super) async fn update_settings(
    tx: &mut PgConnection,
    server: &ToolServer,
) -> DomainResult<bool> {
    let fail = || failed("database.tool-servers.update.failed");
    if server.shared() {
        // Every user's own sign-in stays while the mode stays `oauth` at the same URL, and
        // their own headers while it stays `headers` at the same URL.
        sqlx::query(
            "UPDATE tool_server_credentials c SET \
                 oauth_tokens_sealed = CASE WHEN $3 = 'oauth' AND s.url IS NOT DISTINCT FROM $2 \
                   THEN c.oauth_tokens_sealed END, \
                 oauth_expires_at = CASE WHEN $3 = 'oauth' AND s.url IS NOT DISTINCT FROM $2 \
                   THEN c.oauth_expires_at END, \
                 oauth_refreshable = $3 = 'oauth' AND s.url IS NOT DISTINCT FROM $2 \
                   AND c.oauth_refreshable, \
                 headers_sealed = CASE WHEN $3 = 'headers' AND s.url IS NOT DISTINCT FROM $2 \
                   THEN c.headers_sealed END \
                 FROM tool_servers s WHERE s.id = c.tool_server_id AND s.id = $1",
        )
        .bind(server.id().uuid())
        .bind(server.url().map(BaseUrl::as_str))
        .bind(server.auth().as_str())
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
    }
    // Settings can require a review but never clear one. A listing saved since `server`
    // was read keeps its protocol version while the server stays where it was (the
    // same URL, or the same program). The stored sign-in stays while the mode stays `oauth`
    // and the URL the same (a column in an expression is the row's old value). The
    // transport never changes, so a row of the other transport is left alone.
    let client = server.client();
    let stdio = server.stdio();
    let same = same_place(6, 16);
    let sql = format!(
        "UPDATE tool_servers SET updated_at = $3, enabled = $4, name = $5, url = $6, \
             approval = $7, headers_sealed = $8, tool_modes = $9, \
             tools_review_required = tools_review_required OR $10, \
             protocol_version = CASE \
               WHEN tools_fetched_at IS DISTINCT FROM $11 AND ({same}) THEN protocol_version \
               ELSE $12 END, \
             auth_mode = $13, oauth_client_id = $14, oauth_client_secret_sealed = $15, \
             oauth_tokens_sealed = CASE WHEN $13 = 'oauth' AND url = $6 \
               THEN oauth_tokens_sealed END, \
             oauth_expires_at = CASE WHEN $13 = 'oauth' AND url = $6 \
               THEN oauth_expires_at END, \
             oauth_refreshable = $13 = 'oauth' AND url = $6 AND oauth_refreshable, \
             command = $16, args = $17, env_sealed = $18, cwd = $19, \
             oauth_client_issuer = $21, device = $22 \
             WHERE id = $1 AND user_id = $2 AND transport = $20"
    );
    let updated = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(server.id().uuid())
        .bind(server.user_id().uuid())
        .bind(server.updated_at())
        .bind(server.enabled())
        .bind(server.name())
        .bind(server.url().map(BaseUrl::as_str))
        .bind(server.approval().as_str())
        .bind(server.headers_sealed())
        .bind(json(modes(server.tool_modes())))
        .bind(server.review_required())
        .bind(server.cache().map(|cache| cache.fetched_at))
        .bind(server.protocol_version())
        .bind(server.auth().as_str())
        .bind(client.map(|client| client.id.as_str()))
        .bind(client.and_then(|client| client.secret_sealed.as_deref()))
        .bind(stdio.map(|stdio| stdio.command.as_str()))
        .bind(stdio.map(|stdio| stdio.args.as_slice()))
        .bind(stdio.and_then(|stdio| stdio.env_sealed.as_deref()))
        .bind(stdio.map(|stdio| stdio.cwd.as_str()))
        .bind(server.transport().as_str())
        .bind(client.and_then(|client| client.issuer.as_deref()))
        .bind(server.device())
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
    Ok(updated.rows_affected() > 0)
}

#[async_trait]
impl ToolServerRepository for PgStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<ToolServer>> {
        self.views(user, &format!("{USABLE} ORDER BY s.created_at, s.id"))
            .await
    }

    async fn get(&self, user: UserId, id: ToolServerId) -> DomainResult<Option<ToolServer>> {
        self.view(user, id, USABLE).await
    }

    async fn shared(&self, viewer: UserId) -> DomainResult<Vec<ToolServer>> {
        self.views(viewer, "s.shared ORDER BY s.created_at, s.id")
            .await
    }

    async fn get_shared(
        &self,
        viewer: UserId,
        id: ToolServerId,
    ) -> DomainResult<Option<ToolServer>> {
        self.view(viewer, id, "s.shared").await
    }

    async fn take(&self, server: &ToolServer, previous: UserId) -> DomainResult<bool> {
        // `ON UPDATE CASCADE` moves its grants, credentials, and every reference.
        let taken = sqlx::query(
            "UPDATE tool_servers SET user_id = $3, headers_sealed = $4, \
             oauth_client_secret_sealed = $5, env_sealed = $6 \
             WHERE id = $1 AND user_id = $2 AND shared",
        )
        .bind(server.id().uuid())
        .bind(previous.uuid())
        .bind(server.user_id().uuid())
        .bind(server.headers_sealed())
        .bind(
            server
                .client()
                .and_then(|client| client.secret_sealed.as_deref()),
        )
        .bind(server.stdio().and_then(|stdio| stdio.env_sealed.as_deref()))
        .execute(self.pool())
        .await;
        match taken {
            Ok(done) => Ok(done.rows_affected() > 0),
            Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
                Err(DomainError::business_rule(
                    format!(
                        "You already have a tool server with the short name {}: remove it \
                         before you take over this shared server.",
                        server.slug().as_str()
                    ),
                    "TOOL_SERVER_SLUG_TAKEN",
                ))
            }
            Err(error) => Err(failed("database.tool-servers.take.failed")(error)),
        }
    }

    async fn share(
        &self,
        id: ToolServerId,
        audience: Option<Audience>,
        credentials: CredentialMode,
    ) -> DomainResult<()> {
        let fail = || failed("database.tool-servers.share.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let owner: Option<Uuid> =
            sqlx::query_scalar("SELECT user_id FROM tool_servers WHERE id = $1 FOR UPDATE")
                .bind(id.uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(fail())?;
        let Some(owner) = owner else {
            return Ok(());
        };
        let sql = if audience.is_some() {
            // Shared, it keeps no sign-in of its own, nor headers its users enter themselves.
            "UPDATE tool_servers SET shared = true, audience = $2, credentials = $3, \
             oauth_tokens_sealed = NULL, oauth_expires_at = NULL, oauth_refreshable = false, \
             headers_sealed = CASE WHEN $3 = 'per_user' THEN NULL ELSE headers_sealed END \
             WHERE id = $1"
        } else {
            // Other users' references would name a personal server, which the keys refuse:
            // they go first, as a delete would remove them.
            for statement in UNSHARE {
                sqlx::query(*statement)
                    .bind(id.uuid())
                    .bind(owner)
                    .execute(&mut *tx)
                    .await
                    .map_err(fail())?;
            }
            "UPDATE tool_servers SET shared = false, audience = $2, credentials = $3, \
             auth_mode = CASE WHEN auth_mode = 'headers' AND headers_sealed IS NULL \
               THEN 'none' ELSE auth_mode END \
             WHERE id = $1"
        };
        sqlx::query(sql)
            .bind(id.uuid())
            .bind(audience.map(Audience::as_str))
            .bind(credentials.as_str())
            .execute(&mut *tx)
            .await
            .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn save_headers(
        &self,
        user: UserId,
        id: ToolServerId,
        sealed: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let sql = "INSERT INTO tool_server_credentials (created_at, updated_at, tool_server_id, \
             user_id, headers_sealed) \
             SELECT $3, $3, s.id, $1, $4 FROM tool_servers s \
             WHERE s.id = $2 AND s.shared \
             ON CONFLICT (tool_server_id, user_id) DO UPDATE \
             SET headers_sealed = EXCLUDED.headers_sealed, updated_at = EXCLUDED.updated_at";
        let saved = sqlx::query(sql)
            .bind(user.uuid())
            .bind(id.uuid())
            .bind(self.now())
            .bind(sealed)
            .execute(self.pool())
            .await
            .map_err(failed("database.tool-servers.save-headers.failed"))?
            .rows_affected();
        Ok(saved > 0)
    }

    async fn insert(&self, server: &ToolServer) -> DomainResult<()> {
        let cache = server.cache();
        let client = server.client();
        let sign_in = server.sign_in();
        let stdio = server.stdio();
        sqlx::query(
            "INSERT INTO tool_servers (created_at, updated_at, tools_fetched_at, id, user_id, \
             enabled, tools_review_required, name, slug, url, approval, headers_sealed, \
             protocol_version, tool_modes, tools_cached, auth_mode, oauth_client_id, \
             oauth_client_secret_sealed, oauth_tokens_sealed, oauth_expires_at, \
             oauth_refreshable, transport, command, args, env_sealed, cwd, oauth_client_issuer, \
             device) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, \
             $17, $18, $19, $20, $21, $22, $23, $24, $25, $26, $27, $28)",
        )
        .bind(server.created_at())
        .bind(server.updated_at())
        .bind(cache.map(|cache| cache.fetched_at))
        .bind(server.id().uuid())
        .bind(server.user_id().uuid())
        .bind(server.enabled())
        .bind(server.review_required())
        .bind(server.name())
        .bind(server.slug().as_str())
        .bind(server.url().map(BaseUrl::as_str))
        .bind(server.approval().as_str())
        .bind(server.headers_sealed())
        .bind(server.protocol_version())
        .bind(json(modes(server.tool_modes())))
        .bind(cache.map(|cache| json(ToolCacheRecord::from(cache))))
        .bind(server.auth().as_str())
        .bind(client.map(|client| client.id.as_str()))
        .bind(client.and_then(|client| client.secret_sealed.as_deref()))
        .bind(sign_in.map(|sign_in| sign_in.sealed.as_slice()))
        .bind(sign_in.and_then(|sign_in| sign_in.expires_at))
        .bind(sign_in.is_some_and(|sign_in| sign_in.refreshable))
        .bind(server.transport().as_str())
        .bind(stdio.map(|stdio| stdio.command.as_str()))
        .bind(stdio.map(|stdio| stdio.args.as_slice()))
        .bind(stdio.and_then(|stdio| stdio.env_sealed.as_deref()))
        .bind(stdio.map(|stdio| stdio.cwd.as_str()))
        .bind(client.and_then(|client| client.issuer.as_deref()))
        .bind(server.device())
        .execute(self.pool())
        .await
        .map_err(failed("database.tool-servers.insert.failed"))?;
        Ok(())
    }

    async fn update(&self, server: &ToolServer) -> DomainResult<()> {
        let fail = || failed("database.tool-servers.update.failed");
        // The settings and what they end of every user's own credentials, together.
        let mut tx = self.pool().begin().await.map_err(fail())?;
        update_settings(&mut tx, server).await?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn accept_listing(&self, expected: &ToolServer, at: DateTime<Utc>) -> DomainResult<bool> {
        let stdio = expected.stdio();
        let tools = expected
            .cache()
            .map(|cache| json(ToolCacheRecord::from(cache).tools));
        // Compare only the tools inside the cache. A refresh can change both TTL and time.
        let sql = format!(
            "UPDATE tool_servers SET tools_review_required = false, updated_at = $3 \
             WHERE id = $1 AND user_id = $2 AND shared = $4 AND transport = $5 \
             AND device IS NOT DISTINCT FROM $6 AND {} \
             AND (tools_cached IS NOT NULL AND protocol_version IS NOT NULL) = $12 \
             AND tools_cached -> 'tools' IS NOT DISTINCT FROM $13::jsonb",
            same_place(7, 8)
        );
        let updated = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(expected.id().uuid())
            .bind(expected.user_id().uuid())
            .bind(at)
            .bind(expected.shared())
            .bind(expected.transport().as_str())
            .bind(expected.device())
            .bind(expected.url().map(BaseUrl::as_str))
            .bind(stdio.map(|stdio| stdio.command.as_str()))
            .bind(stdio.map(|stdio| stdio.args.as_slice()))
            .bind(stdio.and_then(|stdio| stdio.env_sealed.as_deref()))
            .bind(stdio.map(|stdio| stdio.cwd.as_str()))
            .bind(expected.listed())
            .bind(tools)
            .execute(self.pool())
            .await
            .map_err(failed("database.tool-servers.accept-listing.failed"))?;
        Ok(updated.rows_affected() > 0)
    }

    async fn delete(&self, user: UserId, id: ToolServerId) -> DomainResult<bool> {
        let deleted = sqlx::query("DELETE FROM tool_servers WHERE id = $1 AND user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(self.pool())
            .await
            .map_err(failed("database.tool-servers.delete.failed"))?
            .rows_affected();
        Ok(deleted > 0)
    }

    async fn save_listing(
        &self,
        user: UserId,
        id: ToolServerId,
        location: &Location,
        listing: &ToolListing,
        review_required: bool,
        at: DateTime<Utc>,
    ) -> DomainResult<bool> {
        let record = ToolCacheRecord::from(&ToolCache {
            tools: listing.tools.clone(),
            ttl: listing.ttl,
            fetched_at: at,
        });
        // Never clears the review flag: a URL change or another listing may have set it since
        // the caller read the server. Never stores the list of a URL or program the server no
        // longer has.
        let (url, stdio) = match location {
            Location::Http(url) => (Some(url.as_str()), None),
            Location::Stdio(command) => (None, Some(command)),
            Location::Device(_) | Location::Plugin => (None, None),
        };
        let sql = format!(
            "UPDATE tool_servers SET tools_cached = $3, tools_fetched_at = $4, \
             protocol_version = $5, tools_review_required = tools_review_required OR $6 \
             WHERE id = $1 AND user_id = $2 AND {}",
            same_place(7, 8)
        );
        let saved = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.uuid())
            .bind(user.uuid())
            .bind(json(record))
            .bind(at)
            .bind(&listing.protocol_version)
            .bind(review_required)
            .bind(url)
            .bind(stdio.map(|stdio| stdio.command.as_str()))
            .bind(stdio.map(|stdio| stdio.args.as_slice()))
            .bind(stdio.and_then(|stdio| stdio.env_sealed.as_deref()))
            .bind(stdio.map(|stdio| stdio.cwd.as_str()))
            .execute(self.pool())
            .await
            .map_err(failed("database.tool-servers.save-listing.failed"))?
            .rows_affected();
        Ok(saved > 0)
    }

    async fn save_sign_in(
        &self,
        user: UserId,
        id: ToolServerId,
        url: &BaseUrl,
        sign_in: Option<&SignIn>,
        previous: Option<&[u8]>,
    ) -> DomainResult<bool> {
        // A shared server's sign-in is the user's own, in `tool_server_credentials`.
        let sql = "INSERT INTO tool_server_credentials (created_at, updated_at, tool_server_id, \
             user_id, oauth_tokens_sealed, oauth_expires_at, oauth_refreshable) \
             SELECT $8, $8, s.id, $1, $4, $5, $6 FROM tool_servers s \
             WHERE s.id = $2 AND s.shared AND s.url = $3 AND s.auth_mode = 'oauth' \
               AND ($7::bytea IS NULL OR EXISTS (SELECT 1 FROM tool_server_credentials o \
                 WHERE o.tool_server_id = s.id AND o.user_id = $1 \
                   AND o.oauth_tokens_sealed = $7)) \
             ON CONFLICT (tool_server_id, user_id) DO UPDATE \
             SET oauth_tokens_sealed = EXCLUDED.oauth_tokens_sealed, \
               oauth_expires_at = EXCLUDED.oauth_expires_at, \
               oauth_refreshable = EXCLUDED.oauth_refreshable, \
               updated_at = EXCLUDED.updated_at \
             WHERE $7::bytea IS NULL OR tool_server_credentials.oauth_tokens_sealed = $7";
        let own = sqlx::query(sql)
            .bind(user.uuid())
            .bind(id.uuid())
            .bind(url.as_str())
            .bind(sign_in.map(|sign_in| sign_in.sealed.as_slice()))
            .bind(sign_in.and_then(|sign_in| sign_in.expires_at))
            .bind(sign_in.is_some_and(|sign_in| sign_in.refreshable))
            .bind(previous)
            .bind(self.now())
            .execute(self.pool())
            .await
            .map_err(failed("database.tool-servers.save-sign-in.failed"))?
            .rows_affected();
        if own > 0 {
            return Ok(true);
        }
        let saved = sqlx::query(
            "UPDATE tool_servers SET oauth_tokens_sealed = $4, oauth_expires_at = $5, \
             oauth_refreshable = $6 \
             WHERE id = $1 AND user_id = $2 AND url = $3 AND auth_mode = 'oauth' AND NOT shared \
               AND ($7::bytea IS NULL OR oauth_tokens_sealed = $7)",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(url.as_str())
        .bind(sign_in.map(|sign_in| sign_in.sealed.as_slice()))
        .bind(sign_in.and_then(|sign_in| sign_in.expires_at))
        .bind(sign_in.is_some_and(|sign_in| sign_in.refreshable))
        .bind(previous)
        .execute(self.pool())
        .await
        .map_err(failed("database.tool-servers.save-sign-in.failed"))?
        .rows_affected();
        Ok(saved > 0)
    }

    async fn bind_client(
        &self,
        user: UserId,
        id: ToolServerId,
        client_id: &str,
        issuer: &str,
    ) -> DomainResult<bool> {
        let bound = sqlx::query(
            "UPDATE tool_servers SET oauth_client_issuer = $4 \
             WHERE id = $1 AND user_id = $2 AND auth_mode = 'oauth' AND oauth_client_id = $3 \
               AND oauth_client_issuer IS NULL",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(client_id)
        .bind(issuer)
        .execute(self.pool())
        .await
        .map_err(failed("database.tool-servers.bind-client.failed"))?
        .rows_affected();
        Ok(bound > 0)
    }

    async fn stale(&self, user: UserId, id: ToolServerId) -> DomainResult<()> {
        // A `ttl_ms` of 0 expires the list now; `tools_fetched_at` keeps telling when it came.
        sqlx::query(
            "UPDATE tool_servers SET tools_cached = jsonb_set(tools_cached, '{ttl_ms}', '0') \
             WHERE id = $1 AND user_id = $2 AND tools_cached IS NOT NULL",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .execute(self.pool())
        .await
        .map_err(failed("database.tool-servers.stale.failed"))?;
        Ok(())
    }
}

const FLOW_COLUMNS: &str = "created_at, expires_at, id, user_id, tool_server_id, state_hash, sealed, confirm_hash, \
     attempts";

#[async_trait]
impl SignInRepository for PgStore {
    async fn insert(&self, flow: &SignInFlow) -> DomainResult<()> {
        let mut transaction = self
            .pool()
            .begin()
            .await
            .map_err(failed("database.oauth-flows.insert.failed"))?;
        sqlx::query("DELETE FROM oauth_flows WHERE expires_at <= $1")
            .bind(flow.created_at)
            .execute(&mut *transaction)
            .await
            .map_err(failed("database.oauth-flows.purge.failed"))?;
        // The keys only accept a server of `user_id` or a shared one; a new flow of the server
        // and user replaces the one that never came back (or was never confirmed).
        sqlx::query(
            "INSERT INTO oauth_flows (created_at, expires_at, id, user_id, tool_server_id, \
             state_hash, sealed, confirm_hash, attempts) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             ON CONFLICT (tool_server_id, user_id) DO UPDATE SET created_at = EXCLUDED.created_at, \
             expires_at = EXCLUDED.expires_at, id = EXCLUDED.id, \
             state_hash = EXCLUDED.state_hash, sealed = EXCLUDED.sealed, \
             confirm_hash = EXCLUDED.confirm_hash, attempts = EXCLUDED.attempts \
             WHERE oauth_flows.user_id = EXCLUDED.user_id",
        )
        .bind(flow.created_at)
        .bind(flow.expires_at)
        .bind(flow.id)
        .bind(flow.user_id.uuid())
        .bind(flow.server_id.uuid())
        .bind(&flow.state_hash)
        .bind(&flow.sealed)
        .bind(flow.confirm_hash.as_deref())
        .bind(i32::try_from(flow.attempts).unwrap_or(i32::MAX))
        .execute(&mut *transaction)
        .await
        .map_err(failed("database.oauth-flows.insert.failed"))?;
        transaction
            .commit()
            .await
            .map_err(failed("database.oauth-flows.insert.failed"))
    }

    async fn take(&self, state_hash: &[u8]) -> DomainResult<Option<SignInFlow>> {
        let sql = format!(
            "DELETE FROM oauth_flows WHERE state_hash = $1 AND confirm_hash IS NULL \
             RETURNING {FLOW_COLUMNS}"
        );
        let row: Option<FlowRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(state_hash)
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.oauth-flows.take.failed"))?;
        Ok(row.map(SignInFlow::from))
    }

    async fn held(&self, user: UserId, server: ToolServerId) -> DomainResult<Option<SignInFlow>> {
        let sql = format!(
            "SELECT {FLOW_COLUMNS} FROM oauth_flows \
             WHERE user_id = $1 AND tool_server_id = $2 AND confirm_hash IS NOT NULL"
        );
        let row: Option<FlowRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user.uuid())
            .bind(server.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.oauth-flows.held.failed"))?;
        Ok(row.map(SignInFlow::from))
    }

    async fn attempt(&self, id: Uuid) -> DomainResult<u32> {
        let attempts: Option<i32> = sqlx::query_scalar(
            "UPDATE oauth_flows SET attempts = attempts + 1 WHERE id = $1 RETURNING attempts",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(failed("database.oauth-flows.attempt.failed"))?;
        Ok(attempts
            .and_then(|count| u32::try_from(count).ok())
            .unwrap_or(0))
    }

    async fn remove(&self, id: Uuid) -> DomainResult<bool> {
        let removed = sqlx::query("DELETE FROM oauth_flows WHERE id = $1")
            .bind(id)
            .execute(self.pool())
            .await
            .map_err(failed("database.oauth-flows.remove.failed"))?
            .rows_affected();
        Ok(removed > 0)
    }
}

impl PgStore {
    /// The servers `viewer` (`$1`) sees under `filter` (a condition on `s`, with its order).
    async fn views(&self, viewer: UserId, filter: &str) -> DomainResult<Vec<ToolServer>> {
        let sql = format!("SELECT {} FROM {VIEW_FROM} WHERE {filter}", view_columns());
        let rows: Vec<ViewRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(viewer.uuid())
            .fetch_all(self.pool())
            .await
            .map_err(failed("database.tool-servers.list.failed"))?;
        rows.into_iter().map(ToolServer::try_from).collect()
    }

    /// Server `id` (`$2`) as `viewer` (`$1`) sees it, under `filter` (a condition on `s`).
    async fn view(
        &self,
        viewer: UserId,
        id: ToolServerId,
        filter: &str,
    ) -> DomainResult<Option<ToolServer>> {
        let sql = format!(
            "SELECT {} FROM {VIEW_FROM} WHERE s.id = $2 AND {filter}",
            view_columns()
        );
        let row: Option<ViewRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(viewer.uuid())
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed("database.tool-servers.get.failed"))?;
        row.map(ToolServer::try_from).transpose()
    }
}
