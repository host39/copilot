//! In-memory `ToolServerRepository` and `SignInRepository`.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domains::access::{Audience, CredentialMode};
use crate::domains::chat::{Chat, ChatParts};
use crate::domains::tool::{
    AuthMode, ClientConfig, Location, SignIn, SignInFlow, SignInRepository, ToolServer,
    ToolServerParts, ToolServerRepository,
};
use crate::ports::tool_host::ToolListing;
use crate::shared::base_url::BaseUrl;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::{ToolServerId, UserId};
use crate::testing::store::{MemoryStore, Tables, duplicate};

#[async_trait]
impl ToolServerRepository for MemoryStore {
    async fn list(&self, user: UserId) -> DomainResult<Vec<ToolServer>> {
        let tables = self.tables();
        Ok(tables
            .tool_servers
            .values()
            .filter(|server| tables.usable_server(user, server))
            .map(|server| tables.view(server, user))
            .collect())
    }

    async fn get(&self, user: UserId, id: ToolServerId) -> DomainResult<Option<ToolServer>> {
        let tables = self.tables();
        Ok(tables
            .tool_servers
            .get(&id)
            .filter(|server| tables.usable_server(user, server))
            .map(|server| tables.view(server, user)))
    }

    async fn shared(&self, viewer: UserId) -> DomainResult<Vec<ToolServer>> {
        let tables = self.tables();
        Ok(tables
            .tool_servers
            .values()
            .filter(|server| server.shared())
            .map(|server| tables.view(server, viewer))
            .collect())
    }

    async fn get_shared(
        &self,
        viewer: UserId,
        id: ToolServerId,
    ) -> DomainResult<Option<ToolServer>> {
        let tables = self.tables();
        Ok(tables
            .tool_servers
            .get(&id)
            .filter(|server| server.shared())
            .map(|server| tables.view(server, viewer)))
    }

    async fn take(&self, server: &ToolServer, previous: UserId) -> DomainResult<bool> {
        let mut tables = self.tables();
        let taken = tables
            .tool_servers
            .get(&server.id())
            .is_some_and(|stored| stored.shared() && stored.user_id() == previous);
        if taken {
            let row = ToolServer::restore(ToolServerParts {
                viewer: None,
                own_headers: None,
                sign_in: None,
                ..parts(server)
            });
            tables.tool_servers.insert(server.id(), row);
        }
        Ok(taken)
    }

    async fn share(
        &self,
        id: ToolServerId,
        audience: Option<Audience>,
        credentials: CredentialMode,
    ) -> DomainResult<()> {
        let mut tables = self.tables();
        let Some(stored) = tables.tool_servers.get(&id).cloned() else {
            return Ok(());
        };
        let owner = stored.user_id();
        let mut row = ToolServerParts {
            audience,
            credentials,
            ..parts(&stored)
        };
        match audience {
            Some(_) => {
                row.sign_in = None;
                if credentials == CredentialMode::PerUser {
                    row.headers_sealed = None;
                }
            }
            None => {
                tables.server_grants.retain(|(server, _)| *server != id);
                tables.credentials.retain(|(server, _), _| *server != id);
                tables
                    .sign_in_flows
                    .retain(|_, flow| flow.server_id != id || flow.user_id == owner);
                tables.remove_server_references(id, Some(owner));
            }
        }
        tables.tool_servers.insert(id, ToolServer::restore(row));
        Ok(())
    }

    async fn save_headers(
        &self,
        user: UserId,
        id: ToolServerId,
        sealed: Option<&[u8]>,
    ) -> DomainResult<bool> {
        let mut tables = self.tables();
        let usable = tables.tool_servers.get(&id).is_some_and(ToolServer::shared);
        if usable {
            tables.credentials.entry((id, user)).or_default().headers = sealed.map(<[u8]>::to_vec);
        }
        Ok(usable)
    }

    async fn insert(&self, server: &ToolServer) -> DomainResult<()> {
        let mut tables = self.tables();
        if tables.tool_servers.contains_key(&server.id()) {
            return Err(duplicate("tool-servers"));
        }
        let slug_taken = tables
            .tool_servers
            .values()
            .any(|stored| stored.user_id() == server.user_id() && stored.slug() == server.slug());
        if slug_taken {
            return Err(DomainError::Internal {
                key: "testing.tool-servers.insert.slug-taken".to_owned(),
                source: None,
            });
        }
        tables.tool_servers.insert(server.id(), server.clone());
        Ok(())
    }

