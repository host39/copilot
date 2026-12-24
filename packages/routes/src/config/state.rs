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
    ChatEngine, ChatService, FileLimits, FileService, ModelService, NoteService, ProjectService,
    ProviderService, RetentionService, ScheduleService, SettingsService, StatisticsService,
    ToolService,
};
use copilot_mcp::Devices;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::config::Features;
use crate::helpers::caller::Sessions;
use crate::helpers::compactions::Compactions;
#[cfg(feature = "rag")]
use crate::helpers::documents::Documents;
use crate::helpers::runs::RunRegistry;
use crate::helpers::slots::Slots;

/// Shared state handed to every handler via `State<AppState>`. The composition root
/// (`helpers::services::wire`) builds every service once; handlers never build repositories or
/// services. Cheap to clone.
#[derive(Clone)]
pub struct AppState {
    pub features: Features,
    pub limits: FileLimits,
    /// Cancelled when the server shuts down: streams end with it (`take_until`) and runs stop.
    pub shutdown: CancellationToken,
    pub settings: Arc<SettingsService>,
    pub retention: Arc<RetentionService>,
    pub notes: Arc<NoteService>,
    pub statistics: Arc<StatisticsService>,
    pub providers: Arc<ProviderService>,
    pub models: Arc<ModelService>,
    pub projects: Arc<ProjectService>,
    pub files: Arc<FileService>,
    pub chats: Arc<ChatService>,
    pub tools: Arc<ToolService>,
    /// The open links of the users' desktop apps.
    pub devices: Arc<Devices>,
    pub schedules: Arc<ScheduleService>,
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
    /// Tells an open stream when its session ends.
    pub sessions: Arc<dyn Sessions>,
    /// Scheduled runs waiting to record how they ended; shutdown waits for them before the pool
    /// closes (`helpers::scheduler::settle`).
    pub tasks: TaskTracker,
}

impl AppState {
    /// Tells the background reading that a file or a note may be new to it.
    pub fn texts_changed(&self) {
        #[cfg(feature = "rag")]
        if let Some(documents) = &self.documents {
            documents.wake();
        }
    }
}
