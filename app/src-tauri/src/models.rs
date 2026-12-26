//! Model catalog, per-user model folder and pack downloads.
//!
//! The catalog is data (`assets/packs.json`). This module decides where model
//! files live, maps each pack to the file names the engines expect, and wraps
//! `core-models` with Tauri progress events and cancellation. It never fetches
//! anything by itself; the download command runs `core-models` on a worker.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use core_models::{DownloadOptions, PackCatalog, PackFile, PackManifest};

use crate::commands::{AppError, AppState};

/// The shipped catalog, embedded so the release tree needs no data files.
pub const PACKS_JSON: &str = include_str!("../../../assets/packs.json");

/// Literal placeholder used until the author publishes an author-hosted file.
pub const PLACEHOLDER_REPO: &str = "AUTHOR_HF_REPO";

/// Files the product engines open for the packs shipped in T3b. The catalog URL
/// may point at a differently named conversion; these are the names the STT and
/// VAD paths use. Speech names come from `core-stt` so app and engine cannot
/// drift; unknown packs fall back to a derived, collision-free name.
pub fn known_file_names(pack_id: &str) -> Vec<String> {
    match pack_id {
        "hinglish" => vec![core_stt::SttPack::hinglish().model_file],
        "global" => vec![core_stt::SttPack::global(None).model_file],
        "silero-v6" => vec!["silero_vad_v6.onnx".to_string()],
        _ => Vec::new(),
    }
}

/// Resolve the private data folder for data-dependent local runs and tests:
/// `SVARA_DATA` when it points at a folder, else `<manifest>/../../../svara-data`.
#[cfg(test)]
pub fn data_dir(manifest_dir: &Path) -> PathBuf {
    if let Some(configured) = std::env::var_os("SVARA_DATA") {
        let path = PathBuf::from(configured);
        if path.is_dir() {
            return path;
        }
    }
    manifest_dir.join("../../../svara-data")
}

/// Parse and validate the embedded catalog.
pub fn catalog() -> Result<PackCatalog, AppError> {
    PackCatalog::from_json(PACKS_JSON)
        .map_err(|error| AppError::new("pack_catalog", error.to_string()))
}

/// Decide where model files live.
///
/// `data_override` is `SVARA_DATA`; `dev_data` is used only by debug builds
/// that run next to the private data folder. The product always uses the
/// per-user app data folder. The three-way precedence is tested.
pub fn resolve_models_dir(
    app_data: &Path,
    data_override: Option<&Path>,
    dev_data: Option<&Path>,
) -> PathBuf {
    if let Some(data) = data_override {
        return data.join("models");
    }
    if let Some(dev) = dev_data {
        if dev.is_dir() {
            return dev.join("models");
        }
    }
    app_data.join("models")
}

/// The file name used on disk for one file of a pack.
pub fn file_target_name(pack: &PackManifest, file: &PackFile, index: usize) -> String {
    if let Some(name) = known_file_names(&pack.id).get(index) {
        return name.clone();
    }
    url_file_name(&file.url).unwrap_or_else(|| fallback_file_name(&pack.id, index))
}

/// A stable name for a pack whose URL has no safe last segment. It includes the
/// pack id and file index so two files can never collide on `model.bin`.
pub fn fallback_file_name(pack_id: &str, index: usize) -> String {
    let pack = safe_file_name(pack_id).unwrap_or_else(|| "pack".to_string());
    format!("{pack}-{index}.bin")
}

