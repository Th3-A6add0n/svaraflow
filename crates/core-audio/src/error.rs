//! Error type shared by every audio operation.

use std::io;

/// Errors returned by the audio crate.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// The file does not exist or cannot be opened.
    #[error("missing media: {0}")]
    MissingMedia(String),
    /// The container or codec is not supported by the decoder.
    #[error("unsupported codec or container: {0}")]
    Unsupported(String),
    /// The decoder rejected the stream or a packet.
    #[error("audio decode failed: {0}")]
    Decode(String),
    /// An argument is outside the documented range.
    #[error("invalid audio request: {0}")]
    Invalid(String),
    /// The VAD model could not be loaded or the runtime failed to start.
    #[error("VAD model failed: {0}")]
    VadModel(String),
    /// VAD inference failed while processing a window.
    #[error("VAD inference failed: {0}")]
    VadRun(String),
    /// Reading or writing a file failed.
    #[error("audio io failed: {0}")]
    Io(#[from] io::Error),
}

/// Convenience alias for audio results.
pub type Result<T> = std::result::Result<T, AudioError>;
