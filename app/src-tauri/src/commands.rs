//! Tauri commands: a thin, validated layer over the core crates.
//!
//! Commands never contain product logic. They decode inputs, call the pure
//! core functions and map errors to a stable `{code, message}` shape the UI
//! can translate. Long operations run on a blocking worker so the window
//! stays responsive and can be cancelled.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::settings::{self, Settings, SettingsLoad};

/// Shared application state.
pub struct AppState {
    /// Where the settings document lives.
    pub settings_path: PathBuf,
    /// The loopback bridge server, when it started.
    pub bridge: Option<Arc<core_host::BridgeServer>>,
    /// Mock host setup actions until T7 installs the real bridge.
    pub installer: Arc<core_host::MockInstaller>,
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

fn audio_error(error: core_audio::AudioError) -> AppError {
    let code = match &error {
        core_audio::AudioError::MissingMedia(_) => "media_missing",
        core_audio::AudioError::Unsupported(_) => "media_unsupported",
        _ => "audio_decode",
    };
    AppError::new(code, error.to_string())
}

fn caption_error(error: core_captions::Error) -> AppError {
    AppError::new("transcript_invalid", error.to_string())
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
    }
}

/// Return the speech backend the stored settings select.
#[tauri::command]
pub fn configured_backend(state: State<'_, AppState>) -> Result<core_stt::Backend, AppError> {
    let load = settings::load(&state.settings_path).map_err(AppError::from)?;
    Ok(settings::speech_backend(&load.settings))
}

/// Decode a media file and analyse its silences.
#[tauri::command]
pub async fn analyze_silence_file(
    path: String,
    settings: core_audio::SilenceSettings,
) -> Result<core_audio::SilenceResult, AppError> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        let pcm = core_audio::decode_mono_16k(std::path::Path::new(&path)).map_err(audio_error)?;
        core_audio::analyze(&pcm, &settings).map_err(audio_error)
    })
    .await
    .map_err(|error| AppError::new("worker_failed", error.to_string()))?;
    result
}

/// Decode a media file and return waveform peaks and the dB frame series.
#[tauri::command]
pub async fn waveform_file(path: String, window_ms: u32) -> Result<WaveformData, AppError> {
    let window_ms = window_ms.clamp(5, 200);
    tauri::async_runtime::spawn_blocking(move || {
        let pcm = core_audio::decode_mono_16k(Path::new(&path)).map_err(audio_error)?;
        let duration_ms = (pcm.len() as u64 * 1000) / u64::from(core_audio::TARGET_SAMPLE_RATE);
        let peaks = core_audio::peak_windows(&pcm, core_audio::TARGET_SAMPLE_RATE, window_ms)
            .into_iter()
            .map(|peak| WavePeak {
                start_ms: peak.start_ms,
                min: peak.min,
                max: peak.max,
            })
            .collect();
        let db_frames = core_audio::rms_db_frames(&pcm, core_audio::TARGET_SAMPLE_RATE)
            .into_iter()
            .map(|frame| frame.db)
            .collect();
        Ok(WaveformData {
            duration_ms,
            peaks,
            db_frames,
            frame_ms: core_audio::FRAME_MS,
        })
    })
    .await
    .map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

/// Re-flow a transcript with the language's break rules.
#[tauri::command]
pub fn flow_transcript(
    transcript: core_captions::Transcript,
    language: String,
    settings: core_captions::FlowSettings,
    rules: core_captions::BreakRules,
) -> Result<core_captions::FlowResult, AppError> {
    core_captions::flow(&transcript.chunks, &language, &settings, &rules).map_err(caption_error)
}

/// Parse and validate a transcript document.
#[tauri::command]
pub fn validate_transcript(
    transcript: core_captions::Transcript,
) -> Result<core_captions::Transcript, AppError> {
    transcript.validate().map_err(caption_error)?;
    Ok(transcript)
}

/// Write a transcript as SRT text.
#[tauri::command]
pub fn export_srt(transcript: core_captions::Transcript) -> Result<String, AppError> {
    core_captions::write_srt(&transcript).map_err(caption_error)
}

/// Parse SRT text into a transcript.
#[tauri::command]
pub fn import_srt(
    text: String,
    id: String,
    name: String,
    language: String,
    created_at: String,
) -> Result<core_captions::Transcript, AppError> {
    let mut transcript = core_captions::transcript_from_srt(id, name, created_at, text.as_bytes())
        .map_err(caption_error)?;
    if !language.trim().is_empty() {
        transcript.language = language;
    }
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
    Ok(BundledPresets { silence, captions })
}

/// Return whether a path is a readable file, for file pickers and drop zones.
#[tauri::command]
pub fn file_exists(path: String) -> bool {
    Path::new(&path).is_file()
}
