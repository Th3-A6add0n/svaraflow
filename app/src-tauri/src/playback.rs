//! Rendered playback source for the in-app player.
//!
//! The host supplies a clip map; `core-audio` mixes it to 16 kHz mono. This
//! module writes that mix as a 16-bit PCM WAV in the per-user data folder and
//! returns the path, which the webview plays through the Tauri asset protocol.
//! Playback never drives the host.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use tauri::State;

use core_audio::{ClipSpec, Range};

use crate::commands::{AppError, AppState};

/// Encode mono f32 samples as a 16-bit PCM WAV.
pub fn wav_bytes(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let value = (clamped * f32::from(i16::MAX)).round() as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Mix the clip map and write the WAV. Returns the absolute path.
pub fn render(clips: &[ClipSpec], range: Range, directory: &Path) -> Result<PathBuf, AppError> {
    if clips.is_empty() {
        return Err(AppError::new(
            "media_missing",
            "the host returned no audio clips for the selected tracks",
        ));
    }
    let mix = core_audio::mix(clips, range)
        .map_err(|error| AppError::new("audio_decode", error.to_string()))?;
    let bytes = wav_bytes(&mix.samples, mix.sample_rate);
    fs::create_dir_all(directory).map_err(|error| {
        AppError::new(
            "playback_write",
            format!("cannot create {}: {error}", directory.display()),
        )
    })?;
    let path = directory.join("preview.wav");
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    {
        let mut file = fs::File::create(&temporary).map_err(|error| {
            AppError::new(
                "playback_write",
                format!("cannot create {}: {error}", temporary.display()),
            )
        })?;
        file.write_all(&bytes).map_err(|error| {
            AppError::new(
                "playback_write",
                format!("cannot write {}: {error}", temporary.display()),
            )
        })?;
        file.sync_all().ok();
    }
    fs::rename(&temporary, &path).map_err(|error| {
        AppError::new(
            "playback_write",
            format!("cannot replace {}: {error}", path.display()),
        )
    })?;
    Ok(path)
}

/// Render the current selection for in-app playback.
#[tauri::command]
pub async fn render_playback(
    state: State<'_, AppState>,
    clips: Vec<ClipSpec>,
    range: Range,
) -> Result<String, AppError> {
    let directory = state.playback_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        render(&clips, range, &directory).map(|path| path.display().to_string())
    })
    .await
    .map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

#[cfg(test)]
#[path = "../../../tests/app/playback_tests.rs"]
mod tests;