/// Accept one URL-derived file name only when it is a single safe component.
///
/// The name must be ASCII letters, digits, `.`, `-` or `_`; it must not be
/// empty, longer than 128 bytes, start with a dot, end with a dot or space,
/// be `.` or `..`, contain a path separator or drive prefix, or collide with
/// a reserved Windows device name. Anything else is rejected and the caller
/// falls back to a derived pack-and-index name.
pub fn safe_file_name(name: &str) -> Option<String> {
    if name.is_empty() || name.len() > 128 {
        return None;
    }
    if name == "." || name == ".." || name.starts_with('.') {
        return None;
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return None;
    }
    if !name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_'))
    {
        return None;
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    if is_reserved_windows_name(&stem) {
        return None;
    }
    Some(name.to_string())
}

fn is_reserved_windows_name(stem: &str) -> bool {
    matches!(stem, "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0')
}

fn url_file_name(url: &str) -> Option<String> {
    let trimmed = url.split(['?', '#']).next().unwrap_or(url);
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or_default();
    safe_file_name(name)
}

/// The licence notice written next to a verified model file.
pub fn license_text(pack: &PackManifest) -> String {
    format!(
        "SvaraFlow model licence notice\n\nPack: {}\nLicence: {}\nURL: {}\nAttribution: {}\n\n{}\n",
        pack.name,
        pack.license.name,
        pack.license.url.as_deref().unwrap_or("(none)"),
        pack.attribution,
        pack.license.text
    )
}

/// Write `<model>.LICENSE.txt` beside a verified model file.
pub fn write_license_sidecar(
    models_dir: &Path,
    pack: &PackManifest,
    index: usize,
) -> Result<(), AppError> {
    let destination = target_path(models_dir, pack, index);
    let mut name = destination.as_os_str().to_os_string();
    name.push(".LICENSE.txt");
    let path = PathBuf::from(name);
    crate::fsutil::write_atomic(&path, license_text(pack).as_bytes()).map_err(|error| {
        AppError::new(
            "pack_license",
            format!(
                "cannot write the licence notice {}: {error}",
                path.display()
            ),
        )
    })
}

/// Destination path for one manifest file.
pub fn target_path(models_dir: &Path, pack: &PackManifest, index: usize) -> PathBuf {
    models_dir.join(file_target_name(pack, &pack.files[index], index))
}

/// One pack's installed state, matching the UI schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackStatus {
    /// Pack id.
    pub id: String,
    /// `installed`, `missing` or `downloading`.
    pub state: String,
    /// Bytes present on disk.
    pub bytes: u64,
    /// Bytes expected by the manifest.
    pub total_bytes: u64,
}

/// Progress sent to the UI while a pack downloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProgress {
    /// Pack id so concurrent downloads can filter their events.
    pub pack_id: String,
    /// Stage name: `downloading` or `verifying`.
    pub stage: String,
    /// Completed percentage from 0 to 100.
    pub percent: u8,
    /// Human-readable line.
    pub message: String,
    /// Estimated remaining time; not computed yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta_ms: Option<u64>,
    /// Extra detail, for example the file counter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Shared model state in the Tauri application.
#[derive(Clone)]
pub struct ModelState {
    /// Folder that holds downloaded model files.
    pub models_dir: PathBuf,
    /// Validated catalog.
    pub catalog: PackCatalog,
    /// Cancellation tokens for active downloads, keyed by pack id.
    pub downloads: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// Per-pack generation counters so a late install cannot undo a delete.
    pub generations: Arc<Mutex<HashMap<String, u64>>>,
}

impl ModelState {
    /// Build the shared state from a resolved folder and a parsed catalog.
    pub fn new(models_dir: PathBuf, catalog: PackCatalog) -> Self {
        Self {
            models_dir,
            catalog,
            downloads: Arc::new(Mutex::new(HashMap::new())),
            generations: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Current generation for a pack.
    pub fn generation(&self, id: &str) -> u64 {
        self.generations
            .lock()
            .ok()
            .and_then(|map| map.get(id).copied())
            .unwrap_or(0)
    }

    /// Advance the generation for a pack and return the new value.
    pub fn bump_generation(&self, id: &str) -> u64 {
        if let Ok(mut map) = self.generations.lock() {
            let next = map.get(id).copied().unwrap_or(0).saturating_add(1);
            map.insert(id.to_string(), next);
            return next;
        }
        0
    }
}

/// Total bytes a pack needs.
pub fn pack_bytes(pack: &PackManifest) -> u64 {
    pack.files
        .iter()
        .fold(0_u64, |total, file| total.saturating_add(file.size))
}

/// Installed state for one pack. A file counts only when its size matches the
/// manifest; the checksum is checked by `verify`.
pub fn pack_status(models_dir: &Path, pack: &PackManifest, downloading: bool) -> PackStatus {
    let total = pack_bytes(pack);
    let mut bytes = 0_u64;
    let mut complete = true;
    for (index, file) in pack.files.iter().enumerate() {
        let path = target_path(models_dir, pack, index);
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.len() == file.size => bytes = bytes.saturating_add(file.size),
            _ => complete = false,
        }
    }
    let state = if downloading {
        "downloading"
    } else if complete {
        "installed"
    } else {
        "missing"
    };
    PackStatus {
        id: pack.id.clone(),
        state: state.to_string(),
        bytes,
        total_bytes: total,
    }
}

/// Installed states for the whole catalog.
pub fn installed_status(state: &ModelState) -> Vec<PackStatus> {
    state
        .catalog
        .packs
        .iter()
        .map(|pack| {
            let downloading = state
                .downloads
                .lock()
                .map(|map| map.contains_key(&pack.id))
                .unwrap_or(false);
            pack_status(&state.models_dir, pack, downloading)
        })
        .collect()
}

fn download_error(error: core_models::Error) -> AppError {
    use core_models::Error;
    if let Error::Io(source) = &error {
        if source.kind() == std::io::ErrorKind::StorageFull {
            return AppError::new("disk_full", error.to_string());
        }
    }
    match error {
        Error::Cancelled => AppError::new("download_cancelled", error.to_string()),
        Error::ChecksumMismatch { .. } => AppError::new("pack_checksum", error.to_string()),
        Error::SizeMismatch { .. } => AppError::new("pack_size", error.to_string()),
        Error::DiskFull { .. } => AppError::new("disk_full", error.to_string()),
        Error::InvalidManifest(_) | Error::InvalidUrl(_) => {
            AppError::new("pack_catalog", error.to_string())
        }
        _ => AppError::new("download_failed", error.to_string()),
    }
}

/// Download every file of one pack, verifying each checksum in `core-models`.
/// This is the plain function the command and the tests share.
pub fn download_pack_files(
    models_dir: &Path,
    pack: &PackManifest,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ModelProgress),
) -> Result<(), AppError> {
    let total_files = pack.files.len().max(1);
    let total_bytes: u64 = pack_bytes(pack).max(1);
    let mut done_bytes = 0_u64;
    for (index, file) in pack.files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(AppError::new("download_cancelled", "download cancelled"));
        }
        let destination = target_path(models_dir, pack, index);
        let file_start = done_bytes;
        let options = DownloadOptions {
            min_free_bytes: 64 * 1024 * 1024,
            ..DownloadOptions::default()
        };
        core_models::download(file, &destination, &options, cancel, &mut |update| {
            let overall = file_start.saturating_add(update.downloaded);
            let percent = u8::try_from(overall.saturating_mul(100) / total_bytes)
                .unwrap_or(100)
                .min(99);
            let (stage, message) = if update.downloaded >= update.total {
                (
                    "verifying",
                    format!("Checking SHA-256 · file {} of {total_files}", index + 1),
                )
            } else {
                (
                    "downloading",
                    format!("Downloading file {} of {total_files}", index + 1),
                )
            };
            progress(ModelProgress {
                pack_id: pack.id.clone(),
                stage: stage.to_string(),
                percent,
                message,
                eta_ms: None,
                detail: Some(format!("{} / {} bytes", overall, total_bytes)),
            });
        })
        .map_err(download_error)?;
        write_license_sidecar(models_dir, pack, index)?;
        done_bytes = done_bytes.saturating_add(file.size);
        progress(ModelProgress {
            pack_id: pack.id.clone(),
            stage: "installed".to_string(),
            percent: u8::try_from(done_bytes.saturating_mul(100) / total_bytes)
                .unwrap_or(100)
                .min(100),
            message: format!("Installed file {} of {total_files}", index + 1),
            eta_ms: None,
            detail: None,
        });
    }
    Ok(())
}

