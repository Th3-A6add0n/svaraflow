//! End-to-end transcription: VAD, window packing, decode, guard, word timing
//! and the caption flow.

use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use core_audio::{SileroVad, VadSettings};
use core_captions::{
    flow, BreakRules, Chunk, FlowSettings, GuardEvent as CaptionGuardEvent, Transcript,
    TranscriptSource,
};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SttError};
use crate::guard::{decode_with_guard, GuardAction, GuardedWindow};
use crate::pack::SttPack;
use crate::packing::pack_windows;
use crate::types::{DecodeOpts, LangCode, SttEngine};
use crate::word_timing::words_from_result;

/// A speech detector used by the pipeline.
pub trait SpeechDetector: Send + Sync {
    /// Return speech sample ranges for 16 kHz mono audio.
    fn speech(&self, pcm16k: &[f32]) -> core_audio::Result<Vec<Range<usize>>>;
}

impl SpeechDetector for SileroVad {
    fn speech(&self, pcm16k: &[f32]) -> core_audio::Result<Vec<Range<usize>>> {
        SileroVad::speech(self, pcm16k)
    }
}

/// Stage reported through the progress callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscribeStage {
    /// VAD and window packing.
    Analyzing,
    /// Whisper decode of the packed windows.
    Decoding,
    /// Caption flow and transcript assembly.
    Flowing,
    /// The transcript is ready.
    Done,
}

/// Progress for one transcription run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeProgress {
    /// Current stage.
    pub stage: TranscribeStage,
    /// Completed percentage from 0 to 100.
    pub percent: u8,
    /// Windows decoded so far.
    pub done_windows: usize,
    /// Windows planned by the packer.
    pub total_windows: usize,
    /// Estimated remaining time, absent until the first window finishes.
    pub eta_ms: Option<u64>,
}

/// User-facing settings for one transcription.
#[derive(Clone, Debug, PartialEq)]
pub struct TranscribeOptions {
    /// Engine options; the pack's language and guard take precedence.
    pub decode: DecodeOpts,
    /// VAD settings.
    pub vad: VadSettings,
    /// Caption flow settings.
    pub flow: FlowSettings,
    /// Break rules for the pack's language.
    pub break_rules: BreakRules,
    /// Transcript id.
    pub transcript_id: String,
    /// Transcript display name.
    pub transcript_name: String,
    /// ISO-8601 creation time supplied by the caller.
    pub created_at: String,
}

impl TranscribeOptions {
    /// Defaults for a pack with an empty break-rule list.
    pub fn for_pack(pack: &SttPack) -> Self {
        let language = pack
            .language
            .as_ref()
            .map(LangCode::as_str)
            .unwrap_or("auto")
            .to_string();
        Self {
            decode: pack
                .language
                .clone()
                .map(DecodeOpts::for_language)
                .unwrap_or_default(),
            vad: VadSettings::default(),
            flow: FlowSettings::default(),
            break_rules: BreakRules::empty(language),
            transcript_id: format!("{}-transcript", pack.id),
            transcript_name: format!("{} transcript", pack.id),
            created_at: String::new(),
        }
    }
}

/// Wall-clock breakdown of one run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineTimings {
    /// VAD and window packing.
    pub analyze_ms: u64,
    /// Every decode call, including guard retries.
    pub decode_ms: u64,
    /// Caption flow and transcript validation.
    pub flow_ms: u64,
}

/// What the pipeline produced.
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineResult {
    /// The transcript, already validated.
    pub transcript: Transcript,
    /// Language detected by Whisper when the pack asked for auto-detect.
    pub detected_language: Option<LangCode>,
    /// True when auto-detect returned Hindi, Urdu or English, so the UI should
    /// ask which of Hinglish, Hindi, Urdu or English the user wants.
    pub language_question: bool,
    /// Number of windows that stayed uncertain after the ladder (empty text).
    pub uncertain_windows: usize,
    /// Number of packed windows.
    pub windows: usize,
    /// Wall-clock breakdown of the run.
    pub timings: PipelineTimings,
}