    async fn update(&self, server: &ToolServer) -> DomainResult<()> {
        self.tables().update_settings(server);
        Ok(())
    }

    async fn accept_listing(&self, expected: &ToolServer, at: DateTime<Utc>) -> DomainResult<bool> {
        let mut tables = self.tables();
        let Some(stored) = tables.tool_servers.get_mut(&expected.id()) else {
            return Ok(false);
        };
        if stored.review_token() != expected.review_token() {
            return Ok(false);
        }
        *stored = stored.clone().reviewed().touched(at);
        Ok(true)
    }

    async fn delete(&self, user: UserId, id: ToolServerId) -> DomainResult<bool> {
        let mut tables = self.tables();
        if !tables
            .tool_servers
            .get(&id)
            .is_some_and(|server| server.user_id() == user)
        {
            return Ok(false);
        }
        tables.delete_tool_server(id);
        Ok(true)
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
        let mut tables = self.tables();
        let Some(stored) = tables
            .tool_servers
            .get_mut(&id)
            .filter(|stored| stored.user_id() == user && stored.location() == location)
        else {
            return Ok(false);
        };
        // A set review flag stays: only the user's review clears it.
        let review_required = stored.review_required() || review_required;
        *stored = stored.clone().with_listing(listing, review_required, at);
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
        let mut tables = self.tables();
        let shared = tables.tool_servers.get(&id).is_some_and(|stored| {
            stored.shared() && stored.url() == Some(url) && stored.auth() == AuthMode::OAuth
        });
        if shared {
            let own = tables.credentials.entry((id, user)).or_default();
            if let Some(previous) = previous
                && own.sign_in.as_ref().map(|stored| stored.sealed.as_slice()) != Some(previous)
            {
                return Ok(false);
            }
            own.sign_in = sign_in.cloned();
            return Ok(true);
        }
        let Some(stored) = tables.tool_servers.get_mut(&id).filter(|stored| {
            stored.user_id() == user
                && !stored.shared()
                && stored.url() == Some(url)
                && stored.auth() == AuthMode::OAuth
        }) else {
            return Ok(false);
        };
        if let Some(previous) = previous
            && stored.sign_in().map(|stored| stored.sealed.as_slice()) != Some(previous)
        {
            return Ok(false);
        }
        *stored = stored.clone().with_sign_in(sign_in.cloned());
        Ok(true)
    }

    async fn bind_client(
        &self,
        user: UserId,
        id: ToolServerId,
        client_id: &str,
        issuer: &str,
    ) -> DomainResult<bool> {
        let mut tables = self.tables();
        let Some(stored) = tables.tool_servers.get_mut(&id).filter(|stored| {
            stored.user_id() == user
                && stored.auth() == AuthMode::OAuth
                && stored
                    .client()
                    .is_some_and(|client| client.id == client_id && client.issuer.is_none())
        }) else {
            return Ok(false);
        };
        let client = stored.client().cloned().map(|client| ClientConfig {
            issuer: Some(issuer.to_owned()),
            ..client
        });
        *stored = stored.clone().with_client(client);
        Ok(true)
    }

    async fn stale(&self, user: UserId, id: ToolServerId) -> DomainResult<()> {
        let mut tables = self.tables();
        if let Some(stored) = tables
            .tool_servers
            .get_mut(&id)
            .filter(|stored| stored.user_id() == user)
        {
            *stored = stored.clone().stale();
        }
        Ok(())
    }
}

#[async_trait]
impl SignInRepository for MemoryStore {
    async fn insert(&self, flow: &SignInFlow) -> DomainResult<()> {
        let now = self.now();
        let mut tables = self.tables();
        tables.sign_in_flows.retain(|_, stored| {
            stored.expires_at > now
                && !(stored.user_id == flow.user_id && stored.server_id == flow.server_id)
        });
        tables.sign_in_flows.insert(flow.id, flow.clone());
        Ok(())
    }

    async fn take(&self, state_hash: &[u8]) -> DomainResult<Option<SignInFlow>> {
        let mut tables = self.tables();
        let id = tables
            .sign_in_flows
            .values()
            .find(|flow| flow.state_hash == state_hash && flow.confirm_hash.is_none())
            .map(|flow| flow.id);
        Ok(id.and_then(|id| tables.sign_in_flows.remove(&id)))
    }

    async fn held(&self, user: UserId, server: ToolServerId) -> DomainResult<Option<SignInFlow>> {
        let tables = self.tables();
        Ok(tables
            .sign_in_flows
            .values()
            .find(|flow| {
                flow.user_id == user && flow.server_id == server && flow.confirm_hash.is_some()
            })
            .cloned())
    }

