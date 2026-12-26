//! Silence detection: frame energy, automatic threshold and keep/remove ranges.

use serde::{Deserialize, Serialize};

use crate::error::{AudioError, Result};
use crate::mix::Range;
use crate::waveform::rms_db_frames;
use crate::{MIN_DB, TARGET_SAMPLE_RATE};

/// Silence removal mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SilenceMode {
    /// Remove quiet ranges by energy.
    #[default]
    Remove,
    /// Keep the speech ranges a voice detector found and remove the gaps.
    /// [`analyze`] rejects this mode; call
    /// [`analyze_with_speech`](crate::analyze_with_speech) with the VAD ranges.
    SpeechAware,
}

/// Settings for one silence analysis run.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceSettings {
    /// Manual threshold in dBFS; ignored when [`auto`](Self::auto) is true.
    pub threshold_db: f32,
    /// Derive the threshold from the energy histogram.
    pub auto: bool,
    /// Quiet runs at least this long are removal candidates.
    pub remove_longer_than_ms: u64,
    /// Speech runs shorter than this are treated as quiet.
    pub keep_talks_longer_than_ms: u64,
    /// Extend each kept speech segment this far before it.
    pub margin_before_ms: u64,
    /// Extend each kept speech segment this far after it.
    pub margin_after_ms: u64,
    /// Removal mode: energy or speech-aware.
    #[serde(default)]
    pub mode: SilenceMode,
}

impl Default for SilenceSettings {
    fn default() -> Self {
        Self {
            threshold_db: -40.0,
            auto: true,
            remove_longer_than_ms: 50,
            keep_talks_longer_than_ms: 50,
            margin_before_ms: 50,
            margin_after_ms: 50,
            mode: SilenceMode::Remove,
        }
    }
}

/// The four timing fields set by a silence preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceTiming {
    /// Quiet runs at least this long are removed.
    pub remove_longer_than_ms: u64,
    /// Speech runs shorter than this are treated as quiet.
    pub keep_talks_longer_than_ms: u64,
    /// Margin added before kept speech.
    pub margin_before_ms: u64,
    /// Margin added after kept speech.
    pub margin_after_ms: u64,
}

impl SilenceTiming {
    /// Copy the four timing fields into a settings value, leaving the
    /// threshold and auto flag alone.
    pub fn apply_to(self, settings: &mut SilenceSettings) {
        settings.remove_longer_than_ms = self.remove_longer_than_ms;
        settings.keep_talks_longer_than_ms = self.keep_talks_longer_than_ms;
        settings.margin_before_ms = self.margin_before_ms;
        settings.margin_after_ms = self.margin_after_ms;
    }
}

/// Result of a silence analysis run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceResult {
    /// Ranges that stay in the timeline, sorted and contiguous with `remove`.
    pub keep: Vec<Range>,
    /// Ranges to remove, sorted and contiguous with `keep`.
    pub remove: Vec<Range>,
    /// Total removed duration in milliseconds.
    pub saved_ms: u64,
    /// Threshold actually used, in dBFS.
    pub detected_db: f32,
    /// True when the histogram had a single energy class and the safe fallback
    /// threshold was used. The caller can show this to the user.
    pub threshold_fallback: bool,
    /// What produced the speech decision.
    #[serde(default)]
    pub mode: SilenceMode,
}

/// Separation below which the histogram is treated as one energy class.
const MIN_SEPARATION_DB: f32 = 3.0;
/// Offset above the estimated noise floor used by the automatic threshold.
const NOISE_OFFSET_DB: f32 = 6.0;
/// Fraction of the noise-to-speech distance the offset may use.
const MAX_OFFSET_FRACTION: f32 = 0.4;
/// Safe fallback: classify only digital silence as quiet.
const FALLBACK_THRESHOLD_DB: f32 = MIN_DB + 1.0;
/// Frames at or below this level count as digital silence and are excluded
/// from the VAD-guided noise and speech levels.
const DIGITAL_SILENCE_DB: f32 = -90.0;
/// Fraction of the noise-to-VAD-speech gap placed above the VAD non-speech
/// noise floor, plus a 1 dB guard, keeping the threshold strictly between the
/// two classes.
const VAD_THRESHOLD_GAP_FRACTION: f32 = 0.5;
/// Guard above the class midpoint used by the VAD-guided threshold.
const VAD_MIDPOINT_GUARD_DB: f32 = 1.0;