/// Transcribe 16 kHz mono audio with one pack.
///
/// `progress` is called at every stage and after every window; `cancel` is
/// checked between windows, so cancellation lands within one window. The
/// transcript is validated before it is returned.
pub fn transcribe<P, C>(
    engine: &dyn SttEngine,
    detector: &dyn SpeechDetector,
    pcm16k: &[f32],
    pack: &SttPack,
    options: &TranscribeOptions,
    mut progress: P,
    cancel: C,
) -> Result<PipelineResult>
where
    P: FnMut(TranscribeProgress),
    C: Fn() -> bool,
{
    let started = Instant::now();
    progress(TranscribeProgress {
        stage: TranscribeStage::Analyzing,
        percent: 5,
        done_windows: 0,
        total_windows: 0,
        eta_ms: None,
    });
    if pcm16k.is_empty() {
        let transcript = Transcript::new(
            options.transcript_id.clone(),
            options.transcript_name.clone(),
            TranscriptSource::Generated,
            pack.language
                .as_ref()
                .map(LangCode::as_str)
                .unwrap_or("auto"),
            pack.id.clone(),
            options.created_at.clone(),
            Vec::new(),
        );
        progress(TranscribeProgress {
            stage: TranscribeStage::Done,
            percent: 100,
            done_windows: 0,
            total_windows: 0,
            eta_ms: None,
        });
        return Ok(PipelineResult {
            transcript,
            detected_language: None,
            language_question: false,
            uncertain_windows: 0,
            windows: 0,
            timings: PipelineTimings::default(),
        });
    }

    let analyze_started = Instant::now();
    let speech = speech_ranges(detector, pcm16k)?;
    let max_window_samples = usize::try_from(pack.max_window_ms)
        .unwrap_or(30_000)
        .saturating_mul(16);
    let windows = pack_windows(pcm16k, &speech, max_window_samples);
    let total_windows = windows.len();
    let analyze_ms = analyze_started.elapsed().as_millis() as u64;

    let decode_started = Instant::now();
    let mut decode_options = options.decode.clone();
    decode_options.language = pack.language.clone();
    // Packed windows are independent: text context from an unrelated window
    // caused loops in 8 of 21 windows on the 10-minute Hinglish clip, and
    // every one of those was fixed by the ladder's no-context retry. Starting
    // without context keeps the same text and removes the extra decode.
    decode_options.no_context = true;
    let mut words = Vec::new();
    let mut guard_events = Vec::new();
    let mut detected_language = None;
    let mut language_question_seen = false;
    let mut uncertain_windows = 0;

    for (index, window) in windows.iter().enumerate() {
        if cancel() {
            return Err(SttError::Cancelled);
        }
        let start_ms = (window.start as u64) / 16;
        let window_ms = ((window.end - window.start) as u64) / 16;
        progress(TranscribeProgress {
            stage: TranscribeStage::Decoding,
            percent: percent(10 + (70 * index / total_windows.max(1))),
            done_windows: index,
            total_windows,
            eta_ms: eta(started.elapsed().as_millis() as u64, index, total_windows),
        });
        let guarded: GuardedWindow = decode_with_guard(
            engine,
            &pcm16k[window.clone()],
            &decode_options,
            &pack.guard,
            true,
            pack.alternate_language.as_ref(),
            start_ms,
            &|| cancel(),
        )?;
        guard_events.extend(guarded.events.iter().map(|event| CaptionGuardEvent {
            window_start_ms: event.window_start_ms,
            action: event.action.as_str().to_string(),
        }));
        if guarded.uncertain {
            uncertain_windows += 1;
        }
        if let Some(code) = guarded.result.language.as_ref() {
            if matches!(
                code.as_str().to_ascii_lowercase().as_str(),
                "hi" | "ur" | "en"
            ) {
                language_question_seen = true;
            }
            if detected_language.is_none() {
                detected_language = Some(code.clone());
            }
        }
        words.extend(words_from_result(&guarded.result, start_ms, window_ms));
        progress(TranscribeProgress {
            stage: TranscribeStage::Decoding,
            percent: percent(10 + (70 * (index + 1) / total_windows.max(1))),
            done_windows: index + 1,
            total_windows,
            eta_ms: eta(
                started.elapsed().as_millis() as u64,
                index + 1,
                total_windows,
            ),
        });
    }

    let decode_ms = decode_started.elapsed().as_millis() as u64;

    if cancel() {
        return Err(SttError::Cancelled);
    }
    let flow_started = Instant::now();
    progress(TranscribeProgress {
        stage: TranscribeStage::Flowing,
        percent: 85,
        done_windows: total_windows,
        total_windows,
        eta_ms: Some(0),
    });
    let language = pack
        .language
        .as_ref()
        .map(LangCode::as_str)
        .or_else(|| detected_language.as_ref().map(LangCode::as_str))
        .unwrap_or("auto")
        .to_string();
    let chunks = if words.is_empty() {
        Vec::new()
    } else {
        let source = Chunk::new("speech", words);
        flow(
            std::slice::from_ref(&source),
            &language,
            &options.flow,
            &options.break_rules,
        )
        .map_err(|error| SttError::Captions(error.to_string()))?
        .chunks
    };
    let mut transcript = Transcript::new(
        options.transcript_id.clone(),
        options.transcript_name.clone(),
        TranscriptSource::Generated,
        language,
        pack.id.clone(),
        options.created_at.clone(),
        chunks,
    );
    transcript.guard_events = guard_events;
    transcript
        .validate()
        .map_err(|error| SttError::Captions(error.to_string()))?;

    let language_question = pack.language.is_none() && language_question_seen;
    progress(TranscribeProgress {
        stage: TranscribeStage::Done,
        percent: 100,
        done_windows: total_windows,
        total_windows,
        eta_ms: Some(0),
    });
    Ok(PipelineResult {
        transcript,
        detected_language,
        language_question,
        uncertain_windows,
        windows: total_windows,
        timings: PipelineTimings {
            analyze_ms,
            decode_ms,
            flow_ms: flow_started.elapsed().as_millis() as u64,
        },
    })
}

