//! Error type for transcripts, SRT and edits.

/// Errors returned by the captions crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A transcript violates an invariant.
    #[error("invalid transcript: {0}")]
    Invalid(String),
    /// A chunk id does not exist.
    #[error("unknown chunk: {0}")]
    UnknownChunk(String),
    /// An edit cannot be applied to the current state.
    #[error("invalid edit: {0}")]
    InvalidEdit(String),
    /// SRT parsing failed at a specific line.
    #[error("SRT error on line {line}: {message}")]
    Srt {
        /// One-based line number, or zero when the whole input is invalid.
        line: usize,
        /// What was wrong.
        message: String,
    },
    /// A rule file or other JSON document is malformed.
    #[error("caption JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// The requested writable file operation failed.
    #[error("caption io failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Convenience alias for caption results.
pub type Result<T> = std::result::Result<T, Error>;
