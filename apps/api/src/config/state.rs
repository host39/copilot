use std::sync::Arc;

#[cfg(feature = "memory")]
use copilot_core::MemoryService;
#[cfg(feature = "plugins")]
use copilot_core::PluginService;
#[cfg(feature = "retrieval")]
use copilot_core::RetrievalService;
#[cfg(feature = "specialists")]
use copilot_core::SpecialistService;
use copilot_core::{
    AccessService, ChatEngine, ChatService, EncryptionService, FileService, ModelService,
    ProjectService, ProviderService, ScheduleService, SettingsService, ToolService,
};
use copilot_database::DbPool;
use copilot_mcp::Devices;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::config::AppConfig;
use crate::helpers::auth::Directory;
use crate::helpers::compactions::Compactions;
#[cfg(feature = "rag")]
use crate::helpers::documents::Documents;
use crate::helpers::gate::Gate;
use crate::helpers::runs::RunRegistry;
use crate::helpers::slots::Slots;

/// Shared state handed to every handler via `State<AppState>`. The composition root
/// (`helpers::bootstrap::wire`) builds every service once; handlers never build repositories or
/// services. Cheap to clone.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub db: DbPool,
    /// Cancelled when the server shuts down: streams end with it (`take_until`) and runs stop.
    pub shutdown: CancellationToken,
    pub settings: Arc<SettingsService>,
    pub providers: Arc<ProviderService>,
    pub models: Arc<ModelService>,
    pub projects: Arc<ProjectService>,
    pub files: Arc<FileService>,
    pub chats: Arc<ChatService>,
    pub tools: Arc<ToolService>,
    /// The open links of the users' desktop apps.
    pub devices: Arc<Devices>,
    pub schedules: Arc<ScheduleService>,
    pub encryption: Arc<EncryptionService>,
    /// Who may use plaintext.
    pub gate: Gate,
    /// Sharing and grants (administrators).
    pub access: Arc<AccessService>,
    /// `None` while `FEATURE_MEMORY` is off.
    #[cfg(feature = "memory")]
    pub memories: Option<Arc<MemoryService>>,
    /// `None` while `FEATURE_RETRIEVAL` is off.
    #[cfg(feature = "retrieval")]
    pub retrieval: Option<Arc<RetrievalService>>,
    /// `None` while `FEATURE_RAG` is off.
    #[cfg(feature = "rag")]
    pub documents: Option<Arc<Documents>>,
    /// `None` while `FEATURE_SPECIALISTS` is off.
    #[cfg(feature = "specialists")]
    pub specialists: Option<Arc<SpecialistService>>,
    /// `None` while `FEATURE_PLUGINS` is off.
    #[cfg(feature = "plugins")]
    pub plugins: Option<Arc<PluginService>>,
    /// Runs turns: the model, tool calls, and approvals.
    pub engine: Arc<ChatEngine>,
    /// The chats that are answering now: one run per chat, a few per user.
    pub runs: Arc<RunRegistry>,
    /// Idle chats waiting for a background summary.
    pub compactions: Arc<Compactions>,
    /// The uploads being read now: a few per user and in all.
    pub uploads: Arc<Slots>,
    /// File downloads being sent, a few per user and in all.
    pub downloads: Arc<Slots>,
    /// Replies of the users' computers in memory, a few per user.
    pub replies: Arc<Slots>,
    /// rsauth's accounts and sessions, for streams that check their session again.
    pub identity: Directory,
    /// Scheduled runs waiting to record how they ended; shutdown waits for them before the pool
    /// closes (`helpers::scheduler::settle`).
    pub tasks: TaskTracker,
}

impl AppState {
    /// Tells the background reading that a file may be new to it.
    pub fn files_changed(&self) {
        #[cfg(feature = "rag")]
        if let Some(documents) = &self.documents {
            documents.wake();
        }
    }
}
