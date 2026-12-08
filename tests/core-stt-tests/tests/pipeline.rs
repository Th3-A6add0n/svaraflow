//! The transcription pipeline: stages, progress, ETA, cancellation, the guard
//! ladder, word timing, caption flow and the pack catalog.

#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use core_audio::Result as AudioResult;
use core_stt::{
    spawn_transcribe, transcribe, DecodeOpts, LangCode, PackCatalog, PipelineResult,
    SpeechDetector, SttEngine, SttError, SttPack, TranscribeOptions, TranscribeProgress,
    TranscribeStage, WindowResult,
};

/// A detector with fixed speech ranges.
struct FixedDetector {
    ranges: Vec<Range<usize>>,
}

impl SpeechDetector for FixedDetector {
    fn speech(&self, _pcm16k: &[f32]) -> AudioResult<Vec<Range<usize>>> {
        Ok(self.ranges.clone())
    }
}

/// A detector that fails, to check the error mapping.
struct FailingDetector;

impl SpeechDetector for FailingDetector {
    fn speech(&self, _pcm16k: &[f32]) -> AudioResult<Vec<Range<usize>>> {
        Err(core_audio::AudioError::Invalid(
            "detector failed".to_string(),
        ))
    }
}

/// An engine that returns a fixed shape and counts calls.
struct FakeEngine {
    language: Option<LangCode>,
    words_per_segment: usize,
    segments: usize,
    same_text: bool,
    calls: AtomicUsize,
    seen_no_context: Mutex<Vec<bool>>,
}

impl FakeEngine {
    fn new(language: Option<&str>) -> Self {
        Self {
            language: language.map(LangCode::new),
            words_per_segment: 3,
            segments: 1,
            same_text: false,
            calls: AtomicUsize::new(0),
            seen_no_context: Mutex::new(Vec::new()),
        }
    }

    fn repeating() -> Self {
        Self {
            words_per_segment: 3,
            segments: 3,
            same_text: true,
            ..Self::new(Some("hinglish"))
        }
    }
}

impl SttEngine for FakeEngine {
    fn id(&self) -> &str {
        "fake"
    }

    fn languages(&self) -> &[LangCode] {
        static LANGUAGES: [LangCode; 0] = [];
        &LANGUAGES
    }

    fn transcribe_window(
        &self,
        pcm16k: &[f32],
        opts: &DecodeOpts,
    ) -> core_stt::Result<WindowResult> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen_no_context
            .lock()
            .expect("lock")
            .push(opts.no_context);
        let duration_ms = (pcm16k.len() as u64).saturating_mul(1000) / 16_000;
        let tokens = (0..self.words_per_segment)
            .map(|index| core_stt::Token {
                text: format!(" w{index}"),
                start_ms: index as u64 * 200,
                end_ms: index as u64 * 200 + 150,
                probability: 0.9,
                id: 1,
            })
            .collect::<Vec<_>>();
        let segments = (0..self.segments)
            .map(|index| core_stt::Segment {
                start_ms: index as u64 * 100,
                end_ms: index as u64 * 100 + 800,
                text: if self.same_text {
                    "ha ha ha".to_string()
                } else {
                    format!("segment {index}")
                },
                no_speech_probability: None,
                tokens: tokens.clone(),
            })
            .collect();
        Ok(WindowResult {
            segments,
            language: self.language.clone(),
            duration_ms,
        })
    }
}

fn audio(seconds: usize) -> Vec<f32> {
    vec![0.1; 16_000 * seconds]
}

fn pack() -> SttPack {
    let mut pack = SttPack::hinglish();
    pack.max_window_ms = 2_000;
    pack
}

fn run(
    engine: &dyn SttEngine,
    detector: &dyn SpeechDetector,
    pack: &SttPack,
    pcm: &[f32],
    cancel: bool,
) -> (core_stt::Result<PipelineResult>, Vec<TranscribeProgress>) {
    let mut events = Vec::new();
    let result = transcribe(
        engine,
        detector,
        pcm,
        pack,
        &TranscribeOptions::for_pack(pack),
        |progress| events.push(progress),
        || cancel,
    );
    (result, events)
}