/// Verify the installed Silero v6 speech detector and return its model path.
pub fn vad_model_path(models_dir: &Path) -> Result<PathBuf, AppError> {
    let catalog = catalog()?;
    let pack = catalog
        .find("silero-v6")
        .ok_or_else(|| AppError::new("pack_unknown", "unknown pack silero-v6"))?;
    verify_pack_files(models_dir, pack).map_err(|error| {
        AppError::new(
            error.code,
            format!(
                "the silero-v6 speech detector is missing or damaged; download it first: {}",
                error.message
            ),
        )
    })?;
    Ok(target_path(models_dir, pack, 0))
}

/// Verify every file of a pack against its manifest size and hash.
///
/// Errors are structured: `pack_missing` (absent file), `pack_size` (wrong
/// size), `pack_checksum` (wrong hash) or `pack_verify` (the file could not be
/// read). The command maps these to the UI instead of a generic `false`.
pub fn verify_pack_files(models_dir: &Path, pack: &PackManifest) -> Result<(), AppError> {
    for (index, file) in pack.files.iter().enumerate() {
        let path = target_path(models_dir, pack, index);
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(AppError::new(
                    "pack_missing",
                    format!("{} is missing", path.display()),
                ));
            }
            Err(error) => {
                return Err(AppError::new(
                    "pack_verify",
                    format!("cannot read {}: {error}", path.display()),
                ));
            }
        };
        if metadata.len() != file.size {
            return Err(AppError::new(
                "pack_size",
                format!(
                    "{} is {} bytes, expected {}",
                    path.display(),
                    metadata.len(),
                    file.size
                ),
            ));
        }
        match core_models::sha256_file(&path) {
            Ok(hash) if hash.eq_ignore_ascii_case(&file.sha256) => {}
            Ok(_) => {
                return Err(AppError::new(
                    "pack_checksum",
                    format!("{} failed its SHA-256 check", path.display()),
                ));
            }
            Err(error) => {
                return Err(AppError::new(
                    "pack_verify",
                    format!("cannot hash {}: {error}", path.display()),
                ));
            }
        }
    }
    Ok(())
}

