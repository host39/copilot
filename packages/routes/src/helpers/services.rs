//! Builds the services once, on one store. The server (`helpers::bootstrap`) and the app of an
//! encrypted account both start here, and handlers never build a repository or a service.

use std::path::PathBuf;
use std::sync::Arc;

use copilot_core::{
    Accounts, BoxError, ChatEngine, ChatRepositories, ChatService, Clock, Connections,
    DeploymentRepository, DeploymentService, Extensions, FileLimits, FileService, LlmGateway,
    ModelService, NoteService, Owners, PrivateNetwork, ProjectService, ProviderRepository,
    ProviderService, RetentionRepository, RetentionService, ScheduleService, SecretCipher,
    SettingsService, SignInConfig, SignInRepository, StatisticsRepository, StatisticsService,
    StdioPolicy, ToolAuth, ToolHost, ToolService,
};
#[cfg(feature = "rag")]
use copilot_core::{
    DocumentRepository, DocumentService, EmbeddingModel, Embeddings, MeaningSearch, ScanModel,
    ScanRepository, Scans, VectorRepository,
};
#[cfg(feature = "memory")]
use copilot_core::{MemoryRepository, MemoryService};
#[cfg(feature = "plugins")]
use copilot_core::{PluginRepository, PluginService};
#[cfg(feature = "retrieval")]
use copilot_core::{RetrievalRepository, RetrievalService};
#[cfg(feature = "specialists")]
use copilot_core::{SpecialistRepository, SpecialistService};
use copilot_mcp::{Devices, McpAuth, McpHost};
use copilot_providers::Gateway;
use copilot_security::Purpose;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::config::{AppState, Features};
use crate::helpers::caller::Sessions;
#[cfg(feature = "rag")]
use crate::helpers::documents::Documents;
use crate::helpers::runs::RunRegistry;
use crate::helpers::slots::Slots;
use crate::helpers::worker::BlockingPool;

/// What the services need to know, wherever it was configured.
pub struct Setup {
    pub features: Features,
    pub limits: FileLimits,
    /// Whose connections may reach private and loopback addresses.
    pub network: PrivateNetwork,
    /// Seals the credentials of tool servers.
    pub cipher: Arc<dyn SecretCipher>,
    pub connections: Connections,
    #[cfg(feature = "rag")]
    pub embedding: Option<EmbeddingModel>,
    #[cfg(feature = "rag")]
    pub scans: Option<ScanModel>,
    /// `None`: no documents are read, whatever [`Features::rag`] says.
    #[cfg(feature = "rag")]
    pub documents: Option<DocumentStores>,
    /// `None`: nobody can sign in to a tool server.
    pub sign_in: Option<SignInConfig>,
    /// Where stdio servers get their working directories. `None`: they are off.
    pub stdio_dir: Option<PathBuf>,
}

impl Setup {
    /// Without background models, sign-in to tool servers, and stdio servers.
    pub fn new(network: PrivateNetwork, cipher: Arc<dyn SecretCipher>) -> Self {
        Self {
            features: Features::default(),
            limits: FileLimits::default(),
            network,
            cipher,
            connections: Connections::default(),
            #[cfg(feature = "rag")]
            embedding: None,
            #[cfg(feature = "rag")]
            scans: None,
            #[cfg(feature = "rag")]
            documents: None,
            sign_in: None,
            stdio_dir: None,
        }
    }
}

/// What is read from documents.
#[cfg(feature = "rag")]
#[derive(Clone)]
pub struct DocumentStores {
    pub documents: Arc<dyn DocumentRepository>,
    pub scans: Arc<dyn ScanRepository>,
    pub vectors: Arc<dyn VectorRepository>,
}

