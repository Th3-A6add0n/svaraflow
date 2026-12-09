//! Per-user application settings with schema versioning and migration.
//!
//! Settings live in the OS per-user configuration folder as a single JSON
//! document. Writes are atomic: the new document is written next to the old
//! one and renamed into place, so a crash never leaves a half-written file.
//! A document that cannot be read or migrated is moved aside with a
//! `.corrupt-<timestamp>` suffix and the defaults are returned instead of
//! blocking the app on a broken file.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Schema version written by this build.
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// Current settings document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// Document schema version.
    pub schema_version: u32,
    /// Whether transitions and shimmer are reduced.
    #[serde(default)]
    pub reduce_motion: bool,
    /// Compute backend and thread selection.
    #[serde(default)]
    pub compute: ComputeSettings,
    /// Model download and pack preferences.
    #[serde(default)]
    pub models: ModelSettings,
    /// Whether the app may check for updates at start.
    #[serde(default = "default_true")]
    pub update_check: bool,
    /// Optional folder holding user presets; `None` uses the app data folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presets_folder: Option<String>,
    /// Set once the first-run wizard has completed.
    #[serde(default)]
    pub first_run_complete: bool,
    /// Last top-level screen, used to restore the app after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_screen: Option<String>,
    /// Whether the user dismissed the newest update prompt.
    #[serde(default)]
    pub update_prompt_dismissed: bool,
    /// Per-host preference: the version the user last accepted a warning for.
    #[serde(default)]
    pub acknowledged_untested_hosts: Vec<String>,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            reduce_motion: false,
            compute: ComputeSettings::default(),
            models: ModelSettings::default(),
            update_check: true,
            presets_folder: None,
            first_run_complete: false,
            last_screen: None,
            update_prompt_dismissed: false,
            acknowledged_untested_hosts: Vec::new(),
        }
    }
}

/// Compute backend preference from the settings screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputeBackend {
    /// Use a GPU when the build has one, otherwise the CPU.
    #[default]
    Auto,
    /// Require the GPU, falling back to the CPU with a reported reason.
    Gpu,
    /// Force the CPU.
    Cpu,
}

/// Compute settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComputeSettings {
    /// Backend preference.
    #[serde(default)]
    pub backend: ComputeBackend,
    /// Thread count; `None` lets the engine pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<u16>,
}

impl Default for ComputeSettings {
    fn default() -> Self {
        Self {
            backend: ComputeBackend::Auto,
            threads: None,
        }
    }
}

/// Model download and pack settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelSettings {
    /// Automatic download of the recommended packs during first run.
    #[serde(default = "default_true")]
    pub auto_download: bool,
    /// Pack ids the user asked to install.
    #[serde(default)]
    pub selected_packs: Vec<String>,
    /// Optional model folder; `None` uses the app data folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_folder: Option<String>,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            auto_download: true,
            selected_packs: Vec::new(),
            model_folder: None,
        }
    }
}

/// What a settings load did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsLoad {
    /// The settings the app should use.
    pub settings: Settings,
    /// True when a broken file was moved aside and defaults were used.
    pub recovered: bool,
    /// Absolute path of the settings document, for the about screen.
    pub path: String,
}

/// A settings error that is safe to show to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    /// Machine-readable code.
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
}

impl SettingsError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SettingsError {}

/// Version 0 fixture used by imports from the scaffold-era app.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsV0 {
    #[allow(dead_code)]
    schema_version: u32,
    #[serde(default = "default_true")]
    update_check: bool,
    #[serde(default)]
    first_run_complete: bool,
}

fn migrate_value(mut value: serde_json::Value) -> Result<Settings, SettingsError> {
    let version = value
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            SettingsError::new("settings_invalid", "settings document has no schemaVersion")
        })?;
    if version > u64::from(SETTINGS_SCHEMA_VERSION) {
        return Err(SettingsError::new(
            "settings_newer",
            format!(
                "settings version {version} is newer than this build supports ({SETTINGS_SCHEMA_VERSION})"
            ),
        ));
    }
    if version == 0 {
        let old: SettingsV0 = serde_json::from_value(value).map_err(|error| {
            SettingsError::new(
                "settings_invalid",
                format!("version 0 settings are invalid: {error}"),
            )
        })?;
        value = serde_json::to_value(Settings {
            update_check: old.update_check,
            first_run_complete: old.first_run_complete,
            ..Settings::default()
        })
        .map_err(|error| SettingsError::new("settings_invalid", error.to_string()))?;
    }
    let settings: Settings = serde_json::from_value(value).map_err(|error| {
        SettingsError::new(
            "settings_invalid",
            format!("settings document is invalid: {error}"),
        )
    })?;
    validate(&settings)?;
    Ok(settings)
}

