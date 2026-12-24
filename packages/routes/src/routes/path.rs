//! Path and query parameters that fail with the shared error body instead of axum's plain text.

use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;
use copilot_core::DomainError;
use copilot_middleware::HttpError;
use serde::de::DeserializeOwned;
use uuid::Uuid;

/// The `{id}` of a route. A value that is not a UUID is a `400` (`VALIDATION_ERROR`, field `id`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Id(pub Uuid);

impl<S: Send + Sync> FromRequestParts<S> for Id {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Path::<Uuid>::from_request_parts(parts, state).await {
            Ok(Path(id)) => Ok(Self(id)),
            Err(_) => Err(HttpError::Domain(
                DomainError::validation("The id in the path is not valid.").with_field("id"),
            )),
        }
    }
}

/// The `{id}` and `{messageId}` of a message route. A value that is not a UUID is a `400`
/// (`VALIDATION_ERROR`, field `id` or `messageId`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MessageIds {
    pub chat: Uuid,
    pub message: Uuid,
}

impl<S: Send + Sync> FromRequestParts<S> for MessageIds {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (chat, message) = pair(parts, state, "messageId").await?;
        Ok(Self { chat, message })
    }
}

/// The `{id}` and `{memoryId}` of a chat's memory. A value that is not a UUID is a `400`
/// (`VALIDATION_ERROR`, field `id` or `memoryId`).
#[cfg(feature = "memory")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryIds {
    pub chat: Uuid,
    pub memory: Uuid,
}

#[cfg(feature = "memory")]
impl<S: Send + Sync> FromRequestParts<S> for MemoryIds {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (chat, memory) = pair(parts, state, "memoryId").await?;
        Ok(Self { chat, memory })
    }
}

/// The `{id}` and `{pluginId}` of a persona's plugin. A value that is not a UUID is a `400`
/// (`VALIDATION_ERROR`, field `id` or `pluginId`).
#[cfg(feature = "plugins")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PluginIds {
    pub persona: Uuid,
    pub plugin: Uuid,
}

#[cfg(feature = "plugins")]
impl<S: Send + Sync> FromRequestParts<S> for PluginIds {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (persona, plugin) = pair(parts, state, "pluginId").await?;
        Ok(Self { persona, plugin })
    }
}

/// The `{id}` and the second id, `{<second>}`, of a route.
async fn pair<S: Send + Sync>(
    parts: &mut Parts,
    state: &S,
    second: &str,
) -> Result<(Uuid, Uuid), HttpError> {
    let invalid = |field: &str| {
        HttpError::Domain(
            DomainError::validation("The id in the path is not valid.").with_field(field),
        )
    };
    let Ok(Path((first, other))) = Path::<(String, String)>::from_request_parts(parts, state).await
    else {
        return Err(invalid("id"));
    };
    Ok((
        first.parse().map_err(|_| invalid("id"))?,
        other.parse().map_err(|_| invalid(second))?,
    ))
}

/// The query string of a route, read into `T`. A value that does not fit is a `400`
/// (`VALIDATION_ERROR`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Params<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for Params<T> {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(value)) => Ok(Self(value)),
            Err(_) => Err(HttpError::Domain(DomainError::validation(
                "The query string is not valid.",
            ))),
        }
    }
}