fn remove_file_if_exists(path: &Path) -> Result<(), AppError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::new(
            "pack_delete",
            format!("cannot delete {}: {error}", path.display()),
        )),
    }
}

fn remove_if_exists(path: &Path) -> Result<(), AppError> {
    remove_file_if_exists(path)?;
    remove_file_if_exists(Path::new(&format!("{}.part", path.display())))?;
    remove_file_if_exists(Path::new(&format!("{}.part.json", path.display())))?;
    remove_file_if_exists(Path::new(&format!("{}.LICENSE.txt", path.display())))?;
    remove_file_if_exists(Path::new(&format!("{}.old", path.display())))?;
    Ok(())
}

/// Delete every file of a pack, including partial downloads.
///
/// A file that cannot be removed (read-only, locked or a directory) returns a
/// `pack_delete` error; the caller never reports a silent success.
pub fn delete_pack_files(models_dir: &Path, pack: &PackManifest) -> Result<(), AppError> {
    for (index, _file) in pack.files.iter().enumerate() {
        let path = target_path(models_dir, pack, index);
        remove_if_exists(&path)?;
    }
    Ok(())
}

/// Every catalog URL that still uses the author-host placeholder. Used by the
/// T7 release check and the M1 test; it is data, not a runtime decision yet.
#[allow(dead_code)]
pub fn placeholder_urls(catalog: &PackCatalog) -> Vec<String> {
    catalog
        .packs
        .iter()
        .flat_map(|pack| pack.files.iter())
        .filter(|file| file.url.contains(PLACEHOLDER_REPO))
        .map(|file| file.url.clone())
        .collect()
}

/// List the catalog packs.
#[tauri::command]
pub fn list_packs(state: State<'_, AppState>) -> Result<Vec<PackManifest>, AppError> {
    Ok(state.models.catalog.packs.clone())
}

/// Report installed, missing or downloading state for every pack.
#[tauri::command]
pub fn installed_packs(state: State<'_, AppState>) -> Result<Vec<PackStatus>, AppError> {
    Ok(installed_status(&state.models))
}

