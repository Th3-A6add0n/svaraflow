//! Tauri commands: a thin, validated layer over the core crates.
//!
//! Commands never contain product logic. They decode inputs, call the pure
//! core functions and map errors to a stable `{code, message}` shape the UI
//! can translate. Long operations run on a blocking worker so the window
//! stays responsive and can be cancelled.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::settings::{self, Settings, SettingsLoad};

/// Shared application state.
pub struct AppState {
    /// Where the settings document lives.
    pub settings_path: PathBuf,
    /// The loopback bridge server, when it started.
    pub bridge: Option<Arc<core_host::BridgeServer>>,
    /// Host setup installer. Development builds use the mock installer;
    /// release Windows/macOS builds use the real per-user CEP installer.
    pub installer: Option<Arc<dyn core_host::HostInstaller>>,
    /// Decoded 16 kHz PCM keyed by path, modification time and size.
    pub pcm_cache: Arc<Mutex<HashMap<String, Arc<Vec<f32>>>>>,
    /// Mixed PCM keyed by clip map, source metadata and range.
    pub mix_cache: Arc<Mutex<HashMap<u64, Arc<Vec<f32>>>>>,
    /// Model catalog, folder and active downloads.
    pub models: crate::models::ModelState,
    /// Per-sequence transcript storage.
    pub transcripts: crate::transcripts::TranscriptStore,
    /// Cancellation tokens for running transcriptions, keyed by job id.
    pub jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// Open transcript editor sessions.
    pub editor_store: crate::editor::EditorStore,
    /// Folder for user preset bundles.
    pub presets_dir: PathBuf,
    /// Optional demo host used when no real bridge client is connected.
    pub demo: Option<Arc<crate::demo::DemoHost>>,
    /// Folder for rendered playback WAV files.
    pub playback_dir: PathBuf,
    /// Persistent run history and crash-recovery journal.
    pub runs: crate::runs::RunStore,
    /// Work folder for host-render fallback WAV files.
    pub run_work_dir: PathBuf,
    /// Cancellation tokens for active silence runs, keyed by job id.
    pub run_jobs: Mutex<HashMap<String, core_host::CancelToken>>,
    /// Pending low-memory choice senders keyed by job id.
    pub run_prompts: Mutex<HashMap<String, std::sync::mpsc::Sender<core_host::MemoryChoice>>>,
}

/// A structured error the UI can show without exposing internals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    /// Stable machine-readable code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
}

impl AppError {
    /// Build an error from a code and message.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<settings::SettingsError> for AppError {
    fn from(error: settings::SettingsError) -> Self {
        Self::new(error.code, error.message)
    }
}

/// Basic build information for the About panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// Product version from Cargo.
    pub version: String,
    /// Settings document path.
    pub settings_path: String,
    /// Operating system name.
    pub platform: String,
    /// True when this build compiles a GPU backend (Vulkan or Metal).
    pub gpu_built: bool,
    /// Folder that holds user preset bundles.
    pub presets_folder: String,
}

/// One peak window for the waveform view.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WavePeak {
    /// Window start in milliseconds.
    pub start_ms: u64,
    /// Minimum sample in the window.
    pub min: f32,
    /// Maximum sample in the window.
    pub max: f32,
}

/// Waveform data for one decoded file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformData {
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// Peak windows for drawing.
    pub peaks: Vec<WavePeak>,
    /// RMS level of each 10 ms frame, in dBFS.
    pub db_frames: Vec<f32>,
    /// Length of one dB frame in milliseconds.
    pub frame_ms: u32,
}

/// The presets bundled with the app, as raw JSON documents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundledPresets {
    /// Silence timing presets.
    pub silence: serde_json::Value,
    /// Caption style presets.
    pub captions: serde_json::Value,
}

/// Two hours of mono 16 kHz samples across the PCM and mix caches.
const AUDIO_CACHE_BUDGET_SAMPLES: usize = core_audio::TARGET_SAMPLE_RATE as usize * 60 * 60 * 2;

