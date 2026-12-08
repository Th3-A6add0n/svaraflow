//! Typed errors for the speech layer.

use std::path::Path;

/// Error type returned by every speech operation.
#[derive(Debug, thiserror::Error)]
pub enum SttError {
    /// The model file does not exist.
    #[error("model file not found: {0}")]
    MissingModel(String),
    /// The file does not look like a whisper.cpp model.
    #[error("invalid model file: {0}")]
    InvalidModel(String),
    /// The model uses a quantisation that is not allowed to ship (Q5).
    #[error(
        "unsupported model quantisation {0}: Q5 is unreliable in the measured \
         runs (H-006); use a Q8 or F16 model"
    )]
    UnsupportedQuantisation(String),
    /// whisper.cpp refused to load an otherwise well-formed file.
    #[error("model failed to load: {0}")]
    ModelLoad(String),
    /// A decode option is outside its accepted range.
    #[error("invalid decode option `{field}`: {reason}")]
    InvalidOption {
        /// Option name.
        field: &'static str,
        /// Why it was rejected.
        reason: String,
    },
    /// The caller passed non-finite or out-of-range samples.
    #[error("invalid audio: {0}")]
    InvalidAudio(String),
    /// The window had no samples.
    #[error("audio window is empty")]
    EmptyAudio,
    /// The native decoder failed.
    #[error("decode failed: {0}")]
    Decode(String),
    /// VAD or audio preparation failed.
    #[error("speech analysis failed: {0}")]
    Audio(String),
    /// The caption flow rejected the words.
    #[error("caption flow failed: {0}")]
    Captions(String),
    /// The caller cancelled the run between windows.
    #[error("transcription cancelled")]
    Cancelled,
    /// A file operation failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Result alias for the speech layer.
pub type Result<T> = std::result::Result<T, SttError>;

impl SttError {
    /// Build a [`SttError::MissingModel`] from a path.
    pub(crate) fn missing_model(path: &Path) -> Self {
        Self::MissingModel(path.display().to_string())
    }
}
