//! Silero VAD v5/v6 on ONNX Runtime and speech range smoothing.
//!
//! The model is a separate download (Silero VAD v6.3, MIT, pinned in the pack
//! manifest); no model file is committed. Input audio is 16 kHz mono `f32`, the crate's standard format.
//! The model consumes 512 new samples plus a 64-sample context from the
//! previous step, exactly like the reference wrapper.

use std::ops::Range;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{AudioError, Result};
use crate::TARGET_SAMPLE_RATE;

/// Samples per model step at 16 kHz.
pub const VAD_CHUNK_SAMPLES: usize = 512;

/// Context samples prepended to each model step at 16 kHz.
pub const VAD_CONTEXT_SAMPLES: usize = 64;

const STATE_VALUES: usize = 2 * 128;

/// Two sessions label the two segments of a long timeline in parallel.
const VAD_SESSION_COUNT: usize = 2;
/// Pre-roll chunks that warm the second segment state before its output.
const VAD_PREROLL_CHUNKS: usize = 32;

/// Settings for the Silero VAD.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VadSettings {
    /// Probability at which speech starts.
    pub threshold: f32,
    /// Probability below which speech may end; the reference default is
    /// [`Self::threshold`] minus 0.15, with a floor of 0.01.
    pub negative_threshold: f32,
    /// Speech runs shorter than this are discarded.
    pub min_speech_ms: u64,
    /// Silence at least this long ends a speech run.
    pub min_silence_ms: u64,
    /// Padding added on both sides of each kept speech run.
    pub speech_pad_ms: u64,
}

impl Default for VadSettings {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            negative_threshold: 0.35,
            min_speech_ms: 250,
            min_silence_ms: 100,
            speech_pad_ms: 30,
        }
    }
}

impl VadSettings {
    fn validate(&self) -> Result<()> {
        if !(0.0..=1.0).contains(&self.threshold) || !self.threshold.is_finite() {
            return Err(AudioError::Invalid(
                "VAD threshold must be finite and between 0 and 1".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.negative_threshold) || !self.negative_threshold.is_finite() {
            return Err(AudioError::Invalid(
                "VAD negative threshold must be finite and between 0 and 1".to_string(),
            ));
        }
        Ok(())
    }

    fn samples(&self, milliseconds: u64) -> usize {
        (milliseconds.saturating_mul(u64::from(TARGET_SAMPLE_RATE)) / 1000) as usize
    }
}

/// Turn per-step speech probabilities into sample ranges.
///
/// This is the pure part of the VAD: it applies the start threshold, the
/// negative threshold, minimum speech, minimum silence and symmetric padding.
/// Ranges are clamped to `total_samples`, sorted and never overlap.
pub fn speech_segments_from_probs(
    probabilities: &[f32],
    chunk_samples: usize,
    total_samples: usize,
    settings: &VadSettings,
) -> Vec<Range<usize>> {
    if probabilities.is_empty() || chunk_samples == 0 || total_samples == 0 {
        return Vec::new();
    }
    let minimum_silence = settings.samples(settings.min_silence_ms);
    let minimum_speech = settings.samples(settings.min_speech_ms);
    let padding = settings.samples(settings.speech_pad_ms);
    let threshold = settings.threshold.clamp(0.0, 1.0);
    let negative = settings.negative_threshold.clamp(0.0, 1.0);

    let mut raw: Vec<Range<usize>> = Vec::new();
    let mut triggered = false;
    let mut raw_start = 0usize;
    let mut silence_start: Option<usize> = None;

    for (index, probability) in probabilities.iter().enumerate() {
        let position = index.saturating_mul(chunk_samples);
        if *probability >= threshold {
            if !triggered {
                triggered = true;
                raw_start = position;
                silence_start = None;
            } else {
                silence_start = None;
            }
        } else if triggered && *probability < negative {
            let start_of_silence = *silence_start.get_or_insert(position);
            if position.saturating_sub(start_of_silence) >= minimum_silence {
                close_speech(
                    &mut raw,
                    raw_start,
                    start_of_silence,
                    minimum_speech,
                    total_samples,
                );
                triggered = false;
                silence_start = None;
            }
        }
    }
    if triggered {
        close_speech(
            &mut raw,
            raw_start,
            probabilities.len().saturating_mul(chunk_samples),
            minimum_speech,
            total_samples,
        );
    }

    let mut segments: Vec<Range<usize>> = Vec::with_capacity(raw.len());
    for range in raw {
        let start = range.start.saturating_sub(padding);
        let mut end = (range.end + padding).min(total_samples);
        let start = start.min(end);
        if let Some(previous) = segments.last_mut() {
            if start < previous.end {
                previous.end = previous.end.max(end);
                continue;
            }
        }
        if end > total_samples {
            end = total_samples;
        }
        if start < end {
            segments.push(start..end);
        }
    }
    segments
}

fn close_speech(
    out: &mut Vec<Range<usize>>,
    start: usize,
    end: usize,
    minimum_speech: usize,
    total_samples: usize,
) {
    let end = end.min(total_samples);
    if end > start && end - start >= minimum_speech {
        out.push(start..end);
    }
}

#[cfg(feature = "vad")]
mod runtime {
    use std::sync::{Condvar, Mutex};

    use ort::environment::Environment;
    use ort::session::Session;
    use ort::value::Tensor;

    use super::{
        speech_segments_from_probs, AudioError, Path, Result, VadSettings, VAD_CHUNK_SAMPLES,
        VAD_CONTEXT_SAMPLES, VAD_PREROLL_CHUNKS, VAD_SESSION_COUNT,
    };
    use crate::TARGET_SAMPLE_RATE;

    static ENVIRONMENT: std::sync::OnceLock<Environment> = std::sync::OnceLock::new();
    static ENVIRONMENT_LOCK: Mutex<()> = Mutex::new(());

    fn environment() -> Result<&'static Environment> {
        if let Some(environment) = ENVIRONMENT.get() {
            return Ok(environment);
        }
        let _guard = ENVIRONMENT_LOCK
            .lock()
            .map_err(|_| AudioError::VadModel("environment lock is poisoned".to_string()))?;
        if ENVIRONMENT.get().is_none() {
            let environment = ort::init()
                .with_name("svaraflow")
                .build()
                .map_err(|error| AudioError::VadModel(error.to_string()))?;
            let _ = ENVIRONMENT.set(environment);
        }
        ENVIRONMENT
            .get()
            .ok_or_else(|| AudioError::VadModel("ONNX Runtime environment is missing".to_string()))
    }

    /// Silero VAD with a two-session pool.
    ///
    /// The pool lets [`SileroVad::speech`] label two segments of a long
    /// timeline in parallel; a concurrent caller waits for both sessions to
    /// become free. Each session is independent and holds no state after a
    /// call.
    pub struct SileroVad {
        sessions: Mutex<Vec<Session>>,
        available: Condvar,
        settings: VadSettings,
    }

    impl std::fmt::Debug for SileroVad {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter
                .debug_struct("SileroVad")
                .field("settings", &self.settings)
                .finish_non_exhaustive()
        }
    }

