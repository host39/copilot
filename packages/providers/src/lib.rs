//! LLM provider adapters: the OpenAI-compatible Chat Completions and Responses APIs and the
//! Anthropic Messages wire protocol over `reqwest`, with SSE parsing by `sse-stream`. [`Gateway`] implements the
//! `LlmGateway` port of `copilot-core`, which is frozen, and `EmbeddingGateway` over the
//! OpenAI-compatible embeddings endpoint (feature `rag`).
//!
//! Status: OpenAI-compatible connections on Chat Completions stream text, reasoning (`reasoning`,
//! `reasoning_content`, OpenRouter `reasoning_details`), tool calls, and spoken replies; send
//! tools, tool results, images, PDFs, and `input_audio`; replay provider state per dialect; and
//! list models with what the provider reports. Connections on the Responses API (`store: false`)
//! stream text, reasoning summaries (and raw reasoning text from servers that send it), function
//! calls, and refusals; send tools, tool results with images, images, and PDFs; and replay an
//! answer's output items, encrypted reasoning included. Anthropic connections stream text, adaptive
//! thinking (summarized), and tool calls; send tools, tool results, images, and PDFs with cache
//! breakpoints; replay the answer's content blocks (thinking signatures and `redacted_thinking`
//! included); report refusals with their `stop_details`; and list models with their reported
//! capabilities. A part the protocol cannot carry fails with `PROVIDER_UNSUPPORTED` before
//! anything is sent.
//!
//! Images: Chat Completions answers carry them as `images`, Responses answers through OpenAI's own
//! `image_generation` tool, and models that only draw answer on the Images API (`images`).
//!
//! Rules:
//!
//! - Send every request through the client that `copilot_core::Outbound::pick` returns for the
//!   target's base URL and network scope, from the `Outbound<reqwest::Client>` the composition
//!   root injects (built by `copilot-security`). Never build a client here.
//! - Add the connection's custom headers to every request (`http::send` does), marked sensitive, and never one whose name the adapter sets
//!   itself (`copilot_core::ProviderHeaders::reserved`).
//! - Add the turn's LiteLLM tags to every answer request, and to an own server's the request for
//!   the streamed cost (`served::prepare`: `x-litellm-tags`,
//!   `x-litellm-include-cost-in-streaming-usage`), and report how an answer was served
//!   (`LlmEvent::Served`): the allow-listed LiteLLM response headers first (`served::headers`,
//!   never any other header), then the model the body names and its `usage.cost`. Send answer requests with `served::send`, so a refused one still
//!   reports those headers before its error.
//! - Cap the size of each SSE event (`copilot_core::cap_events`) and of each whole body
//!   (`copilot_core::read_capped`); `sse-stream` does not bound an event in progress.
//! - Log a request the outbound policy refused (`copilot_core::Blocked::find`) as
//!   `provider.http.blocked`, other failures as `provider.http.failed`. Never echo a response
//!   body or a resolved address to the client, and never log prompts, answers, or keys.
//! - No provider types leave this crate: map them to the core port types.
//! - No `axum`, `sqlx`, `utoipa`, contracts, database, middleware, other adapter, or rsauth
//!   crates (`pnpm boundaries`).

mod anthropic;
#[cfg(feature = "rag")]
mod embeddings;
mod gateway;
mod http;
mod images;
mod openai;
mod responses;
mod schema;
mod served;
mod sse;

pub use crate::gateway::{Gateway, UNSUPPORTED};
