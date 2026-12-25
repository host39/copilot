//! Who a request is from. The server puts it on each request behind rsauth's guard
//! (`helpers::auth`), and the app of an encrypted account names its one person.

use async_trait::async_trait;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use copilot_core::{Actor, DomainError, DomainResult};
use copilot_middleware::HttpError;

/// The signed-in person. A route that nobody put them on answers `500`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Caller(pub Actor);

/// The caller's session token, for what takes time and checks it again.
#[derive(Clone, Default)]
pub struct Session(pub String);

/// Knows when a session is over.
#[async_trait]
pub trait Sessions: Send + Sync {
    /// Fails once `session` has ended. For a request that waited after the guard let it through,
    /// such as for its body, before it changes anything.
    async fn check(&self, session: &Session) -> DomainResult<()>;

    /// Resolves once `session` has ended.
    async fn ended(&self, session: Session);
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        part(parts)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Session {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        part(parts)
    }
}

fn part<T: Clone + Send + Sync + 'static>(parts: &Parts) -> Result<T, HttpError> {
    parts.extensions.get().cloned().ok_or_else(|| {
        let missing = "a route is mounted without its caller";
        HttpError::Domain(DomainError::internal("api.caller.missing", missing))
    })
}
