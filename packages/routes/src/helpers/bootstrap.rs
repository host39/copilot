//! Composition root: parse configuration, install the logger, create the database pool, start
//! rsauth, wire every service on the database and security adapters, and build the app.
//! Every entrypoint starts here.

use std::sync::Arc;

use axum::Router;
use std::time::Duration;

use copilot_core::shared::constants::{SHUTDOWN_DRAIN_SECS, SHUTDOWN_GRACE_SECS};
use copilot_core::{
    AccessService, Accounts, BoxError, ChatRepositories, Clock, EncryptionService, Owners,
    SecretCipher, SignInConfig, SystemClock,
};
use copilot_database::{DbConfig, DbPool, Env, EnvError, PgStore};
use copilot_logger::LoggerOptions;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::config::{AppConfig, AppState, ServerState};
use crate::helpers::auth::{Identity, IdentityConfig};
use crate::helpers::gate::Gate;
use crate::helpers::models;
use crate::helpers::retention;
use crate::helpers::runs::RunRegistry;
use crate::helpers::scheduler::{Scheduler, settle};
#[cfg(feature = "rag")]
use crate::helpers::services::DocumentStores;
use crate::helpers::services::{Adapters, Setup, Stores, wire};
use crate::{App, AppDependencies, assemble};

/// Run key replacement without starting the web server or any background services.
pub async fn reseal() -> Result<(), BoxError> {
    let env = Env::load();
    copilot_database::operations::start(&env)?;
    let identity = IdentityConfig::parse(&env).map_err(|fields| EnvError {
        key: "api.config.env.invalid",
        fields,
    })?;
    let db = copilot_database::create_pool(&DbConfig::parse(&env)?);
    let result = async {
        copilot_database::operations::migrate::require_current(&db).await?;
        identity.reseal(&db).await?;
        Ok(())
    }
    .await;
    db.close().await;
    result
}

pub struct ApiContext {
    pub config: AppConfig,
    pub app: Router,
    pub db: DbPool,
    /// The root token: cancelling it ends open streams, runs, and background tasks.
    pub shutdown: CancellationToken,
    /// The live runs, drained on shutdown.
    pub runs: Arc<RunRegistry>,
    /// The shared state, for the scheduled runs' records that shutdown waits on.
    state: AppState,
    /// The background loops, which end with `shutdown`.
    tasks: Vec<JoinHandle<()>>,
}

impl ApiContext {
    /// Builds the context from the process environment. Must run inside a Tokio runtime, and
    /// needs the database: rsauth checks its `auth` schema at startup (run `make migrate`
    /// first).
    pub async fn create() -> Result<Self, BoxError> {
        let config = AppConfig::parse(&Env::load())?;
        copilot_logger::init(LoggerOptions {
            environment: config.environment,
            level: config.log_level,
        })?;

        let db = copilot_database::create_pool(&config.db);
        copilot_database::operations::migrate::require_current(&db).await?;
        #[cfg(feature = "rag")]
        check_vectors(&config, &db).await?;
        let identity = Identity::start(db.clone(), &config.identity).await?;
        let shutdown = CancellationToken::new();
        let purge = identity.purge(shutdown.clone());
        let App { router, state } = assemble(AppDependencies {
            config: config.clone(),
            db: db.clone(),
            identity,
            adapters: Adapters::create(&setup(&config))?,
            shutdown: shutdown.clone(),
        });
        state.providers.register().await?;
        recover(&state).await?;
        let refresh = models::refresh(Arc::clone(&state.providers), shutdown.clone());
        // After recovery: a run it starts must not be marked interrupted.
        let scheduler = Scheduler::new(state.clone()).start(shutdown.clone());
        let retention = retention::start(state.clone(), shutdown.clone());
        #[cfg_attr(
            not(feature = "rag"),
            expect(unused_mut, reason = "a light build reads no documents")
        )]
        let mut tasks = vec![scheduler, retention, refresh, purge];
        #[cfg(feature = "rag")]
        if let Some(documents) = &state.documents {
            tasks.push(Arc::clone(documents).start(shutdown.clone()));
        }

        Ok(Self {
            config,
            app: router,
            db,
            shutdown,
            runs: Arc::clone(&state.runs),
            state,
            tasks,
        })
    }

    /// Stops the runs ([`drain`]) and the background loops, waits for the scheduled runs to record how
    /// they ended, then releases resources. Call once the server has stopped accepting requests.
    pub async fn close(self) {
        drain(&self.runs).await;
        self.shutdown.cancel();
        for task in self.tasks {
            if let Err(error) = task.await {
                tracing::warn!(error = %error, "api.server.task.failed");
            }
        }
        if !settle(&self.state).await {
            tracing::warn!("api.scheduler.settle.incomplete");
        }
        self.db.close().await;
    }
}

