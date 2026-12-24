//! `/embedding`: the model that searches documents by meaning.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// `GET /embedding` and `POST /embedding/confirm`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingResponse {
    /// The name of the connection that receives the texts.
    pub service: String,
    /// `<connection id>/<model id>`, as the providers file names it.
    pub model: String,
    /// Whether texts are sent. A model that has texts to catch up on waits for an administrator.
    pub confirmed: bool,
    /// The files that are left.
    #[cfg_attr(test, ts(type = "number"))]
    pub files: u64,
    /// The notes that are left.
    #[cfg_attr(test, ts(type = "number"))]
    pub notes: u64,
    /// The size of both, about.
    #[cfg_attr(test, ts(type = "number"))]
    pub tokens: u64,
    /// US dollars for them, about; 0 for a local model.
    pub cost: f64,
    /// Why the last request failed; `null` once one succeeds.
    pub error: Option<String>,
}