fn samples_to_ms_floor(samples: usize) -> u64 {
    samples as u64 / (u64::from(TARGET_SAMPLE_RATE) / 1000)
}

fn samples_to_ms_ceil(samples: usize) -> u64 {
    (samples as u64).div_ceil(u64::from(TARGET_SAMPLE_RATE) / 1000)
}

fn push_interval(intervals: &mut Vec<Range>, start_ms: u64, end_ms: u64) {
    if end_ms <= start_ms {
        return;
    }
    if let Some(last) = intervals.last_mut() {
        if start_ms <= last.end_ms {
            last.end_ms = last.end_ms.max(end_ms);
            return;
        }
    }
    intervals.push(Range { start_ms, end_ms });
}

/// Estimate a threshold from the frame energy histogram.
///
/// The frames are split into two classes with Otsu's method over 1 dB bins.
/// The lower class mean is the noise floor; a small offset above it (up to 40%
/// of the gap to the speech mean) is the threshold. A histogram without two
/// distinct energy classes falls back to [`FALLBACK_THRESHOLD_DB`] and reports
/// `true` so the caller knows the result is conservative.
fn automatic_threshold(frames: &[f32]) -> (f32, bool) {
    let (min_db, max_db) = frames
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |acc, db| {
            (acc.0.min(*db), acc.1.max(*db))
        });
    if !min_db.is_finite() || !max_db.is_finite() || max_db - min_db < 0.5 {
        return (FALLBACK_THRESHOLD_DB, true);
    }

    let min_bin = min_db.floor() as i32;
    let max_bin = max_db.ceil() as i32;
    if max_bin <= min_bin {
        return (FALLBACK_THRESHOLD_DB, true);
    }
    let bin_count = (max_bin - min_bin + 1) as usize;
    let mut histogram = vec![0_u64; bin_count];
    for db in frames {
        let index = (db.floor() as i32 - min_bin).clamp(0, bin_count as i32 - 1) as usize;
        histogram[index] += 1;
    }

    let total: u64 = frames.len() as u64;
    let weighted_sum: f64 = histogram
        .iter()
        .enumerate()
        .map(|(index, count)| index as f64 * *count as f64)
        .sum();

    let mut weight_low = 0_u64;
    let mut sum_low = 0.0_f64;
    let mut best_variance = 0.0_f64;
    let mut best_split = None;
    for (index, count) in histogram.iter().enumerate().take(bin_count - 1) {
        weight_low += *count;
        if weight_low == 0 {
            continue;
        }
        let weight_high = total - weight_low;
        if weight_high == 0 {
            break;
        }
        sum_low += index as f64 * *count as f64;
        let mean_low = sum_low / weight_low as f64;
        let mean_high = (weighted_sum - sum_low) / weight_high as f64;
        let variance = weight_low as f64 * weight_high as f64 * (mean_low - mean_high).powi(2);
        if variance > best_variance {
            best_variance = variance;
            best_split = Some(index + 1);
        }
    }

    let Some(split) = best_split else {
        return (FALLBACK_THRESHOLD_DB, true);
    };

    let mut noise_sum = 0.0_f64;
    let mut noise_count = 0_u64;
    let mut speech_sum = 0.0_f64;
    let mut speech_count = 0_u64;
    for (index, count) in histogram.iter().enumerate() {
        let center = (min_bin + index as i32) as f64;
        if index < split {
            noise_sum += center * *count as f64;
            noise_count += *count;
        } else {
            speech_sum += center * *count as f64;
            speech_count += *count;
        }
    }
    if noise_count == 0 || speech_count == 0 {
        return (FALLBACK_THRESHOLD_DB, true);
    }
    let noise = (noise_sum / noise_count as f64) as f32;
    let speech = (speech_sum / speech_count as f64) as f32;
    if speech - noise < MIN_SEPARATION_DB {
        return (FALLBACK_THRESHOLD_DB, true);
    }

    let offset = NOISE_OFFSET_DB.min(MAX_OFFSET_FRACTION * (speech - noise));
    (noise + offset.max(1.0), false)
}

