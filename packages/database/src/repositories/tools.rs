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
    Audience, AuthMode, BaseUrl, CredentialMode, DomainError, DomainResult, Location, SignIn,
    SignInFlow, SignInRepository, ToolCache, ToolListing, ToolServer, ToolServerId,
    ToolServerRepository, UserId,
};
use copilot_records::ToolCacheRecord;
use copilot_records::rows::{FlowRow, ServerRow};
use copilot_records::values::text;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::repositories::store::{PgStore, failed};
use crate::repositories::tool_identity;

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

type StoredServerRow = ServerRow<Vec<u8>, Vec<u8>, Vec<u8>>;

fn open_tool_server(store: &PgStore, row: StoredServerRow) -> DomainResult<ServerRow> {
    let fields = store.content(UserId::new(row.user_id), "tool_servers", row.id);
    Ok(ServerRow {
        name: fields.open("name", &row.name)?,
        slug: fields.open("slug", &row.slug)?,
        url: row
            .url
            .map(|value| fields.open("url", &value))
            .transpose()?,
        command: row
            .command
            .map(|value| fields.open("command", &value))
            .transpose()?,
        args: row
            .args
            .map(|value| fields.open_json("args", &value))
            .transpose()?,
        cwd: row
            .cwd
            .map(|value| fields.open("cwd", &value))
            .transpose()?,
        device: row
            .device
            .map(|value| fields.open("device", &value))
            .transpose()?,
        oauth_client_id: row
            .oauth_client_id
            .map(|value| fields.open("oauth_client_id", &value))
            .transpose()?,
        oauth_client_issuer: row
            .oauth_client_issuer
            .map(|value| fields.open("oauth_client_issuer", &value))
            .transpose()?,
        protocol_version: row
            .protocol_version
            .map(|value| fields.open("protocol_version", &value))
            .transpose()?,
        tool_modes: fields.open_json("tool_modes", &row.tool_modes)?,
        tools_cached: row
            .tools_cached
            .map(|value| fields.open_json("tools_cached", &value))
            .transpose()?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        tools_fetched_at: row.tools_fetched_at,
        oauth_expires_at: row.oauth_expires_at,
        id: row.id,
        user_id: row.user_id,
        enabled: row.enabled,
        tools_review_required: row.tools_review_required,
        oauth_refreshable: row.oauth_refreshable,
        approval: row.approval,
        headers_sealed: row.headers_sealed,
        auth_mode: row.auth_mode,
        oauth_client_secret_sealed: row.oauth_client_secret_sealed,
        oauth_tokens_sealed: row.oauth_tokens_sealed,
        transport: row.transport,
        env_sealed: row.env_sealed,
    })
}

fn seal_tool_server(store: &PgStore, row: ServerRow) -> DomainResult<StoredServerRow> {
    let fields = store.content(UserId::new(row.user_id), "tool_servers", row.id);
    Ok(ServerRow {
        name: fields.seal("name", &row.name)?,
        slug: fields.seal("slug", &row.slug)?,
        url: row
            .url
            .map(|value| fields.seal("url", &value))
            .transpose()?,
        command: row
            .command
            .map(|value| fields.seal("command", &value))
            .transpose()?,
        args: row
            .args
            .map(|value| fields.seal_json("args", &value))
            .transpose()?,
        cwd: row
            .cwd
            .map(|value| fields.seal("cwd", &value))
            .transpose()?,
        device: row
            .device
            .map(|value| fields.seal("device", &value))
            .transpose()?,
        oauth_client_id: row
            .oauth_client_id
            .map(|value| fields.seal("oauth_client_id", &value))
            .transpose()?,
        oauth_client_issuer: row
            .oauth_client_issuer
            .map(|value| fields.seal("oauth_client_issuer", &value))
            .transpose()?,
        protocol_version: row
            .protocol_version
            .map(|value| fields.seal("protocol_version", &value))
            .transpose()?,
        tool_modes: fields.seal_json("tool_modes", &row.tool_modes)?,
        tools_cached: row
            .tools_cached
            .map(|value| fields.seal_json("tools_cached", &value))
            .transpose()?,
        created_at: row.created_at,
        updated_at: row.updated_at,
        tools_fetched_at: row.tools_fetched_at,
        oauth_expires_at: row.oauth_expires_at,
        id: row.id,
        user_id: row.user_id,
        enabled: row.enabled,
        tools_review_required: row.tools_review_required,
        oauth_refreshable: row.oauth_refreshable,
        approval: row.approval,
        headers_sealed: row.headers_sealed,
        auth_mode: row.auth_mode,
        oauth_client_secret_sealed: row.oauth_client_secret_sealed,
        oauth_tokens_sealed: row.oauth_tokens_sealed,
        transport: row.transport,
        env_sealed: row.env_sealed,
    })
}

