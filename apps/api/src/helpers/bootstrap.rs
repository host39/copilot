//! Composition root: parse configuration, install the logger, create the database pool, start
//! rsauth, wire every service on the database and security adapters, and build the app.
//! Every entrypoint starts here.

use std::sync::Arc;

use axum::Router;
use std::time::Duration;

#[cfg(feature = "memory")]
use copilot_core::MemoryService;
#[cfg(feature = "plugins")]
use copilot_core::PluginService;
#[cfg(feature = "retrieval")]
use copilot_core::RetrievalService;
#[cfg(feature = "specialists")]
use copilot_core::SpecialistService;
use copilot_core::shared::constants::{SHUTDOWN_DRAIN_SECS, SHUTDOWN_GRACE_SECS};
use copilot_core::{
    AccessService, Accounts, BoxError, ChatEngine, ChatRepositories, ChatService, Clock,
    DeploymentService, EncryptionService, Extensions, FileService, LlmGateway, ModelService,
    Owners, ProjectService, ProviderService, ScheduleService, SecretCipher, SettingsService,
    SignInConfig, StdioPolicy, SystemClock, ToolAuth, ToolHost, ToolService,
};
#[cfg(feature = "rag")]
use copilot_core::{DocumentService, Embeddings, MeaningSearch, Scans};
use copilot_database::{DbPool, Env, PgStore};
use copilot_logger::LoggerOptions;
use copilot_mcp::{Devices, McpAuth, McpHost};
use copilot_providers::Gateway;
use copilot_security::{AesCipher, Purpose};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::config::{AppConfig, AppState};
use crate::helpers::auth::{Directory, Identity};
#[cfg(feature = "rag")]
use crate::helpers::documents::Documents;
use crate::helpers::gate::Gate;
use crate::helpers::models;
use crate::helpers::runs::RunRegistry;
use crate::helpers::scheduler::{Scheduler, settle};
use crate::helpers::slots::Slots;
use crate::helpers::worker::BlockingPool;
use crate::{App, AppDependencies, assemble};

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
        #[cfg(feature = "rag")]
        check_vectors(&config, &db).await?;
        let identity = Identity::start(db.clone(), &config.identity).await?;
        let shutdown = CancellationToken::new();
        let purge = identity.purge(shutdown.clone());
        let App { router, state } = assemble(AppDependencies {
            config: config.clone(),
            db: db.clone(),
            identity,
            adapters: Adapters::create(&config)?,
            shutdown: shutdown.clone(),
        });
        state.providers.register().await?;
        recover(&state).await?;
        let refresh = models::refresh(Arc::clone(&state.providers), shutdown.clone());
        // After recovery: a run it starts must not be marked interrupted.
        let scheduler = Scheduler::new(state.clone()).start(shutdown.clone());
        #[cfg_attr(
            not(feature = "rag"),
            expect(unused_mut, reason = "a light build reads no documents")
        )]
        let mut tasks = vec![scheduler, refresh, purge];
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

/// The outbound adapters the services call: model providers, MCP servers, and their sign-in
/// servers.
#[derive(Clone)]
pub struct Adapters {
    pub gateway: Arc<dyn LlmGateway>,
    pub host: Arc<dyn ToolHost>,
    pub auth: Arc<dyn ToolAuth>,
    /// The links the host reaches device servers through.
    pub devices: Arc<Devices>,
    /// The files of marketplaces and plugin repositories.
    #[cfg(feature = "plugins")]
    pub files: Arc<dyn copilot_core::PluginFetcher>,
    /// Reads the text of documents.
    #[cfg(feature = "rag")]
    pub reader: Arc<dyn copilot_core::DocumentReader>,
    #[cfg(feature = "rag")]
    pub embedder: Arc<dyn copilot_core::EmbeddingGateway>,
}

