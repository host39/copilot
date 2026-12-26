//! The person's tool servers and the sign-ins to them that are under way. Nothing is shared here:
//! a server that an administrator shares stays on the Copilot server.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use copilot_core::{
    Audience, AuthMode, BaseUrl, CredentialMode, DomainError, DomainResult, Location, SignIn,
    SignInFlow, SignInRepository, ToolCache, ToolListing, ToolServer, ToolServerId,
    ToolServerRepository, UserId,
};
use copilot_records::ToolCacheRecord;
use copilot_records::rows::{FlowRow, ServerRow};
use uuid::Uuid;

use crate::store::Store;
use crate::store::db::{Db, fields, time};
use crate::store::error::StoreResult;

fn server(db: &Db<'_>, id: impl ToString) -> StoreResult<Option<ServerRow>> {
    db.one("SELECT * FROM tool_servers WHERE id = ?1", [id.to_string()])
}

/// Whether both are at the same URL, or run the same program.
fn is_same_place(one: &ServerRow, other: &ServerRow) -> bool {
    (&one.url, &one.command, &one.args, &one.env_sealed, &one.cwd)
        == (
            &other.url,
            &other.command,
            &other.args,
            &other.env_sealed,
            &other.cwd,
        )
}

/// Whether the stored server is still at `location`.
fn is_at(row: &ServerRow, location: &Location) -> bool {
    match location {
        Location::Http(url) => row.url.as_deref() == Some(url.as_str()),
        Location::Stdio(stdio) => {
            row.command.as_ref() == Some(&stdio.command)
                && row.args.as_ref() == Some(&stdio.args)
                && row.env_sealed == stdio.env_sealed
                && row.cwd.as_ref() == Some(&stdio.cwd)
        }
        Location::Device(device) => row.device.as_ref() == Some(device),
        Location::Plugin => true,
    }
}

fn not_shared() -> DomainError {
    DomainError::business_rule(
        "An encrypted account cannot share tool servers.",
        "ENCRYPTION_NOT_SHARED",
    )
}