/// Download one pack with progress events. Cancellation lands in the transfer
/// loop. A user cancel discards the partial download; a killed process leaves
/// a resumable `.part` file.
#[tauri::command]
pub async fn download_pack(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PackStatus, AppError> {
    let pack = state
        .models
        .catalog
        .find(&id)
        .cloned()
        .ok_or_else(|| AppError::new("pack_unknown", format!("unknown pack {id}")))?;
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut downloads) = state.models.downloads.lock() {
        if downloads.contains_key(&id) {
            return Err(AppError::new(
                "download_busy",
                format!("{id} is already downloading"),
            ));
        }
        downloads.insert(id.clone(), cancel.clone());
    }
    let models_dir = state.models.models_dir.clone();
    let pack_for_worker = pack.clone();
    let app_for_worker = app.clone();
    let generation = state.models.generation(&id);
    let joined = tauri::async_runtime::spawn_blocking(move || {
        download_pack_files(&models_dir, &pack_for_worker, &cancel, &mut |progress| {
            let _ = app_for_worker.emit("pack-progress", &progress);
        })
    })
    .await;
    if let Ok(mut downloads) = state.models.downloads.lock() {
        downloads.remove(&id);
    }
    joined.map_err(|error| AppError::new("worker_failed", error.to_string()))??;
    settle_download(
        &state.models.models_dir,
        &pack,
        generation,
        state.models.generation(&id),
    )?;
    Ok(pack_status(&state.models.models_dir, &pack, false))
}

/// Discard a finished transfer when the pack was deleted while it ran.
///
/// The delete bumps the generation first, so a late install that lands after
/// the delete cannot survive: this removes it again and reports cancellation.
pub fn settle_download(
    models_dir: &Path,
    pack: &PackManifest,
    started_generation: u64,
    current_generation: u64,
) -> Result<(), AppError> {
    if started_generation == current_generation {
        return Ok(());
    }
    let _ = delete_pack_files(models_dir, pack);
    Err(AppError::new(
        "download_cancelled",
        "the pack was deleted while it was downloading",
    ))
}

/// Ask an active download to stop.
#[tauri::command]
pub fn cancel_pack_download(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    if let Ok(downloads) = state.models.downloads.lock() {
        if let Some(token) = downloads.get(&id) {
            token.store(true, Ordering::Relaxed);
        }
    }
    Ok(())
}

/// Check every file against its SHA-256 without downloading anything.
#[tauri::command]
pub async fn verify_pack(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    let pack = state
        .models
        .catalog
        .find(&id)
        .cloned()
        .ok_or_else(|| AppError::new("pack_unknown", format!("unknown pack {id}")))?;
    let models_dir = state.models.models_dir.clone();
    tauri::async_runtime::spawn_blocking(move || verify_pack_files(&models_dir, &pack))
        .await
        .map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

/// Delete one pack's files after stopping an active download.
///
/// The generation is bumped before the wait, so a transfer that installs late
/// is discarded by `settle_download`. The wait is bounded; a worker that does
/// not stop returns `download_busy` and the files are left alone.
pub fn delete_pack_with_state(state: &ModelState, id: &str) -> Result<(), AppError> {
    let pack = state
        .catalog
        .find(id)
        .cloned()
        .ok_or_else(|| AppError::new("pack_unknown", format!("unknown pack {id}")))?;
    state.bump_generation(id);
    if let Ok(downloads) = state.downloads.lock() {
        if let Some(token) = downloads.get(id) {
            token.store(true, Ordering::Relaxed);
        }
    }
    let mut still = true;
    for _ in 0..3000 {
        still = state
            .downloads
            .lock()
            .map(|map| map.contains_key(id))
            .unwrap_or(false);
        if !still {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if still {
        return Err(AppError::new(
            "download_busy",
            format!("{id} did not stop downloading; try again"),
        ));
    }
    delete_pack_files(&state.models_dir, &pack)
}

/// Delete one pack's files, including a partial download.
#[tauri::command]
pub async fn delete_pack(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    let models = state.models.clone();
    tauri::async_runtime::spawn_blocking(move || delete_pack_with_state(&models, &id))
        .await
        .map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

#[cfg(test)]
#[path = "../../../tests/app/models_tests.rs"]
mod tests;
