//! `/api/capabilities`: what this Copilot server lets the caller do, so clients show only the
//! forms that work. `ai` is true when the providers file has a connection. `stdioServers`
//! is true when `MCP_STDIO_ENABLED` is on and the caller is an administrator
//! (`ToolService::stdio_available`). `features` are the optional ones this build has and
//! `FEATURE_*` left on.

use axum::extract::State;
use copilot_contracts::{CapabilitiesResponse, DetailsResponse, Features};
#[cfg(feature = "rag")]
use copilot_core::{Embeddings, Scans};
use copilot_middleware::HttpError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::config::AppState;
use crate::helpers::caller::Caller;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get))
}

#[utoipa::path(
    get,
    path = "/capabilities",
    operation_id = "capabilities_get",
    tag = "settings",
    security(("bearerAuth" = [])),
    responses(
        (status = OK, description = "What the caller may do on this server", body = DetailsResponse<CapabilitiesResponse>)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Caller(caller): Caller,
) -> Result<axum::Json<DetailsResponse<CapabilitiesResponse>>, HttpError> {
    let features = state.features;
    #[cfg(feature = "rag")]
    let embedding_service = state
        .documents
        .as_ref()
        .and_then(|documents| documents.embeddings())
        .and_then(Embeddings::service);
    #[cfg(feature = "rag")]
    let scan_service = state
        .documents
        .as_ref()
        .and_then(|documents| documents.service().scans())
        .and_then(Scans::service);
    #[cfg(not(feature = "rag"))]
    let (embedding_service, scan_service) = (None, None);
    Ok(axum::Json(DetailsResponse {
        data: CapabilitiesResponse {
            ai: state.providers.configured(),
            stdio_servers: state.tools.stdio_available(&caller),
            features: Features {
                memory: features.memory,
                retrieval: features.retrieval,
                rag: features.rag,
                specialists: features.specialists,
                plugins: features.plugins,
            },
            embedding_service,
            scan_service,
        },
    }))
}