/// A server as one user sees it: [`ServerRow`] with its sharing and that user's own credentials.
#[derive(sqlx::FromRow)]
struct ViewRow {
    #[sqlx(flatten)]
    server: StoredServerRow,
    audience: Option<String>,
    credentials: String,
    viewer: Uuid,
    own_headers: Option<Vec<u8>>,
    own_tokens: Option<Vec<u8>>,
    own_expires_at: Option<DateTime<Utc>>,
    own_refreshable: bool,
}

impl ViewRow {
    fn open(self, store: &PgStore) -> DomainResult<ToolServer> {
        let row = self;
        let audience = row
            .audience
            .as_deref()
            .map(|value| text::<Audience>(value, "database.tool-servers.audience.invalid"))
            .transpose()?;
        let credentials = text::<CredentialMode>(
            &row.credentials,
            "database.tool-servers.credentials.invalid",
        )?;
        let mut parts = ToolServer::try_from(open_tool_server(store, row.server)?)?.to_parts();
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

/// Recheck the authoritative, owner-scoped location and listing under a write lock.
/// The one viewer-scoped operation is saving that viewer's sign-in on a shared server.
async fn locked(
    store: &PgStore,
    tx: &mut PgConnection,
    viewer: UserId,
    id: ToolServerId,
    scope: &'static str,
) -> DomainResult<Option<ToolServer>> {
    let sql = format!(
        "SELECT {} FROM {VIEW_FROM} WHERE s.id = $2 AND {scope} FOR UPDATE OF s",
        view_columns()
    );
    let row: Option<ViewRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(viewer.uuid())
        .bind(id.uuid())
        .fetch_optional(tx)
        .await
        .map_err(failed("database.tool-servers.lock.failed"))?;
    row.map(|row| row.open(store)).transpose()
}

const OWNED: &str = "s.user_id = $1";

pub(super) async fn update_settings(
    store: &PgStore,
    tx: &mut PgConnection,
    server: &ToolServer,
) -> DomainResult<bool> {
    let fail = || failed("database.tool-servers.update.failed");
    let Some(stored) = locked(store, tx, server.user_id(), server.id(), OWNED).await? else {
        return Ok(false);
    };
    if stored.transport() != server.transport() || stored.shared() != server.shared() {
        return Ok(false);
    }
    let same_url = server.url() == stored.url();
    let keep_oauth = same_url && server.auth() == AuthMode::OAuth;
    if stored.shared() {
        sqlx::query(
            "UPDATE tool_server_credentials SET \
                 oauth_tokens_sealed = CASE WHEN $2 THEN oauth_tokens_sealed END, \
                 oauth_expires_at = CASE WHEN $2 THEN oauth_expires_at END, \
                 oauth_refreshable = $2 AND oauth_refreshable, \
                 headers_sealed = CASE WHEN $3 THEN headers_sealed END \
                 WHERE tool_server_id = $1 AND tool_server_owner_id = $4",
        )
        .bind(server.id().uuid())
        .bind(keep_oauth)
        .bind(same_url && server.auth() == AuthMode::Headers)
        .bind(server.user_id().uuid())
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
    }
    // Never clear a pending review or overwrite a more recent listing or sign-in.
    let row = seal_tool_server(store, ServerRow::from(server))?;
    let updated = sqlx::query(
        "UPDATE tool_servers SET updated_at = $3, enabled = $4, name = $5, url = $6, \
             approval = $7, headers_sealed = $8, tool_modes = $9, \
             tools_review_required = tools_review_required OR $10, \
             protocol_version = CASE \
               WHEN tools_fetched_at IS DISTINCT FROM $11 AND $20 THEN protocol_version \
               ELSE $12 END, \
             auth_mode = $13, oauth_client_id = $14, oauth_client_secret_sealed = $15, \
             oauth_tokens_sealed = CASE WHEN $23 THEN oauth_tokens_sealed END, \
             oauth_expires_at = CASE WHEN $23 THEN oauth_expires_at END, \
             oauth_refreshable = $23 AND oauth_refreshable, \
             command = $16, args = $17, env_sealed = $18, cwd = $19, \
             oauth_client_issuer = $21, device = $22 \
             WHERE id = $1 AND user_id = $2",
    )
    .bind(row.id)
    .bind(row.user_id)
    .bind(row.updated_at)
    .bind(row.enabled)
    .bind(row.name)
    .bind(row.url)
    .bind(row.approval)
    .bind(row.headers_sealed)
    .bind(row.tool_modes)
    .bind(row.tools_review_required)
    .bind(row.tools_fetched_at)
    .bind(row.protocol_version)
    .bind(row.auth_mode)
    .bind(row.oauth_client_id)
    .bind(row.oauth_client_secret_sealed)
    .bind(row.command)
    .bind(row.args)
    .bind(row.env_sealed)
    .bind(row.cwd)
    .bind(stored.location() == server.location())
    .bind(row.oauth_client_issuer)
    .bind(row.device)
    .bind(keep_oauth)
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
        let fail = || failed("database.tool-servers.take.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let owner = server.user_id();
        tool_identity::lock(&mut tx, owner).await?;
        let Some(stored) = locked(self, &mut tx, previous, server.id(), OWNED).await? else {
            return Ok(false);
        };
        if !stored.shared()
            || stored.updated_at() != server.updated_at()
            || stored.url() != server.url()
        {
            return Ok(false);
        }
        // Keep the locked listing and settings. Core has already resealed the three
        // owner credentials for the new administrator. Viewer credentials do not move.
        let mut current = ServerRow::from(&stored);
        current.user_id = owner.uuid();
        let row = seal_tool_server(self, current)?;
        sqlx::query(
            "UPDATE tool_servers SET user_id = $3, headers_sealed = $4, \
             oauth_client_secret_sealed = $5, env_sealed = $6, name = $7, slug = $8, url = $9, \
             command = $10, args = $11, cwd = $12, device = $13, oauth_client_id = $14, \
             oauth_client_issuer = $15, protocol_version = $16, tool_modes = $17, tools_cached = $18 \
             WHERE id = $1 AND user_id = $2 AND shared",
        )
        .bind(row.id)
        .bind(previous.uuid())
        .bind(row.user_id)
        .bind(server.headers_sealed())
        .bind(server.client().and_then(|client| client.secret_sealed.as_deref()))
        .bind(server.stdio().and_then(|stdio| stdio.env_sealed.as_deref()))
        .bind(row.name)
        .bind(row.slug)
        .bind(row.url)
        .bind(row.command)
        .bind(row.args)
        .bind(row.cwd)
        .bind(row.device)
        .bind(row.oauth_client_id)
        .bind(row.oauth_client_issuer)
        .bind(row.protocol_version)
        .bind(row.tool_modes)
        .bind(row.tools_cached)
        .execute(&mut *tx)
        .await.map_err(fail())?;
        if !tool_identity::slugs(self, &mut tx, owner).await? {
            return Err(DomainError::business_rule(
                format!(
                    "You already have a tool server with the short name {}: remove it \
                         before you take over this shared server.",
                    stored.slug().as_str()
                ),
                "TOOL_SERVER_SLUG_TAKEN",
            ));
        }
        tx.commit().await.map_err(fail())?;
        Ok(true)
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
        let fail = || failed("database.tool-servers.insert.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        tool_identity::lock(&mut tx, server.user_id()).await?;
        let row = seal_tool_server(self, ServerRow::from(server))?;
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
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(row.tools_fetched_at)
        .bind(row.id)
        .bind(row.user_id)
        .bind(row.enabled)
        .bind(row.tools_review_required)
        .bind(row.name)
        .bind(row.slug)
        .bind(row.url)
        .bind(row.approval)
        .bind(row.headers_sealed)
        .bind(row.protocol_version)
        .bind(row.tool_modes)
        .bind(row.tools_cached)
        .bind(row.auth_mode)
        .bind(row.oauth_client_id)
        .bind(row.oauth_client_secret_sealed)
        .bind(row.oauth_tokens_sealed)
        .bind(row.oauth_expires_at)
        .bind(row.oauth_refreshable)
        .bind(row.transport)
        .bind(row.command)
        .bind(row.args)
        .bind(row.env_sealed)
        .bind(row.cwd)
        .bind(row.oauth_client_issuer)
        .bind(row.device)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        if !tool_identity::slugs(self, &mut tx, server.user_id()).await? {
            return Err(
                DomainError::validation("Another tool server already uses this slug.")
                    .with_field("slug"),
            );
        }
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn update(&self, server: &ToolServer) -> DomainResult<()> {
        let fail = || failed("database.tool-servers.update.failed");
        // The settings and what they end of every user's own credentials, together.
        let mut tx = self.pool().begin().await.map_err(fail())?;
        update_settings(self, &mut tx, server).await?;
        tx.commit().await.map_err(fail())?;
        Ok(())
    }

    async fn accept_listing(&self, expected: &ToolServer, at: DateTime<Utc>) -> DomainResult<bool> {
        let fail = || failed("database.tool-servers.accept-listing.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let stored = locked(self, &mut tx, expected.user_id(), expected.id(), OWNED).await?;
        if stored.is_none_or(|current| current.review_token() != expected.review_token()) {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE tool_servers SET tools_review_required = false, updated_at = $3 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(expected.id().uuid())
        .bind(expected.user_id().uuid())
        .bind(at)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(true)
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
        let fail = || failed("database.tool-servers.save-listing.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let stored = locked(self, &mut tx, user, id, OWNED).await?;
        if stored.is_none_or(|stored| stored.location() != location) {
            return Ok(false);
        }
        let fields = self.content(user, "tool_servers", id.uuid());
        sqlx::query(
            "UPDATE tool_servers SET tools_cached = $3, tools_fetched_at = $4, \
             protocol_version = $5, tools_review_required = tools_review_required OR $6 \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(fields.seal_json("tools_cached", &record)?)
        .bind(at)
        .bind(fields.seal("protocol_version", &listing.protocol_version)?)
        .bind(review_required)
        .execute(&mut *tx)
        .await
        .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(true)
    }

    async fn save_sign_in(
        &self,
        user: UserId,
        id: ToolServerId,
        url: &BaseUrl,
        sign_in: Option<&SignIn>,
        previous: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let fail = || failed("database.tool-servers.save-sign-in.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let Some(stored) = locked(self, &mut tx, user, id, USABLE).await? else {
            return Ok(false);
        };
        if stored.url() != Some(url) || stored.auth() != AuthMode::OAuth {
            return Ok(false);
        }
        let saved = if stored.shared() {
            sqlx::query(
                "INSERT INTO tool_server_credentials (created_at, updated_at, tool_server_id, \
                    user_id, oauth_tokens_sealed, oauth_expires_at, oauth_refreshable) \
                 SELECT $7, $7, $2, $1, $3, $4, $5 \
                 WHERE $6::bytea IS NULL OR EXISTS (SELECT FROM tool_server_credentials \
                     WHERE tool_server_id = $2 AND user_id = $1 AND oauth_tokens_sealed = $6) \
                 ON CONFLICT (tool_server_id, user_id) DO UPDATE \
                 SET oauth_tokens_sealed = EXCLUDED.oauth_tokens_sealed, \
                   oauth_expires_at = EXCLUDED.oauth_expires_at, \
                   oauth_refreshable = EXCLUDED.oauth_refreshable, \
                   updated_at = EXCLUDED.updated_at \
                 WHERE $6::bytea IS NULL OR tool_server_credentials.oauth_tokens_sealed = $6",
            )
            .bind(user.uuid())
            .bind(id.uuid())
            .bind(sign_in.map(|sign_in| sign_in.sealed.as_slice()))
            .bind(sign_in.and_then(|sign_in| sign_in.expires_at))
            .bind(sign_in.is_some_and(|sign_in| sign_in.refreshable))
            .bind(previous)
            .bind(self.now())
            .execute(&mut *tx)
            .await
        } else {
            sqlx::query(
                "UPDATE tool_servers SET oauth_tokens_sealed = $3, oauth_expires_at = $4, \
                 oauth_refreshable = $5 \
                 WHERE id = $1 AND user_id = $2 AND NOT shared \
                 AND ($6::bytea IS NULL OR oauth_tokens_sealed = $6)",
            )
            .bind(id.uuid())
            .bind(user.uuid())
            .bind(sign_in.map(|sign_in| sign_in.sealed.as_slice()))
            .bind(sign_in.and_then(|sign_in| sign_in.expires_at))
            .bind(sign_in.is_some_and(|sign_in| sign_in.refreshable))
            .bind(previous)
            .execute(&mut *tx)
            .await
        }
        .map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(saved.rows_affected() > 0)
    }

    async fn bind_client(
        &self,
        user: UserId,
        id: ToolServerId,
        client_id: &str,
        issuer: &str,
    ) -> DomainResult<bool> {
        let fail = || failed("database.tool-servers.bind-client.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let stored = locked(self, &mut tx, user, id, OWNED).await?;
        if stored
            .as_ref()
            .and_then(ToolServer::client)
            .is_none_or(|client| client.id != client_id || client.issuer.is_some())
        {
            return Ok(false);
        }
        let fields = self.content(user, "tool_servers", id.uuid());
        let bound = sqlx::query(
            "UPDATE tool_servers SET oauth_client_issuer = $3 \
             WHERE id = $1 AND user_id = $2 AND auth_mode = 'oauth' AND oauth_client_issuer IS NULL",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(fields.seal("oauth_client_issuer", issuer)?)
        .execute(&mut *tx)
        .await.map_err(fail())?;
        tx.commit().await.map_err(fail())?;
        Ok(bound.rows_affected() > 0)
    }

    async fn stale(&self, user: UserId, id: ToolServerId) -> DomainResult<()> {
        let fail = || failed("database.tool-servers.stale.failed");
        let mut tx = self.pool().begin().await.map_err(fail())?;
        let stored = locked(self, &mut tx, user, id, OWNED).await?;
        if let Some(cache) = stored.as_ref().and_then(ToolServer::cache) {
            let mut record = ToolCacheRecord::from(cache);
            record.ttl_ms = Some(0);
            let fields = self.content(user, "tool_servers", id.uuid());
            sqlx::query("UPDATE tool_servers SET tools_cached = $3 WHERE id = $1 AND user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .bind(fields.seal_json("tools_cached", &record)?)
                .execute(&mut *tx)
                .await
                .map_err(fail())?;
        }
        tx.commit().await.map_err(fail())?;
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
        rows.into_iter().map(|row| row.open(self)).collect()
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
        row.map(|row| row.open(self)).transpose()
    }
}
