//! Audio decoding, resampling, mixing and waveform data for SvaraFlow.
//!
//! The public surface is small and documented. All audio that leaves this
//! crate is 16 kHz mono `f32` in the `[-1.0, 1.0]` nominal range, except
//! [`DecodedAudio`], which keeps the source sample rate and channel count.
//! Multi-channel media is averaged to mono; this is deliberate, because the
//! product analyses speech and does not render multi-channel audio itself.

#![deny(missing_docs)]

mod decode;
mod error;
mod mix;
mod resample;
mod silence;
mod vad;
mod waveform;

#[cfg(feature = "testing")]
pub mod testing;

#[cfg(feature = "vad")]
pub use vad::SileroVad;
pub use vad::{speech_segments_from_probs, VadSettings};

pub use decode::{decode_file, decode_mono_16k, DecodedAudio};
pub use error::{AudioError, Result};
pub use mix::{mix, mix_with, ClipSpec, MixResult, Range};
pub use resample::resample_mono;
pub use silence::{
    analyze, analyze_with_speech, analyze_with_vad, SilenceMode, SilenceResult, SilenceSettings,
    SilenceTiming,
};
pub use waveform::{peak_windows, quiet_split, rms_db_frames, DbFrame, WindowPeak};

/// Sample rate used by analysis, silence detection and the speech engine.
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Frame length for RMS analysis, in milliseconds.
pub const FRAME_MS: u32 = 10;

/// Reported floor for silent frames, in dBFS. A digital zero frame maps here
/// instead of negative infinity so results stay serialisable.
pub const MIN_DB: f32 = -120.0;