#[async_trait]
impl ToolServerRepository for Store {
    async fn list(&self, _user: UserId) -> DomainResult<Vec<ToolServer>> {
        let rows: Vec<ServerRow> = self
            .read("device.tool-servers.list.failed", |db| {
                db.all("SELECT * FROM tool_servers ORDER BY created_at, id", [])
            })
            .await?;
        rows.into_iter().map(ToolServer::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: ToolServerId) -> DomainResult<Option<ToolServer>> {
        let row = self
            .read("device.tool-servers.get.failed", move |db| server(db, id))
            .await?;
        row.map(ToolServer::try_from).transpose()
    }

    async fn shared(&self, _viewer: UserId) -> DomainResult<Vec<ToolServer>> {
        Ok(Vec::new())
    }

    async fn get_shared(
        &self,
        _viewer: UserId,
        _id: ToolServerId,
    ) -> DomainResult<Option<ToolServer>> {
        Ok(None)
    }

    async fn take(&self, _server: &ToolServer, _previous: UserId) -> DomainResult<bool> {
        Ok(false)
    }

    async fn share(
        &self,
        _id: ToolServerId,
        _audience: Option<Audience>,
        _credentials: CredentialMode,
    ) -> DomainResult<()> {
        Err(not_shared())
    }

    async fn save_headers(
        &self,
        _user: UserId,
        _id: ToolServerId,
        _sealed: Option<&[u8]>,
    ) -> DomainResult<bool> {
        Ok(false)
    }

    async fn insert(&self, server: &ToolServer) -> DomainResult<()> {
        if server.shared() {
            return Err(not_shared());
        }
        let row = ServerRow::from(server);
        self.write("device.tool-servers.insert.failed", move |db| {
            db.insert("tool_servers", &fields(row)?)
        })
        .await
    }

    async fn update(&self, changed: &ToolServer) -> DomainResult<()> {
        let mut row = ServerRow::from(changed);
        self.write("device.tool-servers.update.failed", move |db| {
            let stored = server(db, row.id)?;
            let Some(stored) = stored.filter(|stored| stored.transport == row.transport) else {
                return Ok(());
            };
            row.tools_review_required |= stored.tools_review_required;
            if stored.tools_fetched_at != row.tools_fetched_at && is_same_place(&stored, &row) {
                row.protocol_version = stored.protocol_version;
            }
            // A sign-in or refresh may have run meanwhile, so the stored one counts.
            let is_signed_in = row.auth_mode == AuthMode::OAuth.as_str() && stored.url == row.url;
            row.oauth_tokens_sealed = stored.oauth_tokens_sealed.filter(|_| is_signed_in);
            row.oauth_expires_at = stored.oauth_expires_at.filter(|_| is_signed_in);
            row.oauth_refreshable = stored.oauth_refreshable && is_signed_in;
            let columns = [
                "updated_at",
                "enabled",
                "name",
                "url",
                "approval",
                "headers_sealed",
                "tool_modes",
                "tools_review_required",
                "protocol_version",
                "auth_mode",
                "oauth_client_id",
                "oauth_client_secret_sealed",
                "oauth_client_issuer",
                "oauth_tokens_sealed",
                "oauth_expires_at",
                "oauth_refreshable",
                "command",
                "args",
                "env_sealed",
                "cwd",
                "device",
            ];
            db.update("tool_servers", "id", &fields(row)?, &columns)?;
            Ok(())
        })
        .await
    }

    async fn accept_listing(&self, expected: &ToolServer, at: DateTime<Utc>) -> DomainResult<bool> {
        let id = expected.id();
        let token = expected.review_token();
        // Store::write holds an immediate transaction across the comparison and the update.
        self.write("device.tool-servers.accept-listing.failed", move |db| {
            let Some(row) = server(db, id)? else {
                return Ok(false);
            };
            if ToolServer::try_from(row)?.review_token() != token {
                return Ok(false);
            }
            let updated = db.execute(
                "UPDATE tool_servers SET tools_review_required = false, updated_at = ?2 WHERE id = ?1",
                [id.to_string(), time(at)],
            )?;
            Ok(updated > 0)
        }).await
    }

    async fn delete(&self, _user: UserId, id: ToolServerId) -> DomainResult<bool> {
        self.write("device.tool-servers.delete.failed", move |db| {
            let sql = "DELETE FROM tool_servers WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn save_listing(
        &self,
        _user: UserId,
        id: ToolServerId,
        location: &Location,
        listing: &ToolListing,
        review_required: bool,
        at: DateTime<Utc>,
    ) -> DomainResult<bool> {
        let (location, protocol) = (location.clone(), listing.protocol_version.clone());
        let cached = ToolCacheRecord::from(&ToolCache {
            tools: listing.tools.clone(),
            ttl: listing.ttl,
            fetched_at: at,
        });
        self.write("device.tool-servers.save-listing.failed", move |db| {
            let row = server(db, id)?.filter(|row| is_at(row, &location));
            let Some(mut row) = row else {
                return Ok(false);
            };
            row.tools_cached = Some(serde_json::to_value(cached)?);
            row.tools_fetched_at = Some(at);
            row.protocol_version = Some(protocol);
            // Only the person's review takes the flag away.
            row.tools_review_required |= review_required;
            let columns = [
                "tools_cached",
                "tools_fetched_at",
                "protocol_version",
                "tools_review_required",
            ];
            db.update("tool_servers", "id", &fields(row)?, &columns)
        })
        .await
    }

    async fn save_sign_in(
        &self,
        _user: UserId,
        id: ToolServerId,
        url: &BaseUrl,
        sign_in: Option<&SignIn>,
        previous: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let (url, sign_in) = (url.as_str().to_owned(), sign_in.cloned());
        let previous = previous.map(<[u8]>::to_vec);
        self.write("device.tool-servers.save-sign-in.failed", move |db| {
            let row = server(db, id)?.filter(|row| {
                row.url.as_ref() == Some(&url)
                    && row.auth_mode == AuthMode::OAuth.as_str()
                    && (previous.is_none() || row.oauth_tokens_sealed == previous)
            });
            let Some(mut row) = row else {
                return Ok(false);
            };
            row.oauth_expires_at = sign_in.as_ref().and_then(|sign_in| sign_in.expires_at);
            row.oauth_refreshable = sign_in.as_ref().is_some_and(|sign_in| sign_in.refreshable);
            row.oauth_tokens_sealed = sign_in.map(|sign_in| sign_in.sealed);
            let columns = [
                "oauth_tokens_sealed",
                "oauth_expires_at",
                "oauth_refreshable",
            ];
            db.update("tool_servers", "id", &fields(row)?, &columns)
        })
        .await
    }

    async fn bind_client(
        &self,
        _user: UserId,
        id: ToolServerId,
        client_id: &str,
        issuer: &str,
    ) -> DomainResult<bool> {
        let (client_id, issuer) = (client_id.to_owned(), issuer.to_owned());
        self.write("device.tool-servers.bind-client.failed", move |db| {
            let bound = db.execute(
                "UPDATE tool_servers SET oauth_client_issuer = ?3 WHERE id = ?1 \
                 AND auth_mode = 'oauth' AND oauth_client_id = ?2 AND oauth_client_issuer IS NULL",
                [id.to_string(), client_id, issuer],
            )?;
            Ok(bound > 0)
        })
        .await
    }

    async fn stale(&self, _user: UserId, id: ToolServerId) -> DomainResult<()> {
        self.write("device.tool-servers.stale.failed", move |db| {
            // Expired now, while `tools_fetched_at` still tells when the list came.
            db.execute(
                "UPDATE tool_servers SET tools_cached = json_set(tools_cached, '$.ttl_ms', 0) \
                 WHERE id = ?1 AND tools_cached IS NOT NULL",
                [id.to_string()],
            )?;
            Ok(())
        })
        .await
    }
}

/// Sign-ins under way stay on the device that started them.
#[async_trait]
impl SignInRepository for Store {
    async fn insert(&self, flow: &SignInFlow) -> DomainResult<()> {
        let row = FlowRow::from(flow);
        self.write_quietly("device.oauth-flows.insert.failed", move |db| {
            db.execute(
                "DELETE FROM oauth_flows WHERE expires_at <= ?1 OR tool_server_id = ?2",
                [time(row.created_at), row.tool_server_id.to_string()],
            )?;
            db.insert("oauth_flows", &fields(row)?)
        })
        .await
    }

    async fn take(&self, state_hash: &[u8]) -> DomainResult<Option<SignInFlow>> {
        let state_hash = state_hash.to_vec();
        let row: Option<FlowRow> = self
            .write_quietly("device.oauth-flows.take.failed", move |db| {
                let sql =
                    "SELECT * FROM oauth_flows WHERE state_hash = ?1 AND confirm_hash IS NULL";
                let row: Option<FlowRow> = db.one(sql, [state_hash])?;
                if let Some(row) = &row {
                    let sql = "DELETE FROM oauth_flows WHERE id = ?1";
                    db.execute(sql, [row.id.to_string()])?;
                }
                Ok(row)
            })
            .await?;
        Ok(row.map(SignInFlow::from))
    }

    async fn held(&self, _user: UserId, server: ToolServerId) -> DomainResult<Option<SignInFlow>> {
        let row: Option<FlowRow> = self
            .read("device.oauth-flows.held.failed", move |db| {
                db.one(
                    "SELECT * FROM oauth_flows WHERE tool_server_id = ?1 \
                     AND confirm_hash IS NOT NULL",
                    [server.to_string()],
                )
            })
            .await?;
        Ok(row.map(SignInFlow::from))
    }

    async fn attempt(&self, id: Uuid) -> DomainResult<u32> {
        let attempts: Option<u32> = self
            .write_quietly("device.oauth-flows.attempt.failed", move |db| {
                db.value(
                    "UPDATE oauth_flows SET attempts = attempts + 1 WHERE id = ?1 \
                     RETURNING attempts",
                    [id.to_string()],
                )
            })
            .await?;
        Ok(attempts.unwrap_or_default())
    }

    async fn remove(&self, id: Uuid) -> DomainResult<bool> {
        self.write_quietly("device.oauth-flows.remove.failed", move |db| {
            Ok(db.execute("DELETE FROM oauth_flows WHERE id = ?1", [id.to_string()])? > 0)
        })
        .await
    }

    async fn catch_up(&self) {
        self.exchange().await;
    }
}