/// The embedding model needs tables that `migrate` makes only on a Postgres with pgvector.
#[cfg(feature = "rag")]
async fn check_vectors(config: &AppConfig, db: &DbPool) -> Result<(), BoxError> {
    let needed = config.features.rag && config.providers.embedding.is_some();
    if needed && !copilot_database::operations::migrate::vectors_ready(db).await? {
        return Err(
            "The providers file has [embedding], but the database has no vector tables. Use a \
             Postgres with pgvector 0.7 or newer and run the migrations with FEATURE_RAG=true, \
             or remove [embedding]."
                .into(),
        );
    }
    Ok(())
}

/// Marks the answers a stopped process left `streaming` as interrupted (`error`), before the
/// server takes requests. The next request of such a chat synthesizes results for their calls,
/// and Retry answers again.
pub async fn recover(state: &AppState) -> Result<u64, BoxError> {
    let recovered = state.chats.recover().await?;
    if recovered > 0 {
        tracing::info!(messages = recovered, "api.server.recovered");
    }
    Ok(recovered)
}

/// Shuts the run registry down: no new runs, `SHUTDOWN_GRACE_SECS` for live runs to finish,
/// then they are cancelled (saving their partial answers as `cancelled`) and get
/// `SHUTDOWN_DRAIN_SECS` more. Safe to call more than once: the times count from the first call.
pub async fn drain(runs: &RunRegistry) {
    let grace = Duration::from_secs(SHUTDOWN_GRACE_SECS);
    let limit = Duration::from_secs(SHUTDOWN_DRAIN_SECS);
    if !runs.drain(grace, limit).await {
        tracing::warn!("api.server.drain.incomplete");
    }
}

/// Where tool server sign-ins come back to: `<PUBLIC_URL>/api/oauth/callback` (with the
/// authorization server's tag appended, except for the Client ID Metadata Document's sign-ins),
/// and the Client ID Metadata Document at `<PUBLIC_URL>/api/oauth/client` when `PUBLIC_URL` is
/// `https` and `OAUTH_CLIENT_METADATA` allows it. `None` without `PUBLIC_URL`: sign-in is off.
pub fn sign_in(config: &AppConfig) -> Option<SignInConfig> {
    let public = config.public_url.as_ref()?;
    let callback = public.join("/api/oauth/callback").ok()?;
    let client_metadata = (public.scheme() == "https" && config.client_metadata)
        .then(|| public.join("/api/oauth/client").ok())
        .flatten();
    Some(SignInConfig {
        callback,
        client_metadata,
    })
}

/// The services' part of the configuration.
pub fn setup(config: &AppConfig) -> Setup {
    let cipher = config.identity.cipher();
    Setup {
        features: config.features,
        limits: config.files,
        connections: config.providers.connections.clone(),
        #[cfg(feature = "rag")]
        embedding: config.providers.embedding.clone(),
        #[cfg(feature = "rag")]
        scans: config.providers.scans.clone(),
        sign_in: sign_in(config),
        stdio_dir: config.stdio_dir.clone().filter(|_| config.stdio_enabled),
        ..Setup::new(config.private_network, cipher)
    }
}

/// Every service of the server, on Postgres ([`PgStore`]) and rsauth.
pub fn state(dependencies: AppDependencies) -> ServerState {
    let AppDependencies {
        config,
        db,
        identity,
        adapters,
        shutdown,
    } = dependencies;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let store = Arc::new(PgStore::new(
        db.clone(),
        clock.clone(),
        config.identity.cipher(),
    ));
    let stores = Stores {
        chat: ChatRepositories::shared(store.clone()),
        providers: store.clone(),
        deployments: store.clone(),
        sign_ins: store.clone(),
        retention: store.clone(),
        statistics: store.clone(),
        #[cfg(feature = "memory")]
        memories: store.clone(),
        #[cfg(feature = "retrieval")]
        retrieval: store.clone(),
        #[cfg(feature = "plugins")]
        plugins: store.clone(),
    };
    let setup = Setup {
        #[cfg(feature = "rag")]
        documents: Some(DocumentStores {
            documents: store.clone(),
            scans: store.clone(),
            vectors: store.clone(),
        }),
        ..setup(&config)
    };
    let cipher: Arc<dyn SecretCipher> = setup.cipher.clone();
    let directory = Arc::new(identity.directory());
    let accounts: Arc<dyn Accounts> = directory.clone();
    let access = AccessService::new(
        setup.connections.clone(),
        stores.chat.models.clone(),
        stores.chat.servers.clone(),
        store.clone(),
        Owners::new(accounts.clone()),
    );
    let encryption = EncryptionService::new(store, cipher, clock.clone(), config.files);
    ServerState {
        app: wire(
            setup, stores, clock, adapters, accounts, directory, shutdown,
        ),
        db,
        public_url: config.public_url,
        encryption: Arc::new(encryption),
        gate: Gate::new(identity.vault()),
        access: Arc::new(access),
    }
}
