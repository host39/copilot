//! Copilot itself on this device: the server's routes, services and answers, on the encrypted
//! database.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, Response};
use axum::response::IntoResponse;
use copilot_contracts::{ConnectionResponse, UserEvent};
use copilot_core::{
    Accounts, Actor, BoxError, Clock, Connections, DomainError, DomainResult, PrivateNetwork,
    SealContext, Secret, SecretCipher, UserId,
};
use copilot_middleware::{HttpError, catch_panics, method_not_allowed, not_found};
use copilot_routes::AppState;
use copilot_routes::helpers::caller::{Caller, Session, Sessions};
use copilot_routes::helpers::models;
use copilot_routes::helpers::services::{Adapters, Setup, Stores, wire};
use copilot_routes::routes::{api, providers};
use tokio::sync::Mutex;
use tokio_util::sync::{CancellationToken, DropGuard};
use tower::ServiceExt;
use uuid::Uuid;

use crate::connections::Definition;
use crate::sign_in::{self, SignIns};
use crate::store::Store;

/// How long an answer that is being written may take to stop.
const STOP: Duration = Duration::from_secs(10);

pub struct Local {
    user: UserId,
    store: Store,
    state: AppState,
    router: Router,
    connections: Connections,
    sign_ins: SignIns,
    /// The definitions behind `connections`.
    known: Mutex<Vec<(Uuid, Definition)>>,
    /// Ends the answers and streams with this value.
    _shutdown: DropGuard,
}

/// The whole database is encrypted, so nothing in it is sealed once more.
struct Plain;

impl SecretCipher for Plain {
    fn seal(&self, plain: &[u8], _: &SealContext) -> DomainResult<Vec<u8>> {
        Ok(plain.to_vec())
    }

    fn open(&self, sealed: &[u8], _: &SealContext) -> DomainResult<Secret> {
        Ok(Secret::new(sealed))
    }
}

/// The one person of the database, who stays signed in as long as it is open.
struct Owner(Actor);

#[async_trait]
impl Accounts for Owner {
    async fn active(&self, ids: &[UserId]) -> DomainResult<Vec<Actor>> {
        let is_asked = ids.contains(&self.0.user_id);
        Ok(is_asked.then_some(self.0).into_iter().collect())
    }
}

#[async_trait]
impl Sessions for Owner {
    async fn ended(&self, _: Session) {
        std::future::pending().await
    }
}

impl Local {
    pub async fn open(user: UserId, store: Store, clock: Arc<dyn Clock>) -> Result<Self, BoxError> {
        let connections = Connections::default();
        let setup = Setup {
            connections: connections.clone(),
            sign_in: Some(sign_in::config()?),
            ..Setup::new(PrivateNetwork::All, Arc::new(Plain))
        };
        let adapters = Adapters::create(&setup)?;
        let shared = Arc::new(store.clone());
        let stores = Stores {
            chat: store.chat_repositories(),
            providers: shared.clone(),
            deployments: shared.clone(),
            sign_ins: shared.clone(),
            memories: shared.clone(),
            retrieval: shared.clone(),
            specialists: shared.clone(),
            plugins: shared,
        };
        let actor = Actor::new(user, false);
        let owner = Arc::new(Owner(actor));
        let shutdown = CancellationToken::new();
        let state = wire(
            setup,
            stores,
            clock,
            adapters,
            owner.clone(),
            owner,
            shutdown.clone(),
        );
        let (routes, _) = api().split_for_parts();
        let router = Router::new()
            .nest("/api", routes)
            .method_not_allowed_fallback(method_not_allowed)
            .fallback(not_found)
            .layer(catch_panics())
            .with_state(state.clone());
        let sign_ins = SignIns::new(Arc::clone(&state.tools), actor);
        let local = Self {
            user,
            store,
            state,
            router,
            connections,
            sign_ins,
            known: Mutex::default(),
            _shutdown: shutdown.clone().drop_guard(),
        };
        local.state.chats.recover().await?;
        local.connect().await?;
        models::refresh(Arc::clone(&local.state.providers), shutdown);
        Ok(local)
    }