impl Adapters {
    /// The model providers through `copilot-providers` on the hardened provider clients
    /// (`copilot_security::clients(Purpose::Providers)`), and the MCP tool servers and their
    /// OAuth sign-in through `copilot-mcp` on the hardened tool clients
    /// (`clients(Purpose::Tools)`), with stdio servers' directories under `MCP_STDIO_DIR` when
    /// `MCP_STDIO_ENABLED` is on, which also makes this process non-dumpable
    /// (`copilot_mcp::harden`). So does `FEATURE_RAG`, whose reading processes take in untrusted
    /// files.
    pub fn create(config: &AppConfig) -> Result<Self, BoxError> {
        let providers = copilot_security::clients(Purpose::Providers)?;
        let tools = copilot_security::clients(Purpose::Tools)?;
        let mut host = McpHost::new(tools.clone());
        if config.stdio_enabled || config.features.rag {
            // The programs run as this process's user: without this they could read its
            // environment (`SECRET_KEY`, the database password) from `/proc`.
            copilot_mcp::harden()?;
        }
        if config.stdio_enabled
            && let Some(dir) = &config.stdio_dir
        {
            host = host.with_stdio(dir.clone());
        }
        let gateway = Arc::new(Gateway::new(providers));
        Ok(Self {
            #[cfg(feature = "rag")]
            embedder: gateway.clone(),
            gateway,
            devices: host.devices(),
            host: Arc::new(host),
            #[cfg(feature = "plugins")]
            files: Arc::new(crate::helpers::plugins::PluginFiles(tools.clone())),
            #[cfg(feature = "rag")]
            reader: Arc::new(copilot_documents::ChildReader::current()?),
            auth: Arc::new(McpAuth::new(tools)),
        })
    }