#[test]
fn a_short_run_produces_a_valid_transcript_and_progress() {
    let engine = FakeEngine::new(Some("hinglish"));
    let detector = FixedDetector {
        ranges: vec![0..16_000 * 6],
    };
    let (result, events) = run(&engine, &detector, &pack(), &audio(6), false);
    let result = result.expect("pipeline");

    assert_eq!(result.windows, 3);
    assert_eq!(result.uncertain_windows, 0);
    assert_eq!(engine.calls.load(Ordering::SeqCst), 3);
    assert!(!result.transcript.chunks.is_empty());
    assert!(engine
        .seen_no_context
        .lock()
        .expect("lock")
        .iter()
        .all(|value| *value));
    assert_eq!(result.transcript.pack, "hinglish");
    assert_eq!(result.transcript.language, "hinglish");
    assert!(result
        .detected_language
        .as_ref()
        .is_some_and(|code| code.as_str() == "hinglish"));
    result.transcript.validate().expect("valid transcript");

    assert_eq!(
        events.first().map(|event| event.stage),
        Some(TranscribeStage::Analyzing)
    );
    assert_eq!(
        events.last().map(|event| event.stage),
        Some(TranscribeStage::Done)
    );
    assert!(events
        .iter()
        .any(|event| event.stage == TranscribeStage::Decoding));
    assert!(events
        .iter()
        .any(|event| event.stage == TranscribeStage::Flowing));
    assert!(events.iter().all(|event| event.percent <= 100));
    assert!(events
        .windows(2)
        .all(|pair| pair[0].percent <= pair[1].percent));
    let decoding = events
        .iter()
        .filter(|event| event.stage == TranscribeStage::Decoding)
        .collect::<Vec<_>>();
    assert!(decoding.iter().any(|event| event.eta_ms.is_some()));
    assert_eq!(decoding.last().map(|event| event.done_windows), Some(3));
    assert_eq!(result.transcript.guard_events.len(), 3);
    assert!(result
        .transcript
        .guard_events
        .iter()
        .all(|event| event.action == "initial"));
}

#[test]
fn cancellation_lands_between_windows() {
    let engine = FakeEngine::new(Some("hinglish"));
    let detector = FixedDetector {
        ranges: vec![0..16_000 * 6],
    };
    let (result, events) = run(&engine, &detector, &pack(), &audio(6), true);
    assert!(matches!(result, Err(SttError::Cancelled)));
    assert!(events
        .iter()
        .all(|event| event.stage != TranscribeStage::Done));
}

#[test]
fn auto_detect_sets_the_language_question_for_hi_ur_en() {
    for (detected, expected) in [("hi", true), ("ur", true), ("en", true), ("fr", false)] {
        let engine = FakeEngine::new(Some(detected));
        let detector = FixedDetector {
            ranges: vec![0..16_000 * 2],
        };
        let global = SttPack::global(None);
        let (result, _) = run(&engine, &detector, &global, &audio(2), false);
        let result = result.expect("pipeline");
        assert_eq!(
            result.detected_language.as_ref().map(LangCode::as_str),
            Some(detected)
        );
        assert_eq!(result.language_question, expected, "detected {detected}");
        assert_eq!(result.transcript.language, detected);
    }
}

#[test]
fn a_fixed_language_never_asks_the_language_question() {
    let engine = FakeEngine::new(Some("hi"));
    let detector = FixedDetector {
        ranges: vec![0..16_000 * 2],
    };
    let (result, _) = run(&engine, &detector, &pack(), &audio(2), false);
    assert!(!result.expect("pipeline").language_question);
}

#[test]
fn an_uncertain_window_is_emptied_and_counted() {
    let engine = FakeEngine::repeating();
    let detector = FixedDetector {
        ranges: vec![0..16_000 * 2],
    };
    let (result, _) = run(&engine, &detector, &pack(), &audio(2), false);
    let result = result.expect("pipeline");
    assert_eq!(result.windows, 1);
    assert_eq!(result.uncertain_windows, 1);
    assert_eq!(engine.calls.load(Ordering::SeqCst), 3);
    assert!(result.transcript.chunks.is_empty());
    let actions = result
        .transcript
        .guard_events
        .iter()
        .map(|event| event.action.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        actions,
        [
            "initial",
            "retry_beam",
            "retry_alternate_language",
            "uncertain"
        ]
    );
}