#[derive(Debug, Clone, Copy)]
struct Run {
    start_ms: u64,
    end_ms: u64,
    first_frame: usize,
    last_frame: usize,
    value: bool,
}

fn build_runs(flags: &[bool], frames: &[(u64, u64)]) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < flags.len() {
        let value = flags[index];
        let start_frame = index;
        index += 1;
        while index < flags.len() && flags[index] == value {
            index += 1;
        }
        let end_frame = index;
        runs.push(Run {
            start_ms: frames[start_frame].0,
            end_ms: frames[end_frame - 1].1,
            first_frame: start_frame,
            last_frame: end_frame,
            value,
        });
    }
    runs
}

fn subtract_kept(removal: Range, kept: &[Range]) -> Vec<Range> {
    let mut fragments = vec![removal];
    for keep in kept {
        let mut next = Vec::new();
        for fragment in fragments {
            if keep.end_ms <= fragment.start_ms || keep.start_ms >= fragment.end_ms {
                next.push(fragment);
                continue;
            }
            if keep.start_ms > fragment.start_ms {
                next.push(Range {
                    start_ms: fragment.start_ms,
                    end_ms: keep.start_ms,
                });
            }
            if keep.end_ms < fragment.end_ms {
                next.push(Range {
                    start_ms: keep.end_ms,
                    end_ms: fragment.end_ms,
                });
            }
        }
        fragments = next;
        if fragments.is_empty() {
            break;
        }
    }
    fragments
}

