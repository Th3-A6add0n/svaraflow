//! Error type for presets.

/// Errors returned by the preset layer.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The JSON does not parse into the expected shape.
    #[error("preset JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// The codec configuration itself is invalid.
    #[error("invalid preset codec: {0}")]
    InvalidCodec(String),
    /// A preset fails a rule.
    #[error("invalid preset: {0}")]
    InvalidPreset(String),
    /// The file was written by a newer build.
    #[error("unsupported preset schema version {found}; this build supports up to {supported}")]
    UnsupportedVersion {
        /// Version found in the file.
        found: u32,
        /// Highest version this build knows.
        supported: u32,
    },
    /// A migration step failed.
    #[error("preset migration from version {from} failed: {message}")]
    Migration {
        /// Version the migration started from.
        from: u32,
        /// What went wrong.
        message: String,
    },
}

/// Convenience alias for preset results.
pub type Result<T> = std::result::Result<T, Error>;