/// The waveform view never receives more peaks than this.
const MAX_WAVE_PEAKS: usize = 200_000;

pub(crate) fn audio_error(error: core_audio::AudioError) -> AppError {
    let code = match &error {
        core_audio::AudioError::MissingMedia(_) => "media_missing",
        core_audio::AudioError::Unsupported(_) => "media_unsupported",
        _ => "audio_decode",
    };
    AppError::new(code, error.to_string())
}

/// Pick a peak window that keeps the peak count under the visual budget.
pub(crate) fn peak_window_ms(duration_ms: u64, requested_ms: u32) -> u32 {
    let needed = (duration_ms / MAX_WAVE_PEAKS as u64).clamp(5, 1000) as u32;
    requested_ms.clamp(5, 200).max(needed).min(1000)
}

/// Build the waveform payload from decoded 16 kHz PCM. Shared by the command
/// and the local playback check.
pub(crate) fn waveform_data(pcm: &[f32], window_ms: u32) -> WaveformData {
    let duration_ms = (pcm.len() as u64 * 1000) / u64::from(core_audio::TARGET_SAMPLE_RATE);
    let window_ms = peak_window_ms(duration_ms, window_ms);
    let peaks = core_audio::peak_windows(pcm, core_audio::TARGET_SAMPLE_RATE, window_ms)
        .into_iter()
        .map(|peak| WavePeak {
            start_ms: peak.start_ms,
            min: peak.min,
            max: peak.max,
        })
        .collect();
    let db_frames = core_audio::rms_db_frames(pcm, core_audio::TARGET_SAMPLE_RATE)
        .into_iter()
        .map(|frame| frame.db)
        .collect();
    WaveformData {
        duration_ms,
        peaks,
        db_frames,
        frame_ms: core_audio::FRAME_MS,
    }
}

fn mix_key(clips: &[core_audio::ClipSpec], range: core_audio::Range) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    add(&range.start_ms.to_le_bytes());
    add(&range.end_ms.to_le_bytes());
    for clip in clips {
        add(clip.path.to_string_lossy().as_bytes());
        if let Ok(metadata) = std::fs::metadata(&clip.path) {
            add(&metadata.len().to_le_bytes());
            if let Ok(modified) = metadata.modified() {
                if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                    add(&duration.as_millis().to_le_bytes());
                }
            }
        }
        for value in [
            clip.src_in_ms,
            clip.src_out_ms,
            clip.timeline_start_ms,
            clip.speed.to_bits(),
            if clip.enabled { 1 } else { 0 },
            clip.gain_db.to_bits(),
        ] {
            add(&value.to_le_bytes());
        }
    }
    hash
}

/// Mixed PCM with shared caches; state-free so tests can call it directly.
pub(crate) fn mix_cached(
    clips: &[core_audio::ClipSpec],
    range: core_audio::Range,
    pcm_cache: &Mutex<HashMap<String, Arc<Vec<f32>>>>,
    mix_cache: &Mutex<HashMap<u64, Arc<Vec<f32>>>>,
) -> Result<Arc<Vec<f32>>, AppError> {
    let key = mix_key(clips, range);
    if let Some(pcm) = mix_cache
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
    {
        return Ok(pcm);
    }
    let mixed = core_audio::mix_with(clips, range, |path| {
        let cache_key = cache_key(path);
        if let Some(pcm) = pcm_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&cache_key).cloned())
        {
            return Ok(pcm);
        }
        let pcm = Arc::new(core_audio::decode_mono_16k(path)?);
        if let Ok(mut cache) = pcm_cache.lock() {
            let total: usize = cache.values().map(|value| value.len()).sum();
            if total.saturating_add(pcm.len()) > AUDIO_CACHE_BUDGET_SAMPLES {
                cache.clear();
            }
            cache.insert(cache_key, pcm.clone());
        }
        Ok(pcm)
    })
    .map(|mixed| Arc::new(mixed.samples))
    .map_err(audio_error)?;
    if let Ok(mut cache) = mix_cache.lock() {
        let total: usize = cache.values().map(|value| value.len()).sum();
        if total.saturating_add(mixed.len()) > AUDIO_CACHE_BUDGET_SAMPLES || cache.len() >= 3 {
            cache.clear();
        }
        cache.insert(key, mixed.clone());
    }
    Ok(mixed)
}

