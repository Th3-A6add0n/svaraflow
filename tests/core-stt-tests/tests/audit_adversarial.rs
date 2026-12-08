//! Adversarial checks added by the T2 M7 fresh-context audit.
//!
//! These tests only use public APIs and fixtures; they do not need a model or
//! audio. They cover requirements that the milestone tests did not exercise:
//! the recorded Plain token-timing default, an auto-detect flag on a later
//! window, a pack that tries to exceed the 30 s window ceiling, foreign
//! scripts other than Devanagari, six-token repeats, and word timestamps from
//! a window that does not start at zero.

#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use core_audio::Result as AudioResult;
use core_stt::{
    guard, transcribe, DecodeOpts, EngineOptions, GuardReason, GuardSettings, LangCode,
    PackCatalog, Segment, SpeechDetector, SttEngine, SttPack, TokenTiming, TranscribeOptions,
    WindowResult,
};

fn token(text: &str, start_ms: u64, end_ms: u64) -> core_stt::Token {
    core_stt::Token {
        text: text.to_string(),
        start_ms,
        end_ms,
        probability: 0.9,
        id: 1,
    }
}

fn segment(text: &str, start_ms: u64, end_ms: u64) -> Segment {
    Segment {
        start_ms,
        end_ms,
        text: text.to_string(),
        no_speech_probability: None,
        tokens: Vec::new(),
    }
}

#[test]
fn the_recorded_default_token_timing_is_plain() {
    // H-032, H-034 and H-038: Plain is the default because DTW measured
    // 13.7 s against 8.4 s for the same 10-minute clip.
    assert_eq!(EngineOptions::default().token_timing, TokenTiming::Plain);
    assert!(EngineOptions::default().flash_attn);
}

#[test]
fn every_foreign_script_in_the_card_flags_a_latin_pack() {
    let settings = GuardSettings::for_script(core_stt::Script::Latin);
    for (script, text) in [
        ("Devanagari", "नमस्ते"),
        ("CJK", "你好"),
        ("Cyrillic", "Привет"),
        ("Hangul", "안녕"),
        ("Arabic", "مرحبا"),
        ("Greek", "Γειά"),
        ("Hebrew", "שלום"),
        ("Thai", "สวัสดี"),
    ] {
        let report = guard(&[segment(text, 0, 900)], true, 1000, &settings);
        assert!(
            report.reasons.contains(&GuardReason::ForeignScript),
            "{script}: {report:?}"
        );
    }
}

#[test]
fn eight_repeated_six_grams_flag_the_window() {
    let text = (0..8).map(|_| "a b c d e f").collect::<Vec<_>>().join(" ");
    let report = guard(
        &[segment(&text, 0, 8000)],
        true,
        8000,
        &GuardSettings::default(),
    );
    assert!(
        report.reasons.contains(&GuardReason::RepeatedNgram),
        "{report:?}"
    );
    assert!(report.max_ngram_repeat >= 8, "{report:?}");
}

#[test]
fn a_pack_catalog_cannot_exceed_the_thirty_second_window_ceiling() {
    let valid = include_str!("../../fixtures/stt/packs.json");
    let too_long = valid.replace("\"maxWindowMs\": 30000", "\"maxWindowMs\": 60000");
    assert!(
        PackCatalog::from_json(&too_long).is_err(),
        "a 60 s pack window violates the card's 30 s ceiling"
    );
}

/// One detector that returns full speech for whatever slice it receives and
/// records the slice lengths, so the parallel split path can be observed.
struct RecordingDetector {
    calls: Mutex<Vec<usize>>,
}

impl SpeechDetector for RecordingDetector {
    fn speech(&self, pcm16k: &[f32]) -> AudioResult<Vec<Range<usize>>> {
        self.calls.lock().expect("calls").push(pcm16k.len());
        Ok(vec![0..pcm16k.len()])
    }
}

/// A clean fake engine with enough words per 30 s window to pass the rate
/// guard.
struct CleanEngine {
    language: Option<LangCode>,
    calls: AtomicUsize,
}

impl CleanEngine {
    fn new(language: Option<&str>) -> Self {
        Self {
            language: language.map(LangCode::new),
            calls: AtomicUsize::new(0),
        }
    }
}

impl SttEngine for CleanEngine {
    fn id(&self) -> &str {
        "clean-fake"
    }