    async fn attempt(&self, id: Uuid) -> DomainResult<u32> {
        let mut tables = self.tables();
        Ok(tables.sign_in_flows.get_mut(&id).map_or(0, |flow| {
            flow.attempts += 1;
            flow.attempts
        }))
    }

    async fn remove(&self, id: Uuid) -> DomainResult<bool> {
        Ok(self.tables().sign_in_flows.remove(&id).is_some())
    }

    async fn catch_up(&self) {
        let mut tables = self.tables();
        if let Some(server) = tables.arriving.pop_front().flatten() {
            tables.tool_servers.insert(server.id(), server);
        }
    }
}

impl Tables {
    pub(crate) fn update_settings(&mut self, server: &ToolServer) {
        if let Some(stored) = self.tool_servers.get_mut(&server.id())
            && stored.user_id() == server.user_id()
        {
            // The listing columns (`tools_cached`, `tools_fetched_at`) belong to `save_listing`,
            // the sign-in to `save_sign_in`: it survives unless the mode or the URL changed.
            let keeps = server.auth() == AuthMode::OAuth && stored.url() == server.url();
            let sign_in = if keeps {
                stored.sign_in().cloned()
            } else {
                None
            };
            let keeps_headers = server.auth() == AuthMode::Headers && stored.url() == server.url();
            let updated = ToolServer::restore(ToolServerParts {
                cache: stored.cache().cloned(),
                review_required: stored.review_required() || server.review_required(),
                sign_in,
                viewer: None,
                own_headers: None,
                ..parts(server)
            });
            *stored = updated;
            let id = server.id();
            for ((server, _), own) in &mut self.credentials {
                if *server == id {
                    if !keeps {
                        own.sign_in = None;
                    }
                    if !keeps_headers {
                        own.headers = None;
                    }
                }
            }
        }
    }

    /// Deletes a server and its join rows (`ON DELETE CASCADE` on `persona_tool_servers` and
    /// `oauth_flows`).
    pub(crate) fn delete_tool_server(&mut self, id: ToolServerId) {
        self.tool_servers.remove(&id);
        self.sign_in_flows.retain(|_, flow| flow.server_id != id);
        self.server_grants.retain(|(server, _)| *server != id);
        self.credentials.retain(|(server, _), _| *server != id);
        self.remove_server_references(id, None);
    }

    /// `user`'s view of a stored server: a shared one with their own sign-in and headers.
    pub(crate) fn view(&self, server: &ToolServer, user: UserId) -> ToolServer {
        if !server.shared() {
            return server.clone();
        }
        let own = self
            .credentials
            .get(&(server.id(), user))
            .cloned()
            .unwrap_or_default();
        ToolServer::restore(ToolServerParts {
            viewer: Some(user),
            own_headers: own.headers,
            sign_in: own.sign_in,
            ..parts(server)
        })
    }

    /// Removes the server from personas, chat overrides, and approvals: every user's, or every
    /// user's but `keep`'s.
    fn remove_server_references(&mut self, id: ToolServerId, keep: Option<UserId>) {
        let other = |user: UserId| keep != Some(user);
        for persona in self.personas.values_mut() {
            if persona.tool_server_ids().contains(&id) && other(persona.user_id()) {
                let kept = persona
                    .tool_server_ids()
                    .iter()
                    .copied()
                    .filter(|server| *server != id)
                    .collect();
                *persona = persona.clone().with_tool_servers(kept);
            }
        }
        for chat in self.chats.values_mut() {
            if !other(chat.user_id()) {
                continue;
            }
            if chat.tool_overrides().iter().any(|row| row.server_id == id) {
                let kept = chat
                    .tool_overrides()
                    .iter()
                    .copied()
                    .filter(|row| row.server_id != id)
                    .collect();
                *chat = chat.clone().with_tool_overrides(kept);
            }
            if chat
                .approved_tools()
                .iter()
                .any(|tool| tool.server_id == id)
            {
                let kept = chat
                    .approved_tools()
                    .iter()
                    .filter(|tool| tool.server_id != id)
                    .cloned()
                    .collect();
                *chat = Chat::restore(ChatParts {
                    approved_tools: kept,
                    ..chat.to_parts()
                });
            }
        }
    }
}

fn parts(server: &ToolServer) -> ToolServerParts {
    server.to_parts()
}
