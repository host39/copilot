//! Test stand-ins for the provider and MCP adapters, for route tests that never reach a model
//! provider or a tool server. The composition root wires `copilot-providers` and `copilot-mcp`
//! ([`crate::helpers::bootstrap::Adapters::create`]). Every call fails with a human-readable
//! [`DomainError::Upstream`] (`502`), so a test that reaches one by mistake fails readably.

use async_trait::async_trait;
use copilot_core::{
    AuthServer, BaseUrl, Deployment, Discovery, DomainError, DomainResult, LlmEvent, LlmGateway,
    LlmRequest, ModelTarget, NetworkScope, OAuthClient, ProviderTarget, Registration, RemoteModel,
    TokenRequest, TokenSet, ToolAuth, ToolEndpoint, ToolHost, ToolListing, ToolSession,
};
use futures_util::stream::BoxStream;

/// The code of every failure here.
pub const UNAVAILABLE: &str = "ADAPTER_UNAVAILABLE";

/// Implements [`LlmGateway`], [`ToolHost`], and [`ToolAuth`] by refusing every call.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unavailable;

fn providers() -> DomainError {
    DomainError::upstream(
        "Model providers are not connected in this version yet.",
        UNAVAILABLE,
    )
}

fn tools() -> DomainError {
    DomainError::upstream(
        "Tool servers are not connected in this version yet.",
        UNAVAILABLE,
    )
}

#[async_trait]
impl LlmGateway for Unavailable {
    async fn models(&self, _target: &ProviderTarget) -> DomainResult<Vec<RemoteModel>> {
        Err(providers())
    }

    async fn stream(
        &self,
        _target: &ModelTarget,
        _request: LlmRequest,
    ) -> DomainResult<BoxStream<'static, DomainResult<LlmEvent>>> {
        Err(providers())
    }

    async fn deployments(&self, _target: &ProviderTarget) -> Option<Vec<Deployment>> {
        None
    }
}

#[async_trait]
impl ToolHost for Unavailable {
    async fn list(&self, _endpoint: &ToolEndpoint) -> DomainResult<ToolListing> {
        Err(tools())
    }

    async fn open(&self, _endpoints: Vec<ToolEndpoint>) -> DomainResult<Box<dyn ToolSession>> {
        Err(tools())
    }
}

#[cfg(feature = "plugins")]
#[async_trait]
impl copilot_core::PluginFetcher for Unavailable {
    async fn get(
        &self,
        _url: &url::Url,
        _scope: NetworkScope,
        _limit: usize,
    ) -> DomainResult<Vec<u8>> {
        Err(tools())
    }
}

#[cfg(feature = "rag")]
#[async_trait]
impl copilot_core::DocumentReader for Unavailable {
    async fn read(
        &self,
        _bytes: axum::body::Bytes,
    ) -> DomainResult<Result<Vec<String>, copilot_core::ReadFailure>> {
        Err(tools())
    }

    async fn picture(
        &self,
        _bytes: axum::body::Bytes,
        _page: u32,
    ) -> DomainResult<Option<axum::body::Bytes>> {
        Err(tools())
    }
}

#[cfg(feature = "rag")]
#[async_trait]
impl copilot_core::EmbeddingGateway for Unavailable {
    async fn embed(
        &self,
        _target: &copilot_core::EmbeddingTarget,
        _texts: &[String],
        _within: Option<std::time::Duration>,
    ) -> DomainResult<Vec<Vec<f32>>> {
        Err(providers())
    }
}

#[async_trait]
impl ToolAuth for Unavailable {
    async fn discover(&self, _url: &BaseUrl, _network: NetworkScope) -> DomainResult<Discovery> {
        Err(tools())
    }

    async fn register(
        &self,
        _server: &AuthServer,
        _registration: &Registration,
        _network: NetworkScope,
    ) -> DomainResult<OAuthClient> {
        Err(tools())
    }

    async fn token(
        &self,
        _request: &TokenRequest,
        _network: NetworkScope,
    ) -> DomainResult<TokenSet> {
        Err(tools())
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use copilot_middleware::error_handler::status_code;

    use super::*;

    #[tokio::test]
    async fn tool_sessions_fail_with_a_readable_upstream_error() {
        let Err(error) = ToolHost::open(&Unavailable, Vec::new()).await else {
            panic!("refused");
        };
        assert_eq!(error.code(), UNAVAILABLE);
        assert_eq!(status_code(&error), StatusCode::BAD_GATEWAY);
        assert_eq!(
            error.to_string(),
            "Tool servers are not connected in this version yet."
        );
    }

    #[test]
    fn provider_failures_name_the_providers() {
        let error = providers();
        assert_eq!(error.code(), UNAVAILABLE);
        assert_eq!(status_code(&error), StatusCode::BAD_GATEWAY);
        assert!(error.to_string().starts_with("Model providers"));
    }
}
