//! Waveform and energy series shared by the UI and silence detection.

use crate::{FRAME_MS, MIN_DB};

/// One RMS analysis frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DbFrame {
    /// First sample of the frame (inclusive).
    pub start_sample: usize,
    /// One past the last sample of the frame (exclusive).
    pub end_sample: usize,
    /// RMS level in dBFS, floored at [`MIN_DB`].
    pub db: f32,
}

/// Minimum and maximum sample in one peak window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPeak {
    /// Start of the window in milliseconds.
    pub start_ms: u64,
    /// Smallest sample value in the window.
    pub min: f32,
    /// Largest sample value in the window.
    pub max: f32,
}

/// Compute the 10 ms RMS series for `pcm` at `sample_rate`.
///
/// The final frame may be shorter than 10 ms so the frames tile the input
/// exactly. Digital silence maps to [`MIN_DB`] rather than negative
/// infinity, which keeps the series serialisable. A zero sample rate or
/// empty input returns an empty series.
pub fn rms_db_frames(pcm: &[f32], sample_rate: u32) -> Vec<DbFrame> {
    if sample_rate == 0 || pcm.is_empty() {
        return Vec::new();
    }
    let frame_len = ((u64::from(sample_rate) * u64::from(crate::FRAME_MS)) / 1000) as usize;
    if frame_len == 0 {
        return Vec::new();
    }

    pcm.chunks(frame_len)
        .enumerate()
        .map(|(index, frame)| {
            let start_sample = index * frame_len;
            let end_sample = start_sample + frame.len();
            let mean_square = frame
                .iter()
                .map(|value| {
                    if value.is_finite() {
                        value * value
                    } else {
                        0.0
                    }
                })
                .sum::<f32>()
                / frame.len() as f32;
            let db = if mean_square > 0.0 {
                (20.0 * mean_square.sqrt().log10()).max(MIN_DB)
            } else {
                MIN_DB
            };
            DbFrame {
                start_sample,
                end_sample,
                db,
            }
        })
        .collect()
}

/// Find a quiet pause near the middle of `pcm`.
///
/// Searches the central half of the signal for a 300 ms run whose mean level is
/// at least 20 dB below the loudest frame in that range, and returns the sample
/// index in the middle of the quietest run. `None` means the signal has no such
/// pause. The index can split a long VAD job without cutting speech, because a
/// pause this long already ends a speech run and lets the model's recurrent
/// state decay.
pub fn quiet_split(pcm: &[f32], sample_rate: u32) -> Option<usize> {
    const RUN_MS: u32 = 300;
    const BELOW_DB: f32 = 20.0;
    if sample_rate == 0 || pcm.is_empty() {
        return None;
    }
    let frames = rms_db_frames(pcm, sample_rate);
    let frame_ms = usize::try_from(FRAME_MS).ok()?;
    let run_ms = usize::try_from(RUN_MS).ok()?;
    let run = run_ms.div_ceil(frame_ms).max(1);
    let quarter = frames.len() / 4;
    if quarter < run * 2 {
        return None;
    }
    let first = quarter;
    let last = frames.len() - quarter - run;
    if last < first {
        return None;
    }
    let mut best_mean = f32::INFINITY;
    let mut best_start = first;
    for index in first..=last {
        let mean = frames[index..index + run]
            .iter()
            .map(|frame| frame.db)
            .sum::<f32>()
            / run as f32;
        if mean < best_mean {
            best_mean = mean;
            best_start = index;
        }
    }
    let loudest = frames[first..last + run]
        .iter()
        .map(|frame| frame.db)
        .fold(f32::NEG_INFINITY, f32::max);
    if loudest - best_mean < BELOW_DB {
        return None;
    }
    Some(frames[best_start + run / 2].start_sample)
}

/// Compute minimum and maximum sample values per window of `window_ms`.
///
/// Windows of roughly 10 to 50 ms suit a UI waveform. The final window may
/// be shorter, so the windows tile the input exactly. A zero window or zero
/// sample rate returns an empty series.
pub fn peak_windows(pcm: &[f32], sample_rate: u32, window_ms: u32) -> Vec<WindowPeak> {
    if sample_rate == 0 || window_ms == 0 || pcm.is_empty() {
        return Vec::new();
    }
    let window_len = ((u64::from(sample_rate) * u64::from(window_ms)) / 1000).max(1) as usize;
    pcm.chunks(window_len)
        .enumerate()
        .map(|(index, window)| {
            let start_sample = index * window_len;
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            for value in window {
                let value = if value.is_nan() { 0.0 } else { *value };
                min = min.min(value);
                max = max.max(value);
            }
            WindowPeak {
                start_ms: (start_sample as u64 * 1000) / u64::from(sample_rate),
                min: if min.is_finite() { min } else { 0.0 },
                max: if max.is_finite() { max } else { 0.0 },
            }
        })
        .collect()
}
