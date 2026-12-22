//! `POST /v1/embeddings`: vectors made of the words of a text, so the same words always give the
//! same vector, and texts that share words are close.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::openai::{error, refusal};
use crate::{AppState, EMBEDDING_MODEL};

const DIMENSIONS: usize = 768;
/// What OpenAI takes in one request.
const TEXTS_MAX: usize = 2_048;

pub(crate) async fn embed(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(response) = refusal(&state, &headers) {
        return response;
    }
    let invalid = |status, message: &str| error(status, message, "invalid_request_error", None);
    let request: Value = serde_json::from_slice(&body).unwrap_or_default();
    if request["model"] != EMBEDDING_MODEL {
        return invalid(StatusCode::NOT_FOUND, "The model does not exist.");
    }
    let texts: Option<Vec<&str>> = match &request["input"] {
        Value::String(text) => Some(vec![text]),
        Value::Array(texts) => texts.iter().map(Value::as_str).collect(),
        _ => None,
    };
    let Some(texts) = texts.filter(|texts| (1..=TEXTS_MAX).contains(&texts.len())) else {
        return invalid(StatusCode::BAD_REQUEST, "'input' must be 1 to 2048 texts.");
    };
    let dimensions = match &request["dimensions"] {
        Value::Null => Some(DIMENSIONS),
        given => given.as_u64().and_then(|given| given.try_into().ok()),
    };
    let Some(dimensions) = dimensions.filter(|size| (1..=4_096).contains(size)) else {
        return invalid(StatusCode::BAD_REQUEST, "'dimensions' must be 1 to 4096.");
    };
    tracing::info!(texts = texts.len(), "mockllm.openai.embedded");
    let tokens: usize = texts.iter().map(|text| words(text).count()).sum();
    let data: Vec<Value> = texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let vector = vector(text, dimensions);
            json!({ "object": "embedding", "index": index, "embedding": vector })
        })
        .collect();
    axum::Json(json!({
        "object": "list",
        "data": data,
        "model": EMBEDDING_MODEL,
        "usage": { "prompt_tokens": tokens, "total_tokens": tokens },
    }))
    .into_response()
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// Each word adds one to a place of its own (FNV-1a), then the length becomes 1.
fn vector(text: &str, dimensions: usize) -> Vec<f32> {
    let mut vector = vec![0.0_f32; dimensions];
    for word in words(text) {
        let hash = word.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        let size = u64::try_from(dimensions).unwrap_or(1);
        vector[usize::try_from(hash % size).unwrap_or(0)] += 1.0;
    }
    if vector.iter().all(|number| *number == 0.0) {
        vector[0] = 1.0;
    }
    let length = vector
        .iter()
        .map(|number| number * number)
        .sum::<f32>()
        .sqrt();
    vector.iter().map(|number| number / length).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closeness(left: &str, right: &str) -> f32 {
        let pairs = vector(left, DIMENSIONS).into_iter();
        pairs
            .zip(vector(right, DIMENSIONS))
            .map(|(a, b)| a * b)
            .sum()
    }

    #[test]
    fn texts_with_the_same_words_are_close() {
        assert!((closeness("Turn the valve", "the VALVE: turn!") - 1.0).abs() < 1e-5);
        let near = closeness("Turn the valve", "The valve closes at 80 degrees");
        let far = closeness("Turn the valve", "Bake bread");
        assert!(near > far, "{near} {far}");
        assert_eq!(vector("", 4), [1.0, 0.0, 0.0, 0.0]);
    }
}