/// Check the invariants the rest of the app relies on.
pub fn validate(settings: &Settings) -> Result<(), SettingsError> {
    if settings.schema_version != SETTINGS_SCHEMA_VERSION {
        return Err(SettingsError::new(
            "settings_version",
            format!(
                "expected schemaVersion {SETTINGS_SCHEMA_VERSION}, found {}",
                settings.schema_version
            ),
        ));
    }
    if let Some(threads) = settings.compute.threads {
        if threads == 0 || threads > 256 {
            return Err(SettingsError::new(
                "settings_threads",
                "threads must be between 1 and 256",
            ));
        }
    }
    if settings
        .models
        .selected_packs
        .iter()
        .any(|id| id.trim().is_empty())
    {
        return Err(SettingsError::new(
            "settings_pack",
            "selected pack ids must not be empty",
        ));
    }
    let mut seen = std::collections::HashSet::new();
    if !settings
        .models
        .selected_packs
        .iter()
        .all(|id| seen.insert(id))
    {
        return Err(SettingsError::new(
            "settings_pack",
            "selected pack ids must be unique",
        ));
    }
    Ok(())
}

/// Map the stored backend to the core speech backend.
pub fn speech_backend(settings: &Settings) -> core_stt::Backend {
    match settings.compute.backend {
        ComputeBackend::Auto => core_stt::Backend::Auto,
        ComputeBackend::Gpu => core_stt::Backend::Gpu,
        ComputeBackend::Cpu => core_stt::Backend::Cpu,
    }
}

fn corrupt_path(path: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".corrupt-{stamp}"));
    PathBuf::from(name)
}

/// Read settings, migrate them and fall back to defaults for a broken file.
pub fn load(path: &Path) -> Result<SettingsLoad, SettingsError> {
    let display = path.display().to_string();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SettingsLoad {
                settings: Settings::default(),
                recovered: false,
                path: display,
            });
        }
        Err(error) => {
            return Err(SettingsError::new(
                "settings_read",
                format!("cannot read {display}: {error}"),
            ));
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => {
            let backup = corrupt_path(path);
            let _ = fs::rename(path, &backup);
            return Ok(SettingsLoad {
                settings: Settings::default(),
                recovered: true,
                path: display,
            });
        }
    };
    match migrate_value(value) {
        Ok(settings) => Ok(SettingsLoad {
            settings,
            recovered: false,
            path: display,
        }),
        Err(error) if error.code == "settings_newer" => {
            // A newer document is left untouched: downgrading could lose data.
            Ok(SettingsLoad {
                settings: Settings::default(),
                recovered: true,
                path: display,
            })
        }
        Err(_) => {
            let backup = corrupt_path(path);
            let _ = fs::rename(path, &backup);
            Ok(SettingsLoad {
                settings: Settings::default(),
                recovered: true,
                path: display,
            })
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), SettingsError> {
    let parent = path.parent().ok_or_else(|| {
        SettingsError::new("settings_write", "settings path has no parent folder")
    })?;
    fs::create_dir_all(parent).map_err(|error| {
        SettingsError::new(
            "settings_write",
            format!("cannot create {}: {error}", parent.display()),
        )
    })?;
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    {
        let mut file = fs::File::create(&temporary).map_err(|error| {
            SettingsError::new(
                "settings_write",
                format!("cannot create {}: {error}", temporary.display()),
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let permissions = fs::Permissions::from_mode(0o600);
            let _ = file.set_permissions(permissions);
        }
        file.write_all(bytes).map_err(|error| {
            SettingsError::new(
                "settings_write",
                format!("cannot write {}: {error}", temporary.display()),
            )
        })?;
        file.sync_all().ok();
    }
    fs::rename(&temporary, path).map_err(|error| {
        SettingsError::new(
            "settings_write",
            format!("cannot replace {}: {error}", path.display()),
        )
    })
}

/// Validate and atomically write settings.
pub fn save(path: &Path, settings: &Settings) -> Result<(), SettingsError> {
    validate(settings)?;
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|error| SettingsError::new("settings_write", error.to_string()))?;
    write_atomic(path, &bytes)
}

/// Reset to the defaults and write them.
pub fn reset(path: &Path) -> Result<Settings, SettingsError> {
    let settings = Settings::default();
    save(path, &settings)?;
    Ok(settings)
}

#[cfg(test)]
#[path = "../../../tests/app/settings_tests.rs"]
mod tests;
