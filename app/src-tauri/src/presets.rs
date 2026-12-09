//! User preset bundles stored in the per-user data folder.
//!
//! Built-in presets ship in `assets/presets/`. User presets are one bundle per
//! kind on disk, validated by the typed `core-presets` codec before every
//! write. Import and export also pass through the codec so a hand-edited file
//! cannot skip migration or validation.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use core_audio::SilenceTiming;
use core_captions::CaptionStyle;
use core_presets::{PresetBundle, PresetCodec};
use serde_json::Value;
use tauri::State;

use crate::commands::{AppError, AppState};

const SCHEMA_VERSION: u32 = 1;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// The two preset kinds shipped in v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetKind {
    /// Silence timing presets.
    Silence,
    /// Caption style presets.
    Captions,
}

impl PresetKind {
    /// Parse the command argument.
    pub fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "silence" => Ok(Self::Silence),
            "captions" => Ok(Self::Captions),
            _ => Err(AppError::new(
                "preset_kind",
                format!("unknown preset kind {value}"),
            )),
        }
    }

    /// Stable kind string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Silence => "silence",
            Self::Captions => "captions",
        }
    }
}

fn silence_codec() -> PresetCodec<SilenceTiming> {
    PresetCodec::new(
        "silence",
        SCHEMA_VERSION,
        Vec::new(),
        |_: &SilenceTiming| Ok(()),
    )
    .expect("silence preset codec")
}

fn captions_codec() -> PresetCodec<CaptionStyle> {
    PresetCodec::new(
        "captions",
        SCHEMA_VERSION,
        Vec::new(),
        |style: &CaptionStyle| {
            style
                .validate()
                .map_err(|error| core_presets::Error::InvalidPreset(error.to_string()))
        },
    )
    .expect("caption preset codec")
}

fn preset_error(error: core_presets::Error) -> AppError {
    AppError::new("preset_invalid", error.to_string())
}

/// Validate and normalise a bundle for the given kind. An empty bundle is
/// allowed (it is the state after deleting the last user preset); a non-empty
/// bundle goes through the typed codec.
pub fn validate_bundle(kind: PresetKind, value: &Value) -> Result<Value, AppError> {
    let object = value
        .as_object()
        .ok_or_else(|| AppError::new("preset_invalid", "a preset bundle must be an object"))?;
    let found_kind = object
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::new("preset_invalid", "the bundle has no kind"))?;
    if found_kind != kind.as_str() {
        return Err(AppError::new(
            "preset_invalid",
            format!("bundle kind {found_kind} does not match {}", kind.as_str()),
        ));
    }
    if object.get("schemaVersion").and_then(Value::as_u64) != Some(u64::from(SCHEMA_VERSION)) {
        return Err(AppError::new(
            "preset_version",
            format!("a bundle must use schemaVersion {SCHEMA_VERSION}"),
        ));
    }
    let presets = object
        .get("presets")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::new("preset_invalid", "the bundle has no presets array"))?;
    if presets.is_empty() {
        if object
            .get("defaultId")
            .is_some_and(|value| !value.is_null())
        {
            return Err(AppError::new(
                "preset_invalid",
                "an empty bundle cannot name a default",
            ));
        }
        return Ok(serde_json::json!({
            "kind": kind.as_str(),
            "schemaVersion": SCHEMA_VERSION,
            "presets": [],
        }));
    }
    let text = serde_json::to_string(value)
        .map_err(|error| AppError::new("preset_invalid", error.to_string()))?;
    match kind {
        PresetKind::Silence => {
            let bundle: PresetBundle<SilenceTiming> =
                silence_codec().import_bundle(&text).map_err(preset_error)?;
            serde_json::to_value(bundle)
                .map_err(|error| AppError::new("preset_invalid", error.to_string()))
        }
        PresetKind::Captions => {
            let bundle: PresetBundle<CaptionStyle> = captions_codec()
                .import_bundle(&text)
                .map_err(preset_error)?;
            serde_json::to_value(bundle)
                .map_err(|error| AppError::new("preset_invalid", error.to_string()))
        }
    }
}

fn empty_bundle(kind: PresetKind) -> Value {
    serde_json::json!({
        "kind": kind.as_str(),
        "schemaVersion": SCHEMA_VERSION,
        "presets": [],
    })
}

fn bundle_path(dir: &Path, kind: PresetKind) -> PathBuf {
    dir.join(format!("{}.json", kind.as_str()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::new("preset_write", "the preset path has no parent folder"))?;
    fs::create_dir_all(parent).map_err(|error| {
        AppError::new(
            "preset_write",
            format!("cannot create {}: {error}", parent.display()),
        )
    })?;
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(format!(
        ".tmp-{}-{}",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let temporary = PathBuf::from(temporary);
    {
        let mut file = fs::File::create(&temporary).map_err(|error| {
            AppError::new(
                "preset_write",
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
            AppError::new(
                "preset_write",
                format!("cannot write {}: {error}", temporary.display()),
            )
        })?;
        file.sync_all().ok();
    }
    fs::rename(&temporary, path).map_err(|error| {
        AppError::new(
            "preset_write",
            format!("cannot replace {}: {error}", path.display()),
        )
    })
}

/// Read the user bundle for a kind; a missing file is an empty bundle.
#[tauri::command]
pub fn preset_user_load(state: State<'_, AppState>, kind: String) -> Result<Value, AppError> {
    let kind = PresetKind::parse(&kind)?;
    let path = bundle_path(&state.presets_dir, kind);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(empty_bundle(kind))
        }
        Err(error) => {
            return Err(AppError::new(
                "preset_write",
                format!("cannot read {}: {error}", path.display()),
            ))
        }
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| AppError::new("preset_invalid", error.to_string()))?;
    validate_bundle(kind, &value)
}

/// Validate, normalise and save the user bundle for a kind.
#[tauri::command]
pub fn preset_user_save(
    state: State<'_, AppState>,
    kind: String,
    bundle: Value,
) -> Result<Value, AppError> {
    let kind = PresetKind::parse(&kind)?;
    let normalised = validate_bundle(kind, &bundle)?;
    let bytes = serde_json::to_vec_pretty(&normalised)
        .map_err(|error| AppError::new("preset_write", error.to_string()))?;
    write_atomic(&bundle_path(&state.presets_dir, kind), &bytes)?;
    Ok(normalised)
}

/// Validate an imported bundle and return it normalised. The UI merges it into
/// the user list and saves; nothing is written here.
#[tauri::command]
pub fn preset_import(kind: String, text: String) -> Result<Value, AppError> {
    let kind = PresetKind::parse(&kind)?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| AppError::new("preset_invalid", error.to_string()))?;
    validate_bundle(kind, &value)
}

/// Validate a bundle and return pretty JSON for export.
#[tauri::command]
pub fn preset_export(kind: String, bundle: Value) -> Result<String, AppError> {
    let kind = PresetKind::parse(&kind)?;
    let normalised = validate_bundle(kind, &bundle)?;
    serde_json::to_string_pretty(&normalised)
        .map_err(|error| AppError::new("preset_invalid", error.to_string()))
}

#[cfg(test)]
#[path = "../../../tests/app/presets_tests.rs"]
mod tests;