/// Run [`transcribe`] on a worker thread.
#[allow(clippy::too_many_arguments)]
pub fn spawn_transcribe(
    engine: Arc<dyn SttEngine>,
    detector: Arc<dyn SpeechDetector>,
    pcm16k: Vec<f32>,
    pack: SttPack,
    options: TranscribeOptions,
    progress: Arc<dyn Fn(TranscribeProgress) + Send + Sync>,
    cancel: Arc<dyn Fn() -> bool + Send + Sync>,
) -> std::thread::JoinHandle<Result<PipelineResult>> {
    std::thread::spawn(move || {
        let callback = progress;
        transcribe(
            &*engine,
            &*detector,
            &pcm16k,
            &pack,
            &options,
            move |event| callback(event),
            &*cancel,
        )
    })
}

fn percent(value: usize) -> u8 {
    u8::try_from(value.min(100)).unwrap_or(100)
}

/// Recordings at least this long may split their VAD work in two.
const PARALLEL_VAD_MIN_SAMPLES: usize = 16_000 * 180;

/// Analyse speech, splitting long recordings at a quiet pause so two VAD
/// sessions can run in parallel. Both halves are merged back onto the full
/// timeline; `pack_windows` then sees exactly one speech range list.
fn speech_ranges(detector: &dyn SpeechDetector, pcm16k: &[f32]) -> Result<Vec<Range<usize>>> {
    let split = (pcm16k.len() >= PARALLEL_VAD_MIN_SAMPLES)
        .then(|| core_audio::quiet_split(pcm16k, core_audio::TARGET_SAMPLE_RATE))
        .flatten();
    let Some(split) = split else {
        return detector
            .speech(pcm16k)
            .map_err(|error| SttError::Audio(error.to_string()));
    };
    let (head, tail) = std::thread::scope(|scope| {
        let tail = scope.spawn(|| detector.speech(&pcm16k[split..]));
        let head = detector.speech(&pcm16k[..split]);
        (head, tail.join().expect("VAD worker panicked"))
    });
    let mut speech = head.map_err(|error| SttError::Audio(error.to_string()))?;
    let tail = tail.map_err(|error| SttError::Audio(error.to_string()))?;
    speech.extend(
        tail.into_iter()
            .map(|range| (range.start + split)..(range.end + split)),
    );
    Ok(speech)
}

fn eta(elapsed_ms: u64, done: usize, total: usize) -> Option<u64> {
    if done == 0 || done >= total {
        return None;
    }
    let remaining = u64::try_from(total - done).unwrap_or(u64::MAX);
    Some(elapsed_ms.saturating_mul(remaining) / u64::try_from(done).unwrap_or(1))
}

/// Map the typed guard action back to a string for API payloads.
pub fn guard_action_name(action: GuardAction) -> &'static str {
    action.as_str()
}
