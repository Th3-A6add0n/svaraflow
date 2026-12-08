//! Error type for pack manifests and downloads.

use std::io;

/// Errors returned by the model pack layer.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The manifest is structurally valid JSON but fails a rule.
    #[error("invalid pack manifest: {0}")]
    InvalidManifest(String),
    /// A URL is missing or not http or https.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    /// Reading or writing a local file failed.
    #[error("model file io failed: {0}")]
    Io(#[from] io::Error),
    /// The HTTP request failed before a usable response arrived.
    #[error("download failed: {0}")]
    Http(String),
    /// The server kept failing after the configured retries.
    #[error("download failed after {attempts} attempts: {last}")]
    TooManyRetries {
        /// Number of attempts made.
        attempts: u32,
        /// Last transport error.
        last: String,
    },
    /// There is not enough free disk space for the file.
    #[error("not enough disk space: need {needed} bytes, {available} available")]
    DiskFull {
        /// Required bytes (file size plus margin).
        needed: u64,
        /// Bytes reported free on the destination filesystem.
        available: u64,
    },
    /// The caller cancelled the transfer.
    #[error("download cancelled")]
    Cancelled,
    /// The server does not satisfy the requested byte range.
    #[error("server rejected the byte range")]
    RangeRejected,
    /// The downloaded bytes do not match the manifest hash.
    #[error("checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch {
        /// Hash recorded in the manifest.
        expected: String,
        /// Hash of the downloaded bytes.
        actual: String,
    },
    /// The manifest expects a different number of bytes than were received.
    #[error("size mismatch: expected {expected} bytes, received {actual}")]
    SizeMismatch {
        /// Size recorded in the manifest.
        expected: u64,
        /// Bytes present in the partial file.
        actual: u64,
    },
}

/// Convenience alias for model results.
pub type Result<T> = std::result::Result<T, Error>;