/// Product silence analysis: the AI threshold from the verified Silero v6
/// speech detector when auto is on and the model is installed, otherwise the
/// energy auto-dB threshold.
pub(crate) fn analyze_with_vad_pcm(
    models_dir: &Path,
    pcm: &[f32],
    settings: &core_audio::SilenceSettings,
) -> Result<core_audio::SilenceResult, AppError> {
    if settings.auto {
        if let Some(vad_path) = crate::models::vad_model_path(models_dir) {
            if let Ok(detector) =
                core_audio::SileroVad::new(&vad_path, core_audio::VadSettings::default())
            {
                if let Ok(speech) = detector.speech(pcm) {
                    return core_audio::analyze_with_vad(pcm, settings, &speech)
                        .map_err(audio_error);
                }
            }
        }
    }
    core_audio::analyze(pcm, settings).map_err(audio_error)
}

/// Waveform transform used by `waveform_map`; state-free so tests call the
/// same code as the command.
pub(crate) fn waveform_map_from_pcm(pcm: &[f32], window_ms: u32) -> WaveformData {
    waveform_data(pcm, window_ms.clamp(5, 200))
}

/// Silence transform used by `analyze_silence_map_cached`; state-free helper
/// kept for the playback tests.
#[cfg(test)]
pub(crate) fn analyze_silence_map_from_pcm(
    pcm: &[f32],
    settings: &core_audio::SilenceSettings,
) -> Result<core_audio::SilenceResult, AppError> {
    core_audio::analyze(pcm, settings).map_err(audio_error)
}

/// Command body for `waveform_map`, including the shared cache path.
pub(crate) fn waveform_map_cached(
    clips: &[core_audio::ClipSpec],
    range: core_audio::Range,
    window_ms: u32,
    pcm_cache: &Mutex<HashMap<String, Arc<Vec<f32>>>>,
    mix_cache: &Mutex<HashMap<u64, Arc<Vec<f32>>>>,
) -> Result<WaveformData, AppError> {
    let pcm = mix_cached(clips, range, pcm_cache, mix_cache)?;
    Ok(waveform_map_from_pcm(&pcm, window_ms))
}

/// Cached clip-map analysis used by the playback tests.
#[cfg(test)]
pub(crate) fn analyze_silence_map_cached(
    clips: &[core_audio::ClipSpec],
    range: core_audio::Range,
    settings: &core_audio::SilenceSettings,
    pcm_cache: &Mutex<HashMap<String, Arc<Vec<f32>>>>,
    mix_cache: &Mutex<HashMap<u64, Arc<Vec<f32>>>>,
) -> Result<core_audio::SilenceResult, AppError> {
    let pcm = mix_cached(clips, range, pcm_cache, mix_cache)?;
    analyze_silence_map_from_pcm(&pcm, settings)
}

/// Waveform for the selected clip map and range.
#[tauri::command]
pub async fn waveform_map(
    state: State<'_, AppState>,
    clips: Vec<core_audio::ClipSpec>,
    range: core_audio::Range,
    window_ms: u32,
) -> Result<WaveformData, AppError> {
    let pcm_cache = state.pcm_cache.clone();
    let mix_cache = state.mix_cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        waveform_map_cached(&clips, range, window_ms, &pcm_cache, &mix_cache)
    })
    .await
    .map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

