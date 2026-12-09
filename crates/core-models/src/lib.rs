//! Language pack manifests, resumable checksummed downloads and licence data.
//!
//! Model files never ship in the repository. A manifest lists where each file
//! comes from, how large it is and its SHA-256; [`download`] fetches it with
//! HTTP Range resume, validates the checksum and only then replaces the
//! destination file.

#![deny(missing_docs)]

mod download;
mod error;
mod manifest;

pub use download::{
    download, sha256_file, verify_and_install, DownloadOptions, DownloadProgress,
    DOWNLOAD_CHUNK_BYTES,
};
pub use error::{Error, Result};
pub use manifest::{
    ManifestError, MinimumHardware, PackCatalog, PackEngine, PackFile, PackKind, PackLicense,
    PackManifest, CATALOG_SCHEMA_VERSION,
};
