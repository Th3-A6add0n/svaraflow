//! Pack manifest types and validation.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Current `packs.json` schema version.
pub const CATALOG_SCHEMA_VERSION: u32 = 1;

/// A validation failure in a manifest.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ManifestError(pub String);

impl ManifestError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// What a pack provides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackKind {
    /// A speech-to-text model.
    Speech,
    /// A voice activity detector.
    Vad,
    /// A font used by caption rendering.
    Font,
}

/// The runtime that executes a speech pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackEngine {
    /// whisper.cpp.
    WhisperCpp,
    /// ONNX Runtime.
    OnnxRuntime,
}

/// One downloadable file in a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackFile {
    /// HTTP or HTTPS URL.
    pub url: String,
    /// Exact size in bytes.
    pub size: u64,
    /// Lowercase or uppercase SHA-256 hex digest.
    pub sha256: String,
}

/// Licence text that must be shown before or with a download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackLicense {
    /// Short licence name, for example `Apache-2.0`.
    pub name: String,
    /// Licence text or a summary the UI can display.
    pub text: String,
    /// Optional link to the full licence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Minimum machine the pack is expected to run on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MinimumHardware {
    /// Required system memory in MiB.
    pub ram_mb: u64,
    /// Recommended GPU memory in MiB, when the pack uses a GPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_mb: Option<u64>,
    /// Disk space needed for the download in MiB.
    pub disk_mb: u64,
}

/// One language pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackManifest {
    /// Stable identifier, lowercase ASCII letters, digits and hyphens.
    pub id: String,
    /// User-facing name.
    pub name: String,
    /// What the pack provides.
    pub kind: PackKind,
    /// Engine that runs the pack.
    pub engine: PackEngine,
    /// Files that make up the pack.
    pub files: Vec<PackFile>,
    /// Licence text and attribution.
    pub license: PackLicense,
    /// Model attribution shown in the app and notices.
    pub attribution: String,
    /// Language codes or names covered by the pack.
    pub languages: Vec<String>,
    /// Minimum hardware.
    pub minimum_hardware: MinimumHardware,
    /// Whether this is the recommended default pack.
    #[serde(default, rename = "default")]
    pub is_default: bool,
}

fn is_slug(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
}

fn is_http_url(value: &str) -> bool {
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"));
    match rest {
        Some(rest) => {
            !rest.is_empty() && !rest.starts_with('/') && !rest.contains(char::is_whitespace)
        }
        None => false,
    }
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl PackFile {
    fn validate(&self, pack_id: &str) -> std::result::Result<(), ManifestError> {
        if !is_http_url(&self.url) {
            return Err(ManifestError::new(format!(
                "pack {pack_id}: file URL must start with http:// or https://"
            )));
        }
        if self.size == 0 {
            return Err(ManifestError::new(format!(
                "pack {pack_id}: file size must be greater than zero"
            )));
        }
        if !is_sha256(&self.sha256) {
            return Err(ManifestError::new(format!(
                "pack {pack_id}: sha256 must be 64 hexadecimal characters"
            )));
        }
        Ok(())
    }
}

impl PackManifest {
    /// Validate every rule the app relies on.
    pub fn validate(&self) -> std::result::Result<(), ManifestError> {
        if !is_slug(&self.id) {
            return Err(ManifestError::new(
                "pack id must use lowercase ASCII letters, digits and hyphens".to_string(),
            ));
        }
        if self.name.trim().is_empty() {
            return Err(ManifestError::new(format!(
                "pack {}: name is empty",
                self.id
            )));
        }
        if self.files.is_empty() {
            return Err(ManifestError::new(format!(
                "pack {}: at least one file is required",
                self.id
            )));
        }
        for file in &self.files {
            file.validate(&self.id)?;
        }
        if self.license.name.trim().is_empty() || self.license.text.trim().is_empty() {
            return Err(ManifestError::new(format!(
                "pack {}: licence name and text are required",
                self.id
            )));
        }
        if let Some(url) = &self.license.url {
            if !is_http_url(url) {
                return Err(ManifestError::new(format!(
                    "pack {}: licence URL must start with http:// or https://",
                    self.id
                )));
            }
        }
        if self.attribution.trim().is_empty() {
            return Err(ManifestError::new(format!(
                "pack {}: attribution text is required",
                self.id
            )));
        }
        if self.languages.is_empty() {
            return Err(ManifestError::new(format!(
                "pack {}: at least one language is required",
                self.id
            )));
        }
        if self
            .languages
            .iter()
            .any(|language| language.trim().is_empty())
        {
            return Err(ManifestError::new(format!(
                "pack {}: language entries must not be empty",
                self.id
            )));
        }
        if self.minimum_hardware.ram_mb == 0 {
            return Err(ManifestError::new(format!(
                "pack {}: minimum RAM must be greater than zero",
                self.id
            )));
        }
        if self.minimum_hardware.disk_mb == 0 {
            return Err(ManifestError::new(format!(
                "pack {}: minimum disk space must be greater than zero",
                self.id
            )));
        }
        if self.minimum_hardware.vram_mb == Some(0) {
            return Err(ManifestError::new(format!(
                "pack {}: minimum VRAM must be greater than zero when set",
                self.id
            )));
        }
        Ok(())
    }
}

/// The shipped `packs.json` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackCatalog {
    /// Manifest schema version.
    pub schema_version: u32,
    /// Packs in display order.
    pub packs: Vec<PackManifest>,
}

impl PackCatalog {
    /// Parse and validate a catalog from JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        let catalog: PackCatalog = serde_json::from_str(json)?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Read and validate a catalog file.
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// Validate the catalog and every pack in it.
    pub fn validate(&self) -> std::result::Result<(), ManifestError> {
        if self.schema_version != CATALOG_SCHEMA_VERSION {
            return Err(ManifestError::new(format!(
                "unsupported catalog schema version {} (expected {CATALOG_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if self.packs.is_empty() {
            return Err(ManifestError::new(
                "the catalog must contain at least one pack".to_string(),
            ));
        }
        let mut seen = std::collections::HashSet::new();
        let mut defaults = 0;
        for pack in &self.packs {
            pack.validate()?;
            if !seen.insert(pack.id.as_str()) {
                return Err(ManifestError::new(format!("duplicate pack id {}", pack.id)));
            }
            if pack.is_default {
                defaults += 1;
            }
        }
        if defaults > 1 {
            return Err(ManifestError::new(
                "at most one pack may be the default".to_string(),
            ));
        }
        Ok(())
    }

    /// Find a pack by id.
    pub fn find(&self, id: &str) -> Option<&PackManifest> {
        self.packs.iter().find(|pack| pack.id == id)
    }

    /// The pack marked as the default, if any.
    pub fn default_pack(&self) -> Option<&PackManifest> {
        self.packs.iter().find(|pack| pack.is_default)
    }

    /// Total bytes of all files in the catalog.
    pub fn total_bytes(&self) -> u64 {
        self.packs
            .iter()
            .flat_map(|pack| pack.files.iter())
            .fold(0_u64, |total, file| total.saturating_add(file.size))
    }
}

impl From<ManifestError> for Error {
    fn from(value: ManifestError) -> Self {
        Error::InvalidManifest(value.0)
    }
}

impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Error::InvalidManifest(value.to_string())
    }
}