    /// Stand-ins for every adapter, for tests that never reach a provider or a tool server.
    #[cfg(test)]
    pub fn unavailable() -> Self {
        use crate::helpers::unavailable::Unavailable;

        Self {
            gateway: Arc::new(Unavailable),
            host: Arc::new(Unavailable),
            auth: Arc::new(Unavailable),
            devices: Arc::default(),
            #[cfg(feature = "plugins")]
            files: Arc::new(Unavailable),
            #[cfg(feature = "rag")]
            reader: Arc::new(Unavailable),
            #[cfg(feature = "rag")]
            embedder: Arc::new(Unavailable),
        }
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

/// Builds every service once, on the database adapter ([`PgStore`]), the security adapter
/// ([`AesCipher`] under `SECRET_KEY`), the system clock, `adapters`, and `accounts` (rsauth,
/// through `helpers::auth`).
pub fn wire(
    config: Arc<AppConfig>,
    db: DbPool,
    adapters: Adapters,
    identity: Directory,
    gate: Gate,
    shutdown: CancellationToken,
) -> AppState {
    let accounts: Arc<dyn Accounts> = Arc::new(identity.clone());
    // Shared items serve other users while their owner is an active administrator.
    let owners = Owners::new(accounts.clone());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let store = Arc::new(PgStore::new(db.clone(), clock.clone()));
    let stores = ChatRepositories::shared(store.clone());
    let deployments =
        DeploymentService::new(store.clone(), adapters.gateway.clone(), clock.clone());
    let cipher: Arc<dyn SecretCipher> = Arc::new(AesCipher::new(config.secret_key.clone()));
    let network = config.private_network;
    let encryption =
        EncryptionService::new(store.clone(), cipher.clone(), clock.clone(), config.files);

    let settings = SettingsService::new(stores.settings.clone(), clock.clone());
    let connections = config.providers.connections.clone();
    let providers = ProviderService::new(
        store.clone(),
        stores.models.clone(),
        adapters.gateway.clone(),
        clock.clone(),
        connections.clone(),
    );
    let models = ModelService::new(stores.models.clone(), connections.clone());
    let access = AccessService::new(
        connections.clone(),
        stores.models.clone(),
        stores.servers.clone(),
        store.clone(),
        owners.clone(),
    );
    let projects = ProjectService::new(
        stores.projects.clone(),
        stores.models.clone(),
        stores.servers.clone(),
        clock.clone(),
    );
    let files = FileService::new(
        stores.files.clone(),
        stores.projects.clone(),
        stores.chats.clone(),
        stores.models.clone(),
        clock.clone(),
        config.files,
    )
    .with_documents(config.features.rag)
    .with_worker(Arc::new(BlockingPool));
    let mut tools = ToolService::new(
        stores.servers.clone(),
        adapters.host.clone(),
        cipher.clone(),
        clock.clone(),
        network,
    )
    .with_owners(owners.clone())
    .with_devices(adapters.devices.clone());
    if let Some(sign_in) = sign_in(&config) {
        tools = tools.with_sign_in(adapters.auth.clone(), store.clone(), sign_in);
    }
    // Before every start of a stdio server's process, its owner's account is read again.
    let tools = tools.with_stdio(StdioPolicy {
        enabled: config.stdio_enabled,
        accounts: accounts.clone(),
    });
    let schedules = ScheduleService::new(
        stores.schedules.clone(),
        stores.projects.clone(),
        stores.models.clone(),
        accounts,
        clock.clone(),
    );
    #[cfg_attr(
        not(any(
            feature = "memory",
            feature = "retrieval",
            feature = "specialists",
            feature = "plugins"
        )),
        expect(unused_mut, reason = "a light build has no extension")
    )]
    let mut extensions = Extensions::default();
    #[cfg(feature = "memory")]
    let memories = config.features.memory.then(|| {
        Arc::new(MemoryService::new(
            store.clone(),
            stores.projects.clone(),
            stores.chats.clone(),
            clock.clone(),
        ))
    });
    #[cfg(feature = "memory")]
    if let Some(memories) = &memories {
        extensions = extensions.with(memories.clone());
    }
    #[cfg(feature = "rag")]
    let embedding = config.providers.embedding.clone();
    #[cfg(feature = "rag")]
    let embeddings = embedding.filter(|_| config.features.rag).map(|model| {
        let (vectors, index) = (store.clone(), store.clone());
        let embeddings = Embeddings::new(
            model,
            vectors,
            index,
            stores.files.clone(),
            adapters.embedder,
        );
        Arc::new(embeddings.with_worker(Arc::new(BlockingPool)))
    });
    #[cfg(feature = "retrieval")]
    let retrieval = config.features.retrieval.then(|| {
        let service = RetrievalService::new(
            store.clone(),
            stores.chats.clone(),
            stores.projects.clone(),
            stores.files.clone(),
            clock.clone(),
        );
        #[cfg(feature = "rag")]
        let service = service.with_meanings(
            embeddings
                .clone()
                .map(|embeddings| embeddings as Arc<dyn MeaningSearch>),
        );
        Arc::new(service.with_worker(Arc::new(BlockingPool)))
    });
    #[cfg(feature = "retrieval")]
    if let Some(retrieval) = &retrieval {
        extensions = extensions.with(retrieval.clone());
    }
    #[cfg(feature = "rag")]
    let documents = config.features.rag.then(|| {
        let service =
            DocumentService::new(store.clone(), stores.files.clone(), adapters.reader.clone());
        let service = service.with_worker(Arc::new(BlockingPool));
        let scans = config.providers.scans.clone().map(|model| {
            Arc::new(Scans::new(
                model,
                store.clone(),
                stores.files.clone(),
                adapters.reader.clone(),
                adapters.gateway.clone(),
            ))
        });
        let service = service.with_embeddings(embeddings).with_scans(scans);
        Arc::new(Documents::new(service))
    });
    #[cfg(feature = "specialists")]
    let specialists = config.features.specialists.then(|| {
        Arc::new(SpecialistService::new(
            store.clone(),
            projects.clone(),
            tools.clone(),
            stores.chats.clone(),
            stores.messages.clone(),
            clock.clone(),
        ))
    });
    #[cfg(feature = "specialists")]
    if let Some(specialists) = &specialists {
        extensions = extensions.with(specialists.clone());
    }
    #[cfg(feature = "plugins")]
    let plugins = config.features.plugins.then(|| {
        Arc::new(PluginService::new(
            store.clone(),
            adapters.files,
            projects.clone(),
            tools.clone(),
            clock.clone(),
            network,
        ))
    });
    #[cfg(feature = "plugins")]
    if let Some(plugins) = &plugins {
        extensions = extensions.with(plugins.clone());
    }
    let engine = ChatEngine::new(
        adapters.gateway,
        adapters.host,
        &stores,
        tools.clone(),
        schedules.clone(),
        files.clone(),
        clock.clone(),
    )
    .with_deployments(deployments)
    .with_extensions(extensions.clone());
    let chats = ChatService::new(stores, tools.clone(), clock, connections)
        .with_limits(config.files)
        .with_documents(config.features.rag)
        .with_extensions(extensions);
    let runs = RunRegistry::new(shutdown.clone());

    AppState {
        config,
        db,
        shutdown,
        settings: Arc::new(settings),
        providers: Arc::new(providers),
        models: Arc::new(models),
        projects: Arc::new(projects),
        files: Arc::new(files),
        chats: Arc::new(chats),
        tools: Arc::new(tools),
        devices: adapters.devices,
        schedules: Arc::new(schedules),
        encryption: Arc::new(encryption),
        gate,
        access: Arc::new(access),
        #[cfg(feature = "memory")]
        memories,
        #[cfg(feature = "retrieval")]
        retrieval,
        #[cfg(feature = "rag")]
        documents,
        #[cfg(feature = "specialists")]
        specialists,
        #[cfg(feature = "plugins")]
        plugins,
        engine: Arc::new(engine),
        runs: Arc::new(runs),
        compactions: Arc::default(),
        uploads: Arc::new(Slots::uploads()),
        downloads: Arc::new(Slots::downloads()),
        replies: Arc::new(Slots::replies()),
        identity,
        tasks: TaskTracker::new(),
    }
}
