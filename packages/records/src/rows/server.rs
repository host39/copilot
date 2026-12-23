//! Tool servers and the sign-ins to them that are under way.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use copilot_core::{
    AuthMode, BaseUrl, ClientConfig, CredentialMode, DomainError, DomainResult, Location, SignIn,
    SignInFlow, Slug, StdioCommand, ToolServer, ToolServerId, ToolServerParts, Transport, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::values::{int, invalid, json, record, text};
use crate::{ToolCacheRecord, modes, to_modes};

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct ServerRow {
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub tools_fetched_at: Option<DateTime<Utc>>,
    pub oauth_expires_at: Option<DateTime<Utc>>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub enabled: bool,
    pub tools_review_required: bool,
    pub oauth_refreshable: bool,
    pub name: String,
    pub slug: String,
    pub url: Option<String>,
    pub approval: String,
    #[serde(with = "crate::bytea::option")]
    pub headers_sealed: Option<Vec<u8>>,
    pub protocol_version: Option<String>,
    pub tool_modes: Value,
    pub tools_cached: Option<Value>,
    pub auth_mode: String,
    pub oauth_client_id: Option<String>,
    #[serde(with = "crate::bytea::option")]
    pub oauth_client_secret_sealed: Option<Vec<u8>>,
    #[serde(with = "crate::bytea::option")]
    pub oauth_tokens_sealed: Option<Vec<u8>>,
    pub transport: String,
    pub command: Option<String>,
    #[serde(with = "crate::bytea::option")]
    pub env_sealed: Option<Vec<u8>>,
    pub cwd: Option<String>,
    pub args: Option<Vec<String>>,
    pub oauth_client_issuer: Option<String>,
    pub device: Option<String>,
}

impl ServerRow {
    /// The URL, the program, or the computer; the `tool_servers_transport_check_columns`
    /// constraint keeps them apart.
    fn location(&mut self) -> DomainResult<Location> {
        let transport =
            text::<Transport>(&self.transport, "database.tool-servers.transport.invalid")?;
        let invalid = || DomainError::Internal {
            key: "database.tool-servers.location.invalid".to_owned(),
            source: None,
        };
        match transport {
            Transport::Http => {
                let url = self.url.take().ok_or_else(invalid)?;
                Ok(Location::Http(BaseUrl::restore(&url)?))
            }
            Transport::Stdio => Ok(Location::Stdio(StdioCommand {
                command: self.command.take().ok_or_else(invalid)?,
                args: self.args.take().ok_or_else(invalid)?,
                env_sealed: self.env_sealed.take(),
                cwd: self.cwd.take().ok_or_else(invalid)?,
            })),
            Transport::Device => {
                let device = self.device.take().ok_or_else(invalid)?;
                Ok(Location::Device(device))
            }
            Transport::Plugin => Ok(Location::Plugin),
        }
    }
}

impl TryFrom<ServerRow> for ToolServer {
    type Error = DomainError;