/// Analyse mono 16 kHz audio and return keep and remove ranges.
///
/// The input must be mono at 16 kHz (use [`crate::decode_mono_16k`] or
/// [`crate::mix`]). Frames are 10 ms RMS windows. Frames below the threshold
/// are quiet; speech runs shorter than `keep_talks_longer_than_ms` become
/// quiet; quiet runs at least `remove_longer_than_ms` long (measured before
/// margins) are removal candidates. Margins extend kept speech and therefore
/// shrink removals. `keep` and `remove` tile the whole input exactly, are
/// sorted and never overlap.
///
/// The function is pure and deterministic and does not panic for empty,
/// very short, all-silent, all-speech, constant-noise or single-class input.
pub fn analyze(pcm: &[f32], settings: &SilenceSettings) -> Result<SilenceResult> {
    if settings.mode == SilenceMode::SpeechAware {
        return Err(AudioError::Invalid(
            "speech-aware silence needs VAD ranges; call analyze_with_speech".to_string(),
        ));
    }
    if !settings.auto && !settings.threshold_db.is_finite() {
        return Err(AudioError::Invalid(
            "manual silence threshold is not finite".to_string(),
        ));
    }

    let duration_ms = samples_to_ms_ceil(pcm.len());
    if pcm.is_empty() {
        return Ok(SilenceResult {
            keep: Vec::new(),
            remove: Vec::new(),
            saved_ms: 0,
            detected_db: if settings.auto {
                FALLBACK_THRESHOLD_DB
            } else {
                settings.threshold_db
            },
            threshold_fallback: settings.auto,
            mode: SilenceMode::Remove,
        });
    }

    let energy = rms_db_frames(pcm, TARGET_SAMPLE_RATE);
    let frame_times: Vec<(u64, u64)> = energy
        .iter()
        .map(|frame| {
            (
                samples_to_ms_floor(frame.start_sample),
                samples_to_ms_ceil(frame.end_sample),
            )
        })
        .collect();

    let (threshold, threshold_fallback) = if settings.auto {
        let dbs: Vec<f32> = energy.iter().map(|frame| frame.db).collect();
        automatic_threshold(&dbs)
    } else {
        (settings.threshold_db, false)
    };

    let mut quiet: Vec<bool> = energy.iter().map(|frame| frame.db < threshold).collect();

    let speech_flags: Vec<bool> = quiet.iter().map(|quiet| !quiet).collect();
    // Speech runs shorter than keep_talks_longer_than_ms become quiet.
    for run in build_runs(&speech_flags, &frame_times)
        .into_iter()
        .filter(|run| run.value)
    {
        if run.end_ms - run.start_ms < settings.keep_talks_longer_than_ms {
            for flag in &mut quiet[run.first_frame..run.last_frame] {
                *flag = true;
            }
        }
    }

    let speech_flags: Vec<bool> = quiet.iter().map(|quiet| !quiet).collect();
    let speech_runs: Vec<Run> = build_runs(&speech_flags, &frame_times)
        .into_iter()
        .filter(|run| run.value)
        .collect();
    let speech_ranges: Vec<Range> = speech_runs
        .iter()
        .map(|run| Range {
            start_ms: run.start_ms,
            end_ms: run.end_ms,
        })
        .collect();

    Ok(finish_result(
        duration_ms,
        settings,
        &speech_ranges,
        threshold,
        threshold_fallback,
        SilenceMode::Remove,
    ))
}

/// Median of a non-empty list of finite values.
fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) * 0.5
    }
}

