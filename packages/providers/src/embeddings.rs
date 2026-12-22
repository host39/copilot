//! Embeddings from an OpenAI-compatible service (`POST {base}/embeddings`), which Ollama, OpenAI,
//! Gemini, LiteLLM, and vLLM all have.

use std::time::Duration;

use async_trait::async_trait;
use copilot_core::shared::constants::{
    EMBEDDING_ATTEMPTS, EMBEDDING_BATCH, EMBEDDING_WAIT_MAX_SECS,
};
use copilot_core::{DomainError, DomainResult, EmbeddingGateway, EmbeddingTarget};
use reqwest::header::AUTHORIZATION;
use reqwest::{Response, StatusCode};
use serde::{Deserialize, Serialize};

use crate::Gateway;
use crate::http::{
    PROVIDER_BAD_RESPONSE, PROVIDER_HTTP, PROVIDER_TIMEOUT, bad_response, bearer, body, client,
    deliver, refusal, retry_after,
};

/// The largest half-precision number.
const HALF_MAX: f32 = 65_504.0;

#[derive(Serialize)]
struct Request<'a> {
    model: &'a str,
    input: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    dimensions: Option<u32>,
    encoding_format: &'static str,
}

#[derive(Deserialize)]
struct Reply {
    data: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    index: usize,
    embedding: Vec<f32>,
}

#[async_trait]
impl EmbeddingGateway for Gateway {
    async fn embed(
        &self,
        target: &EmbeddingTarget,
        texts: &[String],
        within: Option<Duration>,
    ) -> DomainResult<Vec<Vec<f32>>> {
        let vectors = self.vectors(target, texts);
        let Some(within) = within else {
            return vectors.await;
        };
        tokio::time::timeout(within, vectors)
            .await
            .unwrap_or_else(|_| {
                Err(DomainError::upstream(
                    "The embedding model did not answer in time.",
                    PROVIDER_TIMEOUT,
                ))
            })
    }
}

impl Gateway {
    async fn vectors(
        &self,
        target: &EmbeddingTarget,
        texts: &[String],
    ) -> DomainResult<Vec<Vec<f32>>> {
        let mut vectors = Vec::with_capacity(texts.len());
        for batch in texts.chunks(EMBEDDING_BATCH) {
            let response = self.request(target, batch).await?;
            let reply = body(&target.provider, response).await?;
            let reply: Reply = serde_json::from_slice(&reply).map_err(|_| bad_response())?;
            vectors.extend(in_order(reply, batch.len(), target.dimensions)?);
        }
        Ok(vectors)
    }

    /// Sends one batch, again after a rate limit.
    async fn request(&self, target: &EmbeddingTarget, batch: &[String]) -> DomainResult<Response> {
        let provider = &target.provider;
        let client = client(&self.clients, provider)?;
        let url = format!("{}/embeddings", provider.base_url.as_str());
        let request = Request {
            model: &target.model,
            input: batch,
            dimensions: target.dimensions,
            encoding_format: "float",
        };
        let mut attempt = 1;
        loop {
            let mut http = client.post(&url).json(&request);
            if let Some(value) = bearer(provider)? {
                http = http.header(AUTHORIZATION, value);
            }
            let response = deliver(provider, http).await?;
            let Some(error) = refusal(provider, &response) else {
                return Ok(response);
            };
            match response.status() {
                StatusCode::TOO_MANY_REQUESTS if attempt < EMBEDDING_ATTEMPTS => {
                    let wait = retry_after(&response).unwrap_or(1 << attempt);
                    if wait > EMBEDDING_WAIT_MAX_SECS {
                        return Err(error);
                    }
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    attempt += 1;
                }
                StatusCode::BAD_REQUEST => {
                    let message = if target.dimensions.is_some() {
                        "The embedding model refused the request. Check dimensions under \
                         [embedding] in the providers file."
                    } else {
                        "The embedding model refused the request."
                    };
                    return Err(DomainError::upstream(message, PROVIDER_HTTP));
                }
                StatusCode::NOT_FOUND => {
                    return Err(DomainError::upstream(
                        "The provider does not have the embedding model, or offers no embeddings.",
                        PROVIDER_HTTP,
                    ));
                }
                _ => return Err(error),
            }
        }
    }
}

/// The vectors in the order of the texts: one for each, all of the right length, or of the same. A service may
/// leave `dimensions` out of account, and vectors of another length cannot be compared.
fn in_order(reply: Reply, texts: usize, dimensions: Option<u32>) -> DomainResult<Vec<Vec<f32>>> {
    let mut items = reply.data;
    items.sort_by_key(|item| item.index);
    let whole = items.len() == texts
        && items
            .iter()
            .enumerate()
            .all(|(at, item)| item.index == at && usable(&item.embedding));
    if !whole {
        return Err(bad_response());
    }
    let mut lengths = items.iter().map(|item| item.embedding.len());
    let Some(dimensions) = dimensions else {
        let first = lengths.next();
        if lengths.any(|length| Some(length) != first) {
            return Err(bad_response());
        }
        return Ok(items.into_iter().map(|item| item.embedding).collect());
    };
    let wrong = lengths.find(|length| u32::try_from(*length) != Ok(dimensions));
    if let Some(length) = wrong {
        return Err(DomainError::upstream(
            format!(
                "The embedding model gives {length} numbers for a text, not {dimensions}. Set \
                 dimensions under [embedding] in the providers file to what the model gives."
            ),
            PROVIDER_BAD_RESPONSE,
        ));
    }
    Ok(items.into_iter().map(|item| item.embedding).collect())
}

/// A vector of zeros has no direction to compare, and the database keeps half precision.
fn usable(vector: &[f32]) -> bool {
    vector.iter().all(|number| number.abs() <= HALF_MAX)
        && vector.iter().any(|number| *number != 0.0)
}