    fn languages(&self) -> &[LangCode] {
        &[]
    }

    fn transcribe_window(
        &self,
        pcm16k: &[f32],
        _opts: &DecodeOpts,
    ) -> core_stt::Result<WindowResult> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let tokens = (0..10)
            .map(|index| token(&format!(" w{index}"), index * 200, index * 200 + 150))
            .collect();
        Ok(WindowResult {
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 1900,
                text: "w0 w1 w2 w3 w4 w5 w6 w7 w8 w9".to_string(),
                no_speech_probability: None,
                tokens,
            }],
            language: self.language.clone(),
            duration_ms: (pcm16k.len() as u64) * 1000 / 16_000,
        })
    }
}

#[test]
fn words_from_a_later_window_use_the_global_timeline() {
    let engine = CleanEngine::new(Some("hinglish"));
    let detector = RecordingDetector {
        calls: Mutex::new(Vec::new()),
    };
    // 3 minutes with a 300 ms pause at 90 s: the pipeline must split the VAD
    // into two calls and add 90 s to the tail's ranges.
    let mut pcm = vec![0.3_f32; 16_000 * 180];
    let pause = 16_000 * 90;
    pcm[pause..pause + 16 * 300].fill(0.0);

    let pack = SttPack::hinglish();
    let result = transcribe(
        &engine,
        &detector,
        &pcm,
        &pack,
        &TranscribeOptions::for_pack(&pack),
        |_| {},
        || false,
    )
    .expect("pipeline");

    let calls = detector.calls.lock().expect("calls").clone();
    let words: Vec<_> = result
        .transcript
        .chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .collect();
    eprintln!(
        "audit: calls {calls:?}, windows {}, chunks {}, words {}, uncertain {}, timings {:?}",
        result.windows,
        result.transcript.chunks.len(),
        words.len(),
        result.uncertain_windows,
        result.timings
    );
    assert_eq!(
        calls.len(),
        2,
        "a 3-minute recording must use the split path"
    );
    assert!(
        calls.iter().all(|length| *length > 16_000 * 80),
        "a split should be near the middle: {calls:?}"
    );
    assert_eq!(result.windows, 6, "180 s at 30 s per window");
    assert!(!words.is_empty());
    for start in [0, 30_000, 60_000, 90_000, 120_000, 150_000] {
        assert!(
            words.iter().any(|word| word.start_ms == start),
            "no word at {start}: {:?}",
            words.iter().map(|word| word.start_ms).collect::<Vec<_>>()
        );
    }
}

/// Two windows, and only the second auto-detects Hindi. The run still needs
/// the hi/ur/en question.
struct ChangingLanguageEngine {
    calls: AtomicUsize,
}

impl SttEngine for ChangingLanguageEngine {
    fn id(&self) -> &str {
        "changing-language"
    }

    fn languages(&self) -> &[LangCode] {
        &[]
    }

    fn transcribe_window(
        &self,
        pcm16k: &[f32],
        _opts: &DecodeOpts,
    ) -> core_stt::Result<WindowResult> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        let language = if call == 0 { "fr" } else { "hi" };
        let tokens = (0..10)
            .map(|index| token(&format!(" w{index}"), index * 200, index * 200 + 150))
            .collect();
        Ok(WindowResult {
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 1900,
                text: "ten clean words here".to_string(),
                no_speech_probability: None,
                tokens,
            }],
            language: Some(LangCode::new(language)),
            duration_ms: (pcm16k.len() as u64) * 1000 / 16_000,
        })
    }
}

#[test]
fn a_later_window_detecting_hindi_sets_the_language_question() {
    let engine = ChangingLanguageEngine {
        calls: AtomicUsize::new(0),
    };
    let detector = RecordingDetector {
        calls: Mutex::new(Vec::new()),
    };
    let pcm = vec![0.3_f32; 16_000 * 4];
    let mut pack = SttPack::global(None);
    pack.max_window_ms = 2_000;
    let result = transcribe(
        &engine,
        &detector,
        &pcm,
        &pack,
        &TranscribeOptions::for_pack(&pack),
        |_| {},
        || false,
    )
    .expect("pipeline");
    assert_eq!(result.windows, 2);
    assert!(
        result.language_question,
        "the second window detected hi; detected {:?}",
        result.detected_language.as_ref().map(LangCode::as_str)
    );
}