/// Analyse silences in the selected clip map and range.
#[tauri::command]
pub async fn analyze_silence_map(
    state: State<'_, AppState>,
    clips: Vec<core_audio::ClipSpec>,
    range: core_audio::Range,
    settings: core_audio::SilenceSettings,
) -> Result<core_audio::SilenceResult, AppError> {
    let pcm_cache = state.pcm_cache.clone();
    let mix_cache = state.mix_cache.clone();
    let models_dir = state.models.models_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let pcm = mix_cached(&clips, range, &pcm_cache, &mix_cache)?;
        analyze_with_vad_pcm(&models_dir, &pcm, &settings)
    })
    .await
    .map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

fn cache_key(path: &Path) -> String {
    let metadata = std::fs::metadata(path).ok();
    let modified = metadata
        .as_ref()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let size = metadata.map(|metadata| metadata.len()).unwrap_or(0);
    format!("{}:{modified}:{size}", path.display())
}

fn cached_pcm(state: &State<'_, AppState>, path: &Path) -> Option<Arc<Vec<f32>>> {
    state
        .pcm_cache
        .lock()
        .ok()
        .and_then(|cache| cache.get(&cache_key(path)).cloned())
}

fn store_pcm(state: &State<'_, AppState>, path: &Path, pcm: Arc<Vec<f32>>) {
    if let Ok(mut cache) = state.pcm_cache.lock() {
        let total: usize = cache.values().map(|value| value.len()).sum();
        if total.saturating_add(pcm.len()) > AUDIO_CACHE_BUDGET_SAMPLES {
            cache.clear();
        }
        cache.insert(cache_key(path), pcm);
    }
}

fn caption_error(error: core_captions::Error) -> AppError {
    AppError::new("transcript_invalid", error.to_string())
}

/// Map an SRT parse error to a code that carries the parser line.
pub(crate) fn srt_error(error: core_captions::Error) -> AppError {
    match error {
        core_captions::Error::Srt { line, message } => {
            AppError::new("srt_invalid", format!("line {line}: {message}"))
        }
        other => caption_error(other),
    }
}

/// Load settings, migrating older documents.
#[tauri::command]
pub fn settings_load(state: State<'_, AppState>) -> Result<SettingsLoad, AppError> {
    settings::load(&state.settings_path).map_err(AppError::from)
}

/// Validate and save settings.
#[tauri::command]
pub fn settings_save(state: State<'_, AppState>, settings: Settings) -> Result<(), AppError> {
    settings::save(&state.settings_path, &settings).map_err(AppError::from)
}

/// Reset settings to the defaults.
#[tauri::command]
pub fn settings_reset(state: State<'_, AppState>) -> Result<Settings, AppError> {
    settings::reset(&state.settings_path).map_err(AppError::from)
}

/// Return build information for the About panel.
#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        settings_path: state.settings_path.display().to_string(),
        platform: std::env::consts::OS.to_string(),
        gpu_built: cfg!(feature = "vulkan") || cfg!(feature = "metal"),
        presets_folder: state.presets_dir.display().to_string(),
    }
}

/// Decode a media file and analyse its silences.
#[tauri::command]
pub async fn analyze_silence_file(
    state: State<'_, AppState>,
    path: String,
    settings: core_audio::SilenceSettings,
) -> Result<core_audio::SilenceResult, AppError> {
    let media = Path::new(&path).to_path_buf();
    let pcm = if let Some(pcm) = cached_pcm(&state, &media) {
        pcm
    } else {
        let decoded = tauri::async_runtime::spawn_blocking({
            let media = media.clone();
            move || {
                core_audio::decode_mono_16k(&media)
                    .map(Arc::new)
                    .map_err(audio_error)
            }
        })
        .await
        .map_err(|error| AppError::new("worker_failed", error.to_string()))??;
        store_pcm(&state, &media, decoded.clone());
        decoded
    };
    analyze_with_vad_pcm(&state.models.models_dir, &pcm, &settings)
}

