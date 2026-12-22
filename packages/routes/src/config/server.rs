use std::sync::Arc;

use axum::extract::FromRef;
use copilot_core::{AccessService, EncryptionService};
use copilot_database::DbPool;
use url::Url;

use crate::config::AppState;
use crate::helpers::gate::Gate;

/// What the handlers of the server's own routes share on top of [`AppState`]. Cheap to clone.
#[derive(Clone)]
pub struct ServerState {
    pub app: AppState,
    pub db: DbPool,
    /// `PUBLIC_URL`.
    pub public_url: Option<Url>,
    pub encryption: Arc<EncryptionService>,
    /// Who may use plaintext.
    pub gate: Gate,
    /// Sharing and grants (administrators).
    pub access: Arc<AccessService>,
}

impl FromRef<ServerState> for AppState {
    fn from_ref(state: &ServerState) -> Self {
        state.app.clone()
    }
}