/// The storage of each service.
#[derive(Clone)]
pub struct Stores {
    pub chat: ChatRepositories,
    pub providers: Arc<dyn ProviderRepository>,
    pub deployments: Arc<dyn DeploymentRepository>,
    pub sign_ins: Arc<dyn SignInRepository>,
    pub retention: Arc<dyn RetentionRepository>,
    pub statistics: Arc<dyn StatisticsRepository>,
    #[cfg(feature = "memory")]
    pub memories: Arc<dyn MemoryRepository>,
    #[cfg(feature = "retrieval")]
    pub retrieval: Arc<dyn RetrievalRepository>,
    #[cfg(feature = "specialists")]
    pub specialists: Arc<dyn SpecialistRepository>,
    #[cfg(feature = "plugins")]
    pub plugins: Arc<dyn PluginRepository>,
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
    /// (`clients(Purpose::Tools)`). Running stdio servers makes this process non-dumpable
    /// (`copilot_mcp::harden`). So does reading documents, whose processes take in untrusted
    /// files.
    pub fn create(setup: &Setup) -> Result<Self, BoxError> {
        let providers = copilot_security::clients(Purpose::Providers)?;
        let tools = copilot_security::clients(Purpose::Tools)?;
        let mut host = McpHost::new(tools.clone());
        if setup.stdio_dir.is_some() || setup.features.rag {
            // The programs run as this process's user: without this they could read its
            // environment (`SECRET_KEY`, the database password) from `/proc`.
            copilot_mcp::harden()?;
        }
        if let Some(dir) = &setup.stdio_dir {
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

/// Builds every service. `accounts` says who is active, `sessions` when an open stream ends.
pub fn wire(
    setup: Setup,
    storage: Stores,
    clock: Arc<dyn Clock>,
    adapters: Adapters,
    accounts: Arc<dyn Accounts>,
    sessions: Arc<dyn Sessions>,
    shutdown: CancellationToken,
) -> AppState {
    let (features, limits, network) = (setup.features, setup.limits, setup.network);

    // Shared items serve other users while their owner is an active administrator.
    let owners = Owners::new(accounts.clone());
    let stores = storage.chat;
    let deployments =
        DeploymentService::new(storage.deployments, adapters.gateway.clone(), clock.clone());

    let settings = SettingsService::new(stores.settings.clone(), clock.clone());
    let retention = RetentionService::new(
        storage.retention,
        stores.messages.clone(),
        stores.settings.clone(),
        clock.clone(),
    )
    .with_owners(owners.clone());
    let notes = NoteService::new(stores.notes.clone(), clock.clone());
    let statistics = Arc::new(StatisticsService::new(storage.statistics, clock.clone()));
    let connections = setup.connections;
    let providers = ProviderService::new(
        storage.providers,
        stores.models.clone(),
        adapters.gateway.clone(),
        clock.clone(),
        connections.clone(),
    );
    let models = ModelService::new(stores.models.clone(), connections.clone());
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
        limits,
    )
    .with_documents(features.rag)
    .with_worker(Arc::new(BlockingPool));
    let mut tools = ToolService::new(
        stores.servers.clone(),
        adapters.host.clone(),
        setup.cipher,
        clock.clone(),
        network,
    )
    .with_owners(owners)
    .with_devices(adapters.devices.clone());
    if let Some(sign_in) = setup.sign_in {
        tools = tools.with_sign_in(adapters.auth, storage.sign_ins, sign_in);
    }
    // Before every start of a stdio server's process, its owner's account is read again.
    let tools = tools.with_stdio(StdioPolicy {
        enabled: setup.stdio_dir.is_some(),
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
        expect(unused_mut, reason = "a light build adds no other extension")
    )]
    let mut extensions = Extensions::default().with(statistics.clone());
    #[cfg(feature = "memory")]
    let memories = features.memory.then(|| {
        Arc::new(MemoryService::new(
            storage.memories,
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
    let reading = setup.documents.filter(|_| features.rag);
    #[cfg(feature = "rag")]
    let embeddings = reading.clone().map(|reading| {
        let embeddings = Embeddings::new(
            setup.embedding,
            reading.vectors,
            storage.retrieval.clone(),
            stores.files.clone(),
            adapters.embedder,
        );
        Arc::new(embeddings.with_worker(Arc::new(BlockingPool)))
    });
    #[cfg(feature = "retrieval")]
    let retrieval = features.retrieval.then(|| {
        let service = RetrievalService::new(
            storage.retrieval,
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
    let documents = reading.map(|reading| {
        let service = DocumentService::new(
            reading.documents,
            stores.files.clone(),
            adapters.reader.clone(),
        );
        let service = service.with_worker(Arc::new(BlockingPool));
        let scans = Scans::new(
            setup.scans,
            reading.scans,
            stores.files.clone(),
            adapters.reader.clone(),
            adapters.gateway.clone(),
        );
        let service = service
            .with_embeddings(embeddings)
            .with_scans(Some(Arc::new(scans)));
        Arc::new(Documents::new(service))
    });
    #[cfg(feature = "specialists")]
    let specialists = features.specialists.then(|| {
        Arc::new(SpecialistService::new(
            storage.specialists,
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
    let plugins = features.plugins.then(|| {
        Arc::new(PluginService::new(
            storage.plugins,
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
        .with_limits(limits)
        .with_documents(features.rag)
        .with_extensions(extensions);
    let runs = RunRegistry::new(shutdown.clone());

    AppState {
        features,
        limits,
        shutdown,
        settings: Arc::new(settings),
        retention: Arc::new(retention),
        notes: Arc::new(notes),
        statistics,
        providers: Arc::new(providers),
        models: Arc::new(models),
        projects: Arc::new(projects),
        files: Arc::new(files),
        chats: Arc::new(chats),
        tools: Arc::new(tools),
        devices: adapters.devices,
        schedules: Arc::new(schedules),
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
        sessions,
        tasks: TaskTracker::new(),
    }
}