    pub async fn handle(&self, request: Request<Bytes>) -> Response<Body> {
        if starts_sign_in(&request)
            && let Err(error) = self.sign_ins.expect().await
        {
            return HttpError::from(error).into_response();
        }
        let mut request = request.map(Body::from);
        let extensions = request.extensions_mut();
        extensions.insert(Caller(Actor::new(self.user, false)));
        extensions.insert(Session::default());
        let Ok(response) = self.router.clone().oneshot(request).await;
        response
    }

    /// Uses the connections of the database. Says whether they are others than before.
    async fn connect(&self) -> DomainResult<bool> {
        let mut known = self.known.lock().await;
        let all = self.store.connections().await?;
        if *known == all {
            return Ok(false);
        }
        let providers = all.iter().filter_map(|(id, definition)| {
            let provider = definition.provider(*id);
            let provider = provider.inspect_err(|error| {
                tracing::warn!(connection = %id, error = %error, "device.connection.invalid");
            });
            provider.ok()
        });
        self.connections
            .replace(&Connections::new(providers.collect(), None)?);
        self.state.providers.register().await?;
        *known = all;
        Ok(true)
    }

    /// Takes over what the exchange with the server changed.
    pub async fn follow(&self, chats: impl IntoIterator<Item = Uuid>) -> DomainResult<()> {
        if self.connect().await? {
            let providers = Arc::clone(&self.state.providers);
            tokio::spawn(async move { providers.refresh().await });
        }
        for chat_id in chats {
            let event = UserEvent::ChatUpdated { chat_id };
            self.state.runs.publish(self.user, event);
        }
        Ok(())
    }

    pub async fn connections(&self) -> DomainResult<Vec<ConnectionResponse>> {
        let owner = Actor::new(self.user, true);
        let all = self.state.providers.list(&owner).await?;
        let known = self.known.lock().await;
        let answer = all.into_iter().map(|details| {
            let provider = providers::response(details);
            let definition = known.iter().find(|(id, _)| id.to_string() == provider.key);
            let models = definition.map(|(_, definition)| definition.models().to_vec());
            ConnectionResponse {
                provider,
                models: models.unwrap_or_default(),
            }
        });
        Ok(answer.collect())
    }

    /// Saves a connection and asks it for its models.
    pub async fn save_connection(&self, id: Uuid, definition: Definition) -> DomainResult<()> {
        definition.provider(id)?;
        self.store.save_connection(id, definition).await?;
        if self.connect().await? {
            self.state.providers.refresh().await;
        }
        Ok(())
    }

    pub async fn connection(&self, id: Uuid) -> DomainResult<Definition> {
        let all = self.store.connections().await?;
        let found = all.into_iter().find(|(known, _)| *known == id);
        let (_, definition) = found.ok_or_else(|| missing(id))?;
        Ok(definition)
    }

    pub async fn delete_connection(&self, id: Uuid) -> DomainResult<()> {
        if !self.store.delete_connection(id).await? {
            return Err(missing(id));
        }
        self.connect().await.map(drop)
    }

    /// Stops the answers that are being written, and keeps what they have.
    pub async fn stop(&self) {
        for (chat, _) in self.state.runs.all() {
            if !self.state.runs.stop(chat, STOP).await {
                tracing::warn!(chat = %chat, "device.answer.stop.incomplete");
            }
        }
    }
}

/// Whether the browser will come back to this device.
fn starts_sign_in(request: &Request<Bytes>) -> bool {
    let path = request.uri().path();
    request.method() == Method::POST
        && path.starts_with("/api/tool-servers/")
        && path.ends_with("/oauth/start")
}

fn missing(id: Uuid) -> DomainError {
    DomainError::not_found("Connection", id)
}