    impl SileroVad {
        /// Load a Silero VAD v5/v6 ONNX model.
        pub fn new(model_path: impl AsRef<Path>, settings: VadSettings) -> Result<Self> {
            settings.validate()?;
            let environment = environment()?;
            let mut sessions = Vec::with_capacity(VAD_SESSION_COUNT);
            for _ in 0..VAD_SESSION_COUNT {
                let mut builder = Session::builder(environment)
                    .map_err(|error| AudioError::VadModel(error.to_string()))?
                    // The model is tiny (2.3 MB); a single intra-op thread
                    // avoids the thread-pool synchronisation that dominates
                    // each 32 ms step when the pool is sized for the machine.
                    .with_intra_threads(1)
                    .map_err(|error| AudioError::VadModel(error.to_string()))?;
                sessions.push(
                    builder
                        .commit_from_file(model_path.as_ref())
                        .map_err(|error| AudioError::VadModel(error.to_string()))?,
                );
            }
            Ok(Self {
                sessions: Mutex::new(sessions),
                available: Condvar::new(),
                settings,
            })
        }

        /// Return the speech ranges in a 16 kHz mono signal.
        ///
        /// The whole timeline is always labelled, never sampled. A longer
        /// input is split into two segments labelled in parallel on two CPU
        /// threads; the second segment starts a fixed pre-roll before the
        /// split so its recurrent state and context are warm, and only the
        /// chunks from the split onward are kept.
        pub fn speech(&self, pcm16k: &[f32]) -> Result<Vec<std::ops::Range<usize>>> {
            if pcm16k.is_empty() {
                return Ok(Vec::new());
            }
            if pcm16k.iter().any(|sample| !sample.is_finite()) {
                return Err(AudioError::Invalid(
                    "VAD input must contain only finite samples".to_string(),
                ));
            }
            let probabilities = self.probabilities(pcm16k)?;
            Ok(speech_segments_from_probs(
                &probabilities,
                VAD_CHUNK_SAMPLES,
                pcm16k.len(),
                &self.settings,
            ))
        }