/// Analyse silence with Silero VAD speech regions guiding the noise floor and
/// protecting word edges.
///
/// The caller runs the VAD (for example [`crate::SileroVad`]) and passes its
/// speech sample ranges. Frames outside those ranges and above
/// [`DIGITAL_SILENCE_DB`] estimate the room-noise floor; frames inside the
/// ranges and above that floor estimate the speech level. Their median values
/// place the automatic threshold between the two classes, so digital-zero gaps
/// can never pull the threshold toward [`MIN_DB`]. A short energy speech run
/// near a VAD speech region (within `keep_talks_longer_than_ms`) is protected
/// from the short-talk cleanup, protecting word edges. Manual settings still
/// use `threshold_db`; a missing class or too small a separation falls back to
/// [`FALLBACK_THRESHOLD_DB`] with `threshold_fallback` set. The remaining
/// minimum-talk, margin and removal rules match [`analyze`].
pub fn analyze_with_vad(
    pcm: &[f32],
    settings: &SilenceSettings,
    speech_ranges: &[std::ops::Range<usize>],
) -> Result<SilenceResult> {
    if settings.mode == SilenceMode::SpeechAware {
        return Err(AudioError::Invalid(
            "VAD-guided silence uses SilenceMode::Remove; analyze_with_speech is the VAD-only mode"
                .to_string(),
        ));
    }
    if !settings.auto && !settings.threshold_db.is_finite() {
        return Err(AudioError::Invalid(
            "manual silence threshold is not finite".to_string(),
        ));
    }
    let duration_ms = samples_to_ms_ceil(pcm.len());
    if pcm.is_empty() {
        return Ok(SilenceResult {
            keep: Vec::new(),
            remove: Vec::new(),
            saved_ms: 0,
            detected_db: if settings.auto {
                FALLBACK_THRESHOLD_DB
            } else {
                settings.threshold_db
            },
            threshold_fallback: settings.auto,
            mode: SilenceMode::Remove,
        });
    }

    let energy = rms_db_frames(pcm, TARGET_SAMPLE_RATE);
    let frame_times: Vec<(u64, u64)> = energy
        .iter()
        .map(|frame| {
            (
                samples_to_ms_floor(frame.start_sample),
                samples_to_ms_ceil(frame.end_sample),
            )
        })
        .collect();
    let mut vad_speech = vec![false; energy.len()];
    for range in speech_ranges {
        let start = range.start.min(pcm.len());
        let end = range.end.min(pcm.len());
        if end <= start {
            continue;
        }
        for (index, frame) in energy.iter().enumerate() {
            if frame.end_sample > start && frame.start_sample < end {
                vad_speech[index] = true;
            }
        }
    }

    let (threshold, threshold_fallback) = if settings.auto {
        let mut noise = Vec::new();
        let mut speech = Vec::new();
        for (index, frame) in energy.iter().enumerate() {
            if !frame.db.is_finite() || frame.db <= DIGITAL_SILENCE_DB {
                continue;
            }
            if vad_speech[index] {
                speech.push(frame.db);
            } else {
                noise.push(frame.db);
            }
        }
        if noise.is_empty() || speech.is_empty() {
            (FALLBACK_THRESHOLD_DB, true)
        } else {
            let noise_floor = median(&mut noise);
            let speech_level = median(&mut speech);
            let gap = speech_level - noise_floor;
            if gap < MIN_SEPARATION_DB {
                (FALLBACK_THRESHOLD_DB, true)
            } else {
                let offset = (gap * VAD_THRESHOLD_GAP_FRACTION + VAD_MIDPOINT_GUARD_DB)
                    .min(gap - 1.0)
                    .max(1.0);
                (noise_floor + offset, false)
            }
        }
    } else {
        (settings.threshold_db, false)
    };

    // Protect word edges: VAD speech regions and the keep-talk window around
    // them are never swallowed by the short-talk cleanup.
    let guard_frames = usize::try_from(settings.keep_talks_longer_than_ms.div_ceil(10))
        .unwrap_or(usize::MAX / 2)
        .min(energy.len());
    let mut protected = vec![false; energy.len()];
    if guard_frames > 0 {
        for index in 0..vad_speech.len() {
            if !vad_speech[index] {
                continue;
            }
            let start = index.saturating_sub(guard_frames);
            let end = (index + guard_frames + 1).min(protected.len());
            for flag in &mut protected[start..end] {
                *flag = true;
            }
        }
    } else {
        protected = vad_speech.clone();
    }

    let mut quiet: Vec<bool> = energy.iter().map(|frame| frame.db < threshold).collect();
    let speech_flags: Vec<bool> = quiet.iter().map(|quiet| !quiet).collect();
    for run in build_runs(&speech_flags, &frame_times)
        .into_iter()
        .filter(|run| run.value)
    {
        if run.end_ms - run.start_ms < settings.keep_talks_longer_than_ms
            && !protected[run.first_frame..run.last_frame]
                .iter()
                .any(|value| *value)
        {
            for flag in &mut quiet[run.first_frame..run.last_frame] {
                *flag = true;
            }
        }
    }

    let speech_flags: Vec<bool> = quiet.iter().map(|quiet| !quiet).collect();
    let speech_runs: Vec<Run> = build_runs(&speech_flags, &frame_times)
        .into_iter()
        .filter(|run| run.value)
        .collect();
    let speech_ranges_ms: Vec<Range> = speech_runs
        .iter()
        .map(|run| Range {
            start_ms: run.start_ms,
            end_ms: run.end_ms,
        })
        .collect();

    Ok(finish_result(
        duration_ms,
        settings,
        &speech_ranges_ms,
        threshold,
        threshold_fallback,
        SilenceMode::Remove,
    ))
}

