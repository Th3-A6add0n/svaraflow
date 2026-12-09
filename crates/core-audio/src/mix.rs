//! Mixing clip maps onto a common 16 kHz mono timeline.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::decode::decode_mono_16k;
use crate::error::{AudioError, Result};
use crate::TARGET_SAMPLE_RATE;

/// A time range on the timeline, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Range {
    /// Inclusive start in milliseconds.
    pub start_ms: u64,
    /// Exclusive end in milliseconds.
    pub end_ms: u64,
}

/// One audio clip as the host bridge reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSpec {
    /// Source media path.
    pub path: PathBuf,
    /// Source in-point in milliseconds.
    pub src_in_ms: u64,
    /// Source out-point in milliseconds (exclusive).
    pub src_out_ms: u64,
    /// Placement on the timeline in milliseconds.
    pub timeline_start_ms: u64,
    /// Playback speed; 2.0 halves the duration.
    pub speed: f64,
    /// Disabled clips are ignored.
    pub enabled: bool,
    /// Linear gain in dB.
    pub gain_db: f64,
}

/// Mixed mono audio for a requested range.
#[derive(Debug, Clone, PartialEq)]
pub struct MixResult {
    /// Always [`TARGET_SAMPLE_RATE`].
    pub sample_rate: u32,
    /// Start of the requested range in milliseconds.
    pub start_ms: u64,
    /// Mono samples for `[range.start_ms, range.end_ms)`; gaps are zeros.
    pub samples: Vec<f32>,
}

/// Upper bound on a single mix or clip, about 24 hours at 16 kHz.
const MAX_FRAMES: usize = TARGET_SAMPLE_RATE as usize * 60 * 60 * 24;

/// Upper bound on the clips in one map. A hostile host cannot make the app
/// decode an unbounded number of files in one call.
pub const MAX_CLIPS: usize = 512;

/// Upper bound on the total source frames one call may decode.
const MAX_TOTAL_SOURCE_FRAMES: usize = MAX_FRAMES * 4;

/// Slower and faster speeds outside this range are rejected as invalid.
const MIN_SPEED: f64 = 0.01;
const MAX_SPEED: f64 = 100.0;

fn ms_to_samples(ms: u64) -> Result<usize> {
    let per_ms = u64::from(crate::TARGET_SAMPLE_RATE) / 1000;
    usize::try_from(ms)
        .ok()
        .and_then(|value| value.checked_mul(per_ms as usize))
        .ok_or_else(|| AudioError::Invalid("time range overflows the sample index".to_string()))
}

/// Mix enabled clips into one mono 16 kHz buffer over `range`.
///
/// Every clip is decoded, averaged to mono and resampled to 16 kHz once per
/// path, then placed at `timeline_start_ms` and read at `speed`. Gaps are
/// zeros. Samples are summed in `f32` and never clipped, so overlapping
/// clips can exceed 1.0 by design. Disabled clips and clips that fall
/// outside the range contribute nothing.
pub fn mix(clips: &[ClipSpec], range: Range) -> Result<MixResult> {
    mix_with(clips, range, |path| decode_mono_16k(path).map(Arc::new))
}

