//! Errors produced by the host bridge.

use thiserror::Error;

use crate::protocol::{ErrorPayload, HostError};

/// Result alias for the host bridge.
pub type Result<T> = std::result::Result<T, Error>;

/// A bridge failure.
#[derive(Debug, Error)]
pub enum Error {
    /// Local socket, file or thread failure.
    #[error("bridge I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// WebSocket protocol failure.
    #[error("bridge WebSocket failed: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),
    /// A JSON document could not be encoded or decoded.
    #[error("bridge JSON failed: {0}")]
    Json(#[from] serde_json::Error),
    /// A message violated the protocol.
    #[error("bridge protocol error: {0}")]
    Protocol(String),
    /// The client did not authenticate.
    #[error("bridge authentication failed")]
    Unauthorized,
    /// Another bridge client is already connected.
    #[error("another bridge client is already connected")]
    Busy,
    /// No bridge client is connected.
    #[error("no bridge client is connected")]
    NotConnected,
    /// A request timed out waiting for the host.
    #[error("the host did not answer in time")]
    Timeout,
    /// The connection closed before the request completed.
    #[error("the bridge connection closed")]
    Closed,
    /// The host returned a structured error.
    #[error("host error {code}: {message}")]
    Host {
        /// Stable error code.
        code: String,
        /// Human-readable message.
        message: String,
    },
    /// Host discovery or configuration failed.
    #[error("host detection failed: {0}")]
    Hosts(String),
    /// A cut plan could not be built from the input.
    #[error("invalid cut plan: {0}")]
    Plan(String),
}

impl From<HostError> for Error {
    fn from(error: HostError) -> Self {
        Self::Host {
            code: error.code,
            message: error.message,
        }
    }
}

impl From<ErrorPayload> for Error {
    fn from(error: ErrorPayload) -> Self {
        Self::Host {
            code: error.code,
            message: error.message,
        }
    }
}
