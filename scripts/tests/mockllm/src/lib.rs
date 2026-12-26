//! A scriptable fake model server for manual testing and the smoke test (`scripts/tests/smoke.sh`).
//!
//! It speaks both wire formats Copilot's adapters use, on one port:
//!
//! - **OpenAI-compatible** (base URL `http://127.0.0.1:4010/v1`): `GET /v1/models`,
//!   `POST /v1/chat/completions`, `POST /v1/embeddings`, the Images API (`images`), and the
//!   Responses API's `POST /v1/responses` (stateless, as with `store: false`), streamed or not,
//!   with `Authorization: Bearer <key>`.
//! - **Anthropic** (base URL `http://127.0.0.1:4010`): `GET /v1/models` and `POST /v1/messages`,
//!   streamed or not, with `x-api-key: <key>` and `anthropic-version`.
//! - **MCP** at `/mcp` (Streamable HTTP, both protocol eras) with the tools `echo` and `add`.
//!   The isolated test servers at `/tracker/mcp` and `/notion/mcp` each offer one tool.
//! - **A server without the Responses API** under `/chat-only` (base URL
//!   `http://127.0.0.1:4010/chat-only/v1`): the model list and Chat Completions only.
//! - **A gateway behind Cloudflare Access** under `/access`: every model route again, answering
//!   `403` unless the request carries [`ACCESS_ID`] and [`ACCESS_SECRET`] as
//!   `CF-Access-Client-Id` and `CF-Access-Client-Secret`.
//! - **A LiteLLM proxy** under `/litellm` (`litellm`): every model route again, with LiteLLM's
//!   routing headers, the upstream's model name, cached tokens, and a cost.
//!
//! Keywords in the last user message pick the reply (`scripts/tests/mockllm/README.md`). Dev only: no
//! Copilot crate depends on it, and the image never contains it.

pub mod anthropic;
mod config;
mod embeddings;
mod http;
mod images;
pub mod litellm;
pub mod mcp;
pub mod openai;
pub mod plugins;
pub mod reply;
pub mod responses;
pub mod script;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};

pub use crate::config::{Config, ConfigError, DEFAULT_KEY, DEFAULT_PORT};

/// The `CF-Access-Client-Id` the `/access` routes require.
pub const ACCESS_ID: &str = "fake-access-id";
/// The `CF-Access-Client-Secret` the `/access` routes require.
pub const ACCESS_SECRET: &str = "fake-access-secret";

/// The largest request body: requests carry images, PDFs, and audio clips inline as base64.
pub(crate) const BODY_MAX_BYTES: usize = 64 * 1_024 * 1_024;

/// A listed model.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    /// Reports reasoning (OpenRouter's `supported_parameters`, Anthropic's thinking types).
    pub reasoning: bool,
    /// Reports audio input and output (OpenRouter's modalities; Anthropic has no audio).
    pub audio: bool,
    /// Reports image output, and draws on the `draw` keyword.
    pub draws: bool,
    /// Reports nothing but image output: only the Images API takes it.
    pub draws_only: bool,
}

/// Every model both formats list.
pub const MODELS: [Model; 5] = [
    Model {
        id: "fake-chat",
        name: "Fake Chat",
        reasoning: false,
        audio: false,
        draws: false,
        draws_only: false,
    },
    Model {
        id: "fake-reasoner",
        name: "Fake Reasoner",
        reasoning: true,
        audio: false,
        draws: false,
        draws_only: false,
    },
    Model {
        id: "fake-audio",
        name: "Fake Audio",
        reasoning: false,
        audio: true,
        draws: false,
        draws_only: false,
    },
    Model {
        id: "fake-artist",
        name: "Fake Artist",
        reasoning: false,
        audio: false,
        draws: true,
        draws_only: false,
    },
    Model {
        id: "fake-image",
        name: "Fake Image",
        reasoning: false,
        audio: false,
        draws: true,
        draws_only: true,
    },
];

/// The one model of `/v1/embeddings`, which no list names.
pub const EMBEDDING_MODEL: &str = "fake-embedding";

/// The context window every model reports.
pub const CONTEXT_WINDOW: u32 = 128_000;
/// The output limit every model reports.
pub const MAX_OUTPUT_TOKENS: u32 = 8_192;

/// A listed model by id.
pub fn model(id: &str) -> Option<Model> {
    MODELS.into_iter().find(|model| model.id == id)
}

#[derive(Clone, Debug)]
pub struct AppState {
    config: Arc<Config>,
    /// Numbers requests: response ids, call ids, and request id headers.
    sequence: Arc<AtomicU64>,
}

impl AppState {
    fn next(&self) -> u64 {
        self.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// The whole server: the model routes (also under `/chat-only` without the Responses API, under
/// `/access` behind a Cloudflare Access check, and under `/litellm` as a LiteLLM proxy answers),
/// `/mcp`, the plugin repository under `/plugins`, and `/health`.
pub fn app(config: Config) -> Router {
    let mcp = mcp::router(config.mcp_token.clone());
    let state = AppState {
        config: Arc::new(config),
        sequence: Arc::new(AtomicU64::new(0)),
    };
    let chat_only = Router::new()
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(openai::complete));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .merge(model_routes())
        .nest("/chat-only", chat_only)
        .nest("/access", model_routes().layer(middleware::from_fn(access)))
        .nest(
            "/litellm",
            model_routes()
                .layer(middleware::from_fn(litellm::proxy))
                .route("/v1/model/info", get(litellm::model_info)),
        )
        .with_state(state)
        .merge(mcp)
        .route("/plugins/{*file}", get(plugins::file))
        .fallback(|| async { (StatusCode::NOT_FOUND, "mockllm: no such route") })
        .layer(DefaultBodyLimit::max(BODY_MAX_BYTES))
}

/// Every model route of both formats.
fn model_routes() -> Router<AppState> {
    Router::new()
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(openai::complete))
        .route("/v1/responses", post(responses::respond))
        .route("/v1/embeddings", post(embeddings::embed))
        .route("/v1/images/generations", post(images::generate))
        .route("/v1/images/edits", post(images::edit))
        .route("/v1/messages", post(anthropic::messages))
}

/// Cloudflare Access in front of a gateway: `403` unless both service token headers match.
async fn access(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let carries =
        |name: &str, expected: &str| headers.get(name).is_some_and(|value| value == expected);
    let allowed = carries("cf-access-client-id", ACCESS_ID)
        && carries("cf-access-client-secret", ACCESS_SECRET);
    if allowed {
        return next.run(request).await;
    }
    tracing::info!(path = %request.uri().path(), "mockllm.access.refused");
    (
        StatusCode::FORBIDDEN,
        "mockllm: Cloudflare Access needs CF-Access-Client-Id and CF-Access-Client-Secret",
    )
        .into_response()
}

/// `GET /v1/models`: Anthropic's list when the request carries Anthropic's headers, else the
/// OpenAI-compatible one.
async fn models(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if headers.contains_key(anthropic::VERSION) || headers.contains_key(anthropic::API_KEY) {
        anthropic::models(&state, &headers).into_response()
    } else {
        openai::models(&state, &headers).into_response()
    }
}