/// Remove the gaps between speech ranges supplied by a voice detector.
///
/// This is the speech-aware silence mode selected by
/// [`SilenceMode::SpeechAware`]. The caller runs the VAD (for example
/// [`crate::SileroVad`](crate::SileroVad)) and passes its sample ranges; the
/// function applies the same minimum-speech, margin and removal-length rules
/// as [`analyze`]. `detectedDb` is [`MIN_DB`] because no energy threshold is
/// used; the `mode` field tells the caller which decision produced the result.
pub fn analyze_with_speech(
    pcm: &[f32],
    settings: &SilenceSettings,
    speech: &[std::ops::Range<usize>],
) -> Result<SilenceResult> {
    if settings.mode != SilenceMode::SpeechAware {
        return Err(AudioError::Invalid(
            "analyze_with_speech needs SilenceMode::SpeechAware".to_string(),
        ));
    }
    let duration_ms = samples_to_ms_ceil(pcm.len());
    if duration_ms == 0 {
        return Ok(SilenceResult {
            keep: Vec::new(),
            remove: Vec::new(),
            saved_ms: 0,
            detected_db: MIN_DB,
            threshold_fallback: false,
            mode: SilenceMode::SpeechAware,
        });
    }
    let mut runs: Vec<Range> = Vec::new();
    for range in speech {
        let start = range.start.min(pcm.len());
        let end = range.end.min(pcm.len());
        if end <= start {
            continue;
        }
        let start_ms = samples_to_ms_floor(start);
        let end_ms = samples_to_ms_ceil(end);
        if end_ms.saturating_sub(start_ms) < settings.keep_talks_longer_than_ms {
            continue;
        }
        push_interval(&mut runs, start_ms, end_ms);
    }
    Ok(finish_result(
        duration_ms,
        settings,
        &runs,
        MIN_DB,
        false,
        SilenceMode::SpeechAware,
    ))
}

/// Turn speech runs in milliseconds into the tiled keep/remove result.
fn finish_result(
    duration_ms: u64,
    settings: &SilenceSettings,
    speech_runs: &[Range],
    detected_db: f32,
    threshold_fallback: bool,
    mode: SilenceMode,
) -> SilenceResult {
    // Kept speech, extended by margins.
    let mut kept: Vec<Range> = Vec::new();
    for run in speech_runs {
        let start = run.start_ms.saturating_sub(settings.margin_before_ms);
        let end = run
            .end_ms
            .saturating_add(settings.margin_after_ms)
            .min(duration_ms);
        push_interval(&mut kept, start, end);
    }

    // Quiet gaps are measured before the margins; margins shrink the removal.
    let mut remove: Vec<Range> = Vec::new();
    let mut cursor = 0_u64;
    for run in speech_runs {
        let start = run.start_ms.min(duration_ms);
        if start > cursor {
            let gap = Range {
                start_ms: cursor,
                end_ms: start,
            };
            if gap.end_ms - gap.start_ms >= settings.remove_longer_than_ms {
                for fragment in subtract_kept(gap, &kept) {
                    push_interval(&mut remove, fragment.start_ms, fragment.end_ms);
                }
            }
        }
        cursor = cursor.max(run.end_ms.min(duration_ms));
    }
    if cursor < duration_ms {
        let gap = Range {
            start_ms: cursor,
            end_ms: duration_ms,
        };
        if gap.end_ms - gap.start_ms >= settings.remove_longer_than_ms {
            for fragment in subtract_kept(gap, &kept) {
                push_interval(&mut remove, fragment.start_ms, fragment.end_ms);
            }
        }
    }

    let mut keep: Vec<Range> = Vec::new();
    let mut position = 0_u64;
    for removal in &remove {
        push_interval(&mut keep, position, removal.start_ms);
        position = removal.end_ms;
    }
    push_interval(&mut keep, position, duration_ms);

    let saved_ms = remove
        .iter()
        .map(|range| range.end_ms - range.start_ms)
        .sum();

    SilenceResult {
        keep,
        remove,
        saved_ms,
        detected_db,
        threshold_fallback,
        mode,
    }
}