/// Mix like [`mix`], but decode through the caller's cache.
///
/// `decode` is called at most once per distinct path in one call. The app
/// passes its shared PCM cache so waveform, analysis and playback reuse one
/// decode. The callback must return mono 16 kHz samples, in the same shape as
/// [`decode_mono_16k`].
pub fn mix_with<F>(clips: &[ClipSpec], range: Range, mut decode: F) -> Result<MixResult>
where
    F: FnMut(&std::path::Path) -> Result<Arc<Vec<f32>>>,
{
    if range.end_ms < range.start_ms {
        return Err(AudioError::Invalid(
            "range end is before its start".to_string(),
        ));
    }
    if clips.len() > MAX_CLIPS {
        return Err(AudioError::Invalid(format!(
            "the clip map has more than {MAX_CLIPS} clips"
        )));
    }
    let frame_count = ms_to_samples(range.end_ms - range.start_ms)?;
    if frame_count > MAX_FRAMES {
        return Err(AudioError::Invalid(
            "range is longer than the 24 hour mix limit".to_string(),
        ));
    }

    let mut output: Vec<f32> = Vec::new();
    output
        .try_reserve_exact(frame_count)
        .map_err(|_| AudioError::Invalid("could not allocate the mix buffer".to_string()))?;
    output.resize(frame_count, 0.0);

    if frame_count == 0 {
        return Ok(MixResult {
            sample_rate: TARGET_SAMPLE_RATE,
            start_ms: range.start_ms,
            samples: output,
        });
    }

    let range_start = i128::from(range.start_ms) * i128::from(crate::TARGET_SAMPLE_RATE / 1000);
    let range_end = i128::from(range.end_ms) * i128::from(crate::TARGET_SAMPLE_RATE / 1000);

    let mut cache: HashMap<PathBuf, Arc<Vec<f32>>> = HashMap::new();
    let mut total_source_frames = 0_usize;

    for clip in clips.iter().filter(|clip| clip.enabled) {
        if !clip.speed.is_finite() || !(MIN_SPEED..=MAX_SPEED).contains(&clip.speed) {
            return Err(AudioError::Invalid(format!(
                "clip speed {} is outside the supported range",
                clip.speed
            )));
        }
        if !clip.gain_db.is_finite() {
            return Err(AudioError::Invalid("clip gain is not finite".to_string()));
        }
        let gain = 10.0_f64.powf(clip.gain_db / 20.0);
        if !gain.is_finite() {
            return Err(AudioError::Invalid(
                "clip gain is too large to represent".to_string(),
            ));
        }
        let gain = gain as f32;
        if !gain.is_finite() {
            return Err(AudioError::Invalid(
                "clip gain is too large to represent".to_string(),
            ));
        }

        if clip.src_out_ms < clip.src_in_ms {
            return Err(AudioError::Invalid(
                "clip source out-point is before its in-point".to_string(),
            ));
        }
        let source_in = ms_to_samples(clip.src_in_ms)?;
        let source_out = ms_to_samples(clip.src_out_ms)?;
        let source_frames = source_out - source_in;
        if source_frames > MAX_FRAMES {
            return Err(AudioError::Invalid(
                "clip is longer than the 24 hour mix limit".to_string(),
            ));
        }
        total_source_frames = total_source_frames.saturating_add(source_frames);
        if total_source_frames > MAX_TOTAL_SOURCE_FRAMES {
            return Err(AudioError::Invalid(
                "the clip map decodes more than the 4 x 24 hour source limit".to_string(),
            ));
        }
        let clip_frames = ((source_frames as f64) / clip.speed).round() as usize;
        if clip_frames > MAX_FRAMES {
            return Err(AudioError::Invalid(
                "clip is longer than the 24 hour mix limit".to_string(),
            ));
        }
        if clip_frames == 0 {
            continue;
        }

        if !cache.contains_key(&clip.path) {
            let samples = decode(&clip.path)?;
            cache.insert(clip.path.clone(), samples);
        }
        let source = cache
            .get(&clip.path)
            .expect("the decoded source was inserted above");

        let clip_start =
            i128::from(clip.timeline_start_ms) * i128::from(crate::TARGET_SAMPLE_RATE / 1000);
        let clip_end = clip_start + clip_frames as i128;
        let destination_start = clip_start.max(range_start);
        let destination_end = clip_end.min(range_end);
        if destination_end <= destination_start {
            continue;
        }

        let first = (destination_start - clip_start) as usize;
        let last = (destination_end - clip_start) as usize;
        let destination_offset = (clip_start + first as i128 - range_start) as usize;

        if clip.speed == 1.0 {
            for (offset, index) in (first..last).enumerate() {
                let source_index = source_in + index;
                if source_index >= source_out || source_index >= source.len() {
                    break;
                }
                output[destination_offset + offset] += source[source_index] * gain;
            }
            continue;
        }

        for (offset, index) in (first..last).enumerate() {
            let position = source_in as f64 + index as f64 * clip.speed;
            let base = position.floor() as usize;
            if base >= source_out || base >= source.len() {
                break;
            }
            let fraction = (position - base as f64) as f32;
            let current = source[base];
            let next_index = base + 1;
            let next = if next_index < source_out && next_index < source.len() {
                source[next_index]
            } else {
                current
            };
            let sample = current + (next - current) * fraction;
            output[destination_offset + offset] += sample * gain;
        }
    }

    Ok(MixResult {
        sample_rate: TARGET_SAMPLE_RATE,
        start_ms: range.start_ms,
        samples: output,
    })
}