#[test]
fn empty_audio_finishes_without_calling_the_engine() {
    let engine = FakeEngine::new(Some("hinglish"));
    let detector = FixedDetector {
        ranges: vec![0..16_000],
    };
    let (result, events) = run(&engine, &detector, &pack(), &[], false);
    let result = result.expect("pipeline");
    assert_eq!(result.windows, 0);
    assert!(result.transcript.chunks.is_empty());
    assert_eq!(engine.calls.load(Ordering::SeqCst), 0);
    assert_eq!(events.last().map(|event| event.percent), Some(100));
}

#[test]
fn a_detector_error_becomes_a_speech_analysis_error() {
    let engine = FakeEngine::new(Some("hinglish"));
    let (result, _) = run(&engine, &FailingDetector, &pack(), &audio(1), false);
    assert!(matches!(result, Err(SttError::Audio(_))));
}

#[test]
fn the_worker_thread_runs_the_same_pipeline() {
    let engine: Arc<dyn SttEngine> = Arc::new(FakeEngine::new(Some("hinglish")));
    let detector: Arc<dyn SpeechDetector> = Arc::new(FixedDetector {
        ranges: vec![0..16_000 * 2],
    });
    let pack = pack();
    let options = TranscribeOptions::for_pack(&pack);
    let handle = spawn_transcribe(
        engine,
        detector,
        audio(2),
        pack,
        options,
        Arc::new(|_| {}),
        Arc::new(|| false),
    );
    let result = handle.join().expect("worker").expect("pipeline");
    assert_eq!(result.windows, 1);
    assert!(!result.transcript.chunks.is_empty());
}

#[test]
fn the_pack_catalog_loads_the_two_packs() {
    let text = include_str!("../../fixtures/stt/packs.json");
    let catalog = PackCatalog::from_json(text).expect("catalog");
    assert_eq!(catalog.packs.len(), 2);
    let hinglish = &catalog.packs[0];
    assert_eq!(hinglish.id, "hinglish");
    assert_eq!(
        hinglish.language.as_ref().map(LangCode::as_str),
        Some("hinglish")
    );
    assert_eq!(
        hinglish.alternate_language.as_ref().map(LangCode::as_str),
        Some("hi")
    );
    assert_eq!(hinglish.max_window_ms, 30_000);
    assert_eq!(hinglish.guard.script, core_stt::Script::Latin);
    let global = &catalog.packs[1];
    assert_eq!(global.id, "global");
    assert!(global.language.is_none());
    assert_eq!(global.guard.script, core_stt::Script::Any);
    assert_eq!(global.guard.max_words_per_second, 12.0);
    assert_eq!(SttPack::hinglish(), *hinglish);
    assert_eq!(
        catalog
            .packs
            .iter()
            .filter(|pack| pack.id == "global")
            .count(),
        1
    );
}

#[test]
fn the_pack_catalog_rejects_bad_catalogs() {
    let valid = include_str!("../../fixtures/stt/packs.json");
    let schema_two = valid.replace("\"schemaVersion\": 1", "\"schemaVersion\": 2");
    assert!(PackCatalog::from_json(&schema_two).is_err());
    let empty = valid.replace("\"packs\": [", "\"packs\": [], \"ignored\": [");
    assert!(PackCatalog::from_json(&empty).is_err());
    let duplicate = valid.replace("\"id\": \"global\"", "\"id\": \"hinglish\"");
    assert!(PackCatalog::from_json(&duplicate).is_err());
    let zero_window = valid.replace("\"maxWindowMs\": 30000", "\"maxWindowMs\": 0");
    assert!(PackCatalog::from_json(&zero_window).is_err());
    let no_model = valid.replace(
        "\"modelFile\": \"ggml-hinglish-apex-q8_0.bin\"",
        "\"modelFile\": \"\"",
    );
    assert!(PackCatalog::from_json(&no_model).is_err());
}
