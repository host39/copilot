use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use copilot_contracts::ErrorResponse;
use copilot_core::DomainError;
use copilot_middleware::HttpError;
use thiserror::Error;

pub(crate) type Answer<T> = Result<T, DeviceError>;

/// Why a request of the window has no answer.
#[derive(Debug, Error)]
pub enum DeviceError {
    #[error("Connect to your server first.")]
    NoServer,
    #[error("Sign in first.")]
    SignedOut,
    #[error("The server cannot be reached.")]
    Unreachable(String),
    /// The server's own answer, which the window gets as it is.
    #[error("{}", .1.error)]
    Refused(StatusCode, Box<ErrorResponse>),
    #[error(transparent)]
    Domain(#[from] DomainError),
}

impl DeviceError {
    pub(crate) fn has_code(&self, code: &str) -> bool {
        match self {
            Self::Refused(_, body) => body.code.as_deref() == Some(code),
            Self::Domain(error) => error.code() == code,
            _ => false,
        }
    }

    /// What a person may read about it.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Domain(DomainError::Internal { .. }) => "An unexpected error occurred".to_owned(),
            error => error.to_string(),
        }
    }
}

impl IntoResponse for DeviceError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Domain(error) => return HttpError::from(error).into_response(),
            Self::Refused(status, body) => {
                return HttpError::Status { status, body }.into_response();
            }
            Self::SignedOut => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED"),
            Self::NoServer => (StatusCode::CONFLICT, "NO_SERVER"),
            Self::Unreachable(ref reason) => {
                tracing::warn!(reason, "device.server.unreachable");
                (StatusCode::BAD_GATEWAY, "SERVER_UNREACHABLE")
            }
        };
        HttpError::status(status, &self.to_string(), code).into_response()
    }
}

/// Where JSON could not be read. The error itself repeats the value, which must not get into a log.
pub(crate) fn place(error: &serde_json::Error) -> String {
    let (kind, line, column) = (error.classify(), error.line(), error.column());
    format!("{kind:?} at {line}:{column}")
}