/// Decode a media file and return waveform peaks and the dB frame series.
#[tauri::command]
pub async fn waveform_file(
    state: State<'_, AppState>,
    path: String,
    window_ms: u32,
) -> Result<WaveformData, AppError> {
    let window_ms = window_ms.clamp(5, 200);
    let media = Path::new(&path).to_path_buf();
    let pcm = if let Some(pcm) = cached_pcm(&state, &media) {
        pcm
    } else {
        let decoded = tauri::async_runtime::spawn_blocking({
            let media = media.clone();
            move || {
                core_audio::decode_mono_16k(&media)
                    .map(Arc::new)
                    .map_err(audio_error)
            }
        })
        .await
        .map_err(|error| AppError::new("worker_failed", error.to_string()))??;
        store_pcm(&state, &media, decoded.clone());
        decoded
    };
    Ok(waveform_data(&pcm, window_ms))
}

/// Re-flow a transcript with the language's break rules.
#[tauri::command]
pub fn flow_transcript(
    transcript: core_captions::Transcript,
    language: String,
    settings: core_captions::FlowSettings,
) -> Result<core_captions::FlowResult, AppError> {
    transcript.validate().map_err(caption_error)?;
    let rules = crate::transcribe::break_rules_for(&language)?;
    core_captions::flow(&transcript.chunks, &language, &settings, &rules).map_err(caption_error)
}

/// Write a transcript as SRT text.
#[tauri::command]
pub fn export_srt(transcript: core_captions::Transcript) -> Result<String, AppError> {
    core_captions::write_srt(&transcript).map_err(caption_error)
}

/// Parse SRT text into a transcript.
#[tauri::command]
pub fn import_srt(
    state: State<'_, AppState>,
    text: String,
    id: String,
    name: String,
    language: String,
    created_at: String,
    sequence_id: String,
) -> Result<core_captions::Transcript, AppError> {
    let mut transcript = core_captions::transcript_from_srt(id, name, created_at, text.as_bytes())
        .map_err(srt_error)?;
    if !language.trim().is_empty() {
        transcript.language = language;
    }
    state.transcripts.save(&sequence_id, &transcript)?;
    Ok(transcript)
}

/// The presets bundled with the application.
#[tauri::command]
pub fn bundled_presets() -> Result<BundledPresets, AppError> {
    let silence: serde_json::Value =
        serde_json::from_str(include_str!("../../../assets/presets/silence.json"))
            .map_err(|error| AppError::new("preset_invalid", error.to_string()))?;
    let captions: serde_json::Value =
        serde_json::from_str(include_str!("../../../assets/presets/captions.json"))
            .map_err(|error| AppError::new("preset_invalid", error.to_string()))?;
    Ok(BundledPresets {
        silence: crate::presets::validate_bundle(crate::presets::PresetKind::Silence, &silence)?,
        captions: crate::presets::validate_bundle(crate::presets::PresetKind::Captions, &captions)?,
    })
}

/// Record the first interactive frame for the release-shell measurement.
///
/// Only the `startup-marker` measurement build compiles this body, and it
/// writes only to an app-owned path inside the per-user data folder. A normal
/// release build is a no-op, so the marker cannot be used in a shipped binary.
#[tauri::command]
pub fn startup_ready(app: tauri::AppHandle) {
    #[cfg(feature = "startup-marker")]
    {
        use tauri::Manager;
        let Some(path) = std::env::var_os("SVARAFLOW_STARTUP_MARKER") else {
            return;
        };
        let Ok(data_dir) = app.path().app_data_dir() else {
            return;
        };
        let path = PathBuf::from(path);
        if !path.starts_with(&data_dir) {
            return;
        }
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        let _ = crate::fsutil::write_atomic(&path, millis.to_string().as_bytes());
    }
    #[cfg(not(feature = "startup-marker"))]
    {
        let _ = app;
    }
}

#[cfg(test)]
#[path = "../../../tests/app/commands_tests.rs"]
mod tests;