        fn probabilities(&self, pcm16k: &[f32]) -> Result<Vec<f32>> {
            let total_chunks = pcm16k.len().div_ceil(VAD_CHUNK_SAMPLES);
            let (mut first_session, mut second_session) = self.take_sessions()?;
            let result = if total_chunks <= 1 {
                Self::run_session_range(&mut first_session, pcm16k, 0, 0, total_chunks)
            } else {
                let mid = total_chunks / 2;
                let second_start = mid.saturating_sub(VAD_PREROLL_CHUNKS);
                std::thread::scope(|scope| {
                    let second_handle = scope.spawn(|| {
                        Self::run_session_range(
                            &mut second_session,
                            pcm16k,
                            second_start,
                            mid,
                            total_chunks,
                        )
                    });
                    let first = Self::run_session_range(&mut first_session, pcm16k, 0, 0, mid);
                    let second = second_handle.join().map_err(|_| {
                        AudioError::VadRun("VAD worker thread panicked".to_string())
                    })?;
                    match (first, second) {
                        (Ok(mut head), Ok(tail)) => {
                            head.extend(tail);
                            Ok(head)
                        }
                        (Err(error), _) | (_, Err(error)) => Err(error),
                    }
                })
            };
            if let Ok(mut sessions) = self.sessions.lock() {
                sessions.push(first_session);
                sessions.push(second_session);
                self.available.notify_all();
            }
            result
        }

        fn take_sessions(&self) -> Result<(Session, Session)> {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| AudioError::VadRun("VAD session pool is poisoned".to_string()))?;
            while sessions.len() < VAD_SESSION_COUNT {
                sessions = self
                    .available
                    .wait(sessions)
                    .map_err(|_| AudioError::VadRun("VAD session pool is poisoned".to_string()))?;
            }
            let first = sessions.pop().expect("first VAD session is available");
            let second = sessions.pop().expect("second VAD session is available");
            Ok((first, second))
        }

        fn run_session_range(
            session: &mut Session,
            pcm16k: &[f32],
            start_chunk: usize,
            take_from: usize,
            end_chunk: usize,
        ) -> Result<Vec<f32>> {
            let mut state = vec![0.0_f32; super::STATE_VALUES];
            let mut context = [0.0_f32; VAD_CONTEXT_SAMPLES];
            let mut probabilities = Vec::with_capacity(end_chunk.saturating_sub(take_from));

            for chunk_index in start_chunk..end_chunk {
                let start = chunk_index * VAD_CHUNK_SAMPLES;
                let end = (start + VAD_CHUNK_SAMPLES).min(pcm16k.len());
                let mut input = vec![0.0_f32; VAD_CONTEXT_SAMPLES + VAD_CHUNK_SAMPLES];
                input[..VAD_CONTEXT_SAMPLES].copy_from_slice(&context);
                if end > start {
                    input[VAD_CONTEXT_SAMPLES..VAD_CONTEXT_SAMPLES + (end - start)]
                        .copy_from_slice(&pcm16k[start..end]);
                }

                let input_tensor = Tensor::from_array((
                    [1usize, VAD_CONTEXT_SAMPLES + VAD_CHUNK_SAMPLES],
                    input.clone().into_boxed_slice(),
                ))
                .map_err(|error| AudioError::VadRun(error.to_string()))?;
                let state_tensor =
                    Tensor::from_array(([2usize, 1, 128], state.clone().into_boxed_slice()))
                        .map_err(|error| AudioError::VadRun(error.to_string()))?;
                let sr_tensor = Tensor::from_array(((), vec![i64::from(TARGET_SAMPLE_RATE)]))
                    .map_err(|error| AudioError::VadRun(error.to_string()))?;

                let outputs = session
                    .run(ort::inputs![
                        "input" => input_tensor,
                        "state" => state_tensor,
                        "sr" => sr_tensor,
                    ])
                    .map_err(|error| AudioError::VadRun(error.to_string()))?;
                let (_, output_values) = outputs[0]
                    .try_extract_tensor::<f32>()
                    .map_err(|error| AudioError::VadRun(error.to_string()))?;
                if chunk_index >= take_from {
                    probabilities.push(output_values.first().copied().unwrap_or(0.0));
                }
                let (_, state_values) = outputs[1]
                    .try_extract_tensor::<f32>()
                    .map_err(|error| AudioError::VadRun(error.to_string()))?;
                if state_values.len() != super::STATE_VALUES {
                    return Err(AudioError::VadRun(
                        "the VAD model returned an unexpected state size".to_string(),
                    ));
                }
                state.copy_from_slice(state_values);
                context.copy_from_slice(&input[VAD_CHUNK_SAMPLES..]);
            }
            Ok(probabilities)
        }
    }
}

#[cfg(feature = "vad")]
pub use runtime::SileroVad;