    fn try_from(mut row: ServerRow) -> DomainResult<Self> {
        let location = row.location()?;
        let modes: BTreeMap<String, String> =
            record(row.tool_modes, "database.tool-servers.tool-modes.invalid")?;
        let cache = match (row.tools_cached, row.tools_fetched_at) {
            (Some(cached), Some(fetched_at)) => {
                let cached: ToolCacheRecord =
                    record(cached, "database.tool-servers.tools-cached.invalid")?;
                Some(
                    cached
                        .to_cache(fetched_at)
                        .map_err(invalid("database.tool-servers.tools-cached.invalid"))?,
                )
            }
            _ => None,
        };
        Ok(Self::restore(ToolServerParts {
            id: ToolServerId::new(row.id),
            user_id: UserId::new(row.user_id),
            name: row.name,
            slug: Slug::restore(row.slug),
            location,
            headers_sealed: row.headers_sealed,
            auth: text::<AuthMode>(&row.auth_mode, "database.tool-servers.auth-mode.invalid")?,
            client: row.oauth_client_id.map(|id| ClientConfig {
                id,
                secret_sealed: row.oauth_client_secret_sealed,
                issuer: row.oauth_client_issuer,
            }),
            sign_in: row.oauth_tokens_sealed.map(|sealed| SignIn {
                sealed,
                expires_at: row.oauth_expires_at,
                refreshable: row.oauth_refreshable,
            }),
            approval: text(&row.approval, "database.tool-servers.approval.invalid")?,
            tool_modes: to_modes(modes)
                .map_err(invalid("database.tool-servers.tool-modes.invalid"))?,
            enabled: row.enabled,
            protocol_version: row.protocol_version,
            cache,
            review_required: row.tools_review_required,
            audience: None,
            credentials: CredentialMode::default(),
            viewer: None,
            own_headers: None,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct FlowRow {
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub id: Uuid,
    pub user_id: Uuid,
    pub tool_server_id: Uuid,
    #[serde(with = "crate::bytea")]
    pub state_hash: Vec<u8>,
    #[serde(with = "crate::bytea")]
    pub sealed: Vec<u8>,
    #[serde(with = "crate::bytea::option")]
    pub confirm_hash: Option<Vec<u8>>,
    pub attempts: i32,
}

impl From<FlowRow> for SignInFlow {
    fn from(row: FlowRow) -> Self {
        Self {
            id: row.id,
            user_id: UserId::new(row.user_id),
            server_id: ToolServerId::new(row.tool_server_id),
            state_hash: row.state_hash,
            sealed: row.sealed,
            confirm_hash: row.confirm_hash,
            attempts: u32::try_from(row.attempts).unwrap_or_default(),
            created_at: row.created_at,
            expires_at: row.expires_at,
        }
    }
}

impl From<&ToolServer> for ServerRow {
    fn from(server: &ToolServer) -> Self {
        let (cache, client, stdio) = (server.cache(), server.client(), server.stdio());
        let sign_in = server.sign_in();
        Self {
            created_at: server.created_at(),
            updated_at: server.updated_at(),
            tools_fetched_at: cache.map(|cache| cache.fetched_at),
            oauth_expires_at: sign_in.and_then(|sign_in| sign_in.expires_at),
            id: server.id().uuid(),
            user_id: server.user_id().uuid(),
            enabled: server.enabled(),
            tools_review_required: server.review_required(),
            oauth_refreshable: sign_in.is_some_and(|sign_in| sign_in.refreshable),
            name: server.name().to_owned(),
            slug: server.slug().as_str().to_owned(),
            url: server.url().map(|url| url.as_str().to_owned()),
            approval: server.approval().as_str().to_owned(),
            headers_sealed: server.headers_sealed().map(<[u8]>::to_vec),
            protocol_version: server.protocol_version().map(ToOwned::to_owned),
            tool_modes: json(modes(server.tool_modes())),
            tools_cached: cache.map(|cache| json(ToolCacheRecord::from(cache))),
            auth_mode: server.auth().as_str().to_owned(),
            oauth_client_id: client.map(|client| client.id.clone()),
            oauth_client_secret_sealed: client.and_then(|client| client.secret_sealed.clone()),
            oauth_tokens_sealed: sign_in.map(|sign_in| sign_in.sealed.clone()),
            transport: server.transport().as_str().to_owned(),
            command: stdio.map(|stdio| stdio.command.clone()),
            env_sealed: stdio.and_then(|stdio| stdio.env_sealed.clone()),
            cwd: stdio.map(|stdio| stdio.cwd.clone()),
            args: stdio.map(|stdio| stdio.args.clone()),
            oauth_client_issuer: client.and_then(|client| client.issuer.clone()),
            device: server.device().map(ToOwned::to_owned),
        }
    }
}

impl From<&SignInFlow> for FlowRow {
    fn from(flow: &SignInFlow) -> Self {
        Self {
            created_at: flow.created_at,
            expires_at: flow.expires_at,
            id: flow.id,
            user_id: flow.user_id.uuid(),
            tool_server_id: flow.server_id.uuid(),
            state_hash: flow.state_hash.clone(),
            sealed: flow.sealed.clone(),
            confirm_hash: flow.confirm_hash.clone(),
            attempts: int(Some(flow.attempts)).unwrap_or_default(),
        }
    }
}
