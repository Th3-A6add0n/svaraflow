//! Guard regression fixtures, the re-decode ladder and the benchmark-run
//! fixtures reused from `tests/fixtures/bench/`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;

use core_stt::{
    decode_with_guard, guard, DecodeOpts, GuardAction, GuardReason, GuardSettings, LangCode,
    Script, Segment, SttEngine, SttError, WindowResult,
};
use serde::Deserialize;

fn segment(text: &str, start_ms: u64, end_ms: u64) -> Segment {
    Segment {
        start_ms,
        end_ms,
        text: text.to_string(),
        no_speech_probability: None,
        tokens: Vec::new(),
    }
}

fn settings() -> GuardSettings {
    GuardSettings::default()
}

#[test]
fn eight_repeated_bigrams_flag_the_window() {
    let segments = vec![segment("ha ha ha ha ha ha ha ha", 0, 800)];
    let report = guard(&segments, true, 800, &settings());
    assert!(report.flagged);
    assert!(report.reasons.contains(&GuardReason::RepeatedNgram));
    assert!(report.max_ngram_repeat >= 8);
}

#[test]
fn seven_repeats_are_clean() {
    let segments = vec![segment("ha ha ha ha ha ha ha", 0, 700)];
    let report = guard(&segments, true, 2000, &settings());
    assert!(!report.flagged, "unexpected reasons: {:?}", report.reasons);
}

#[test]
fn three_identical_segments_in_the_recent_window_flag() {
    let segments = vec![
        segment("this is a repeated sentence", 0, 500),
        segment("something else", 600, 900),
        segment("this is a repeated sentence", 1000, 1500),
        segment("this is a repeated sentence", 1600, 2100),
    ];
    let report = guard(&segments, true, 2100, &settings());
    assert!(report.reasons.contains(&GuardReason::RepeatedSegment));
}

#[test]
fn identical_segments_outside_the_recent_window_do_not_flag() {
    let mut segments = vec![
        segment("this is a repeated sentence", 0, 500),
        segment("different", 600, 900),
        segment("also different", 1000, 1400),
        segment("more words here", 1500, 1900),
    ];
    for index in 0..12 {
        segments.push(segment(
            &format!("filler number {index}"),
            2000 + index * 500,
            2400 + index * 500,
        ));
    }
    segments.push(segment("this is a repeated sentence", 9000, 9500));
    segments.push(segment("this is a repeated sentence", 9600, 10_100));
    let report = guard(&segments, true, 10_100, &settings());
    assert!(!report.reasons.contains(&GuardReason::RepeatedSegment));
}

#[test]
fn three_segments_in_one_second_flag() {
    let segments = vec![
        segment("alpha", 1000, 1100),
        segment("beta", 1050, 1150),
        segment("gamma", 1100, 1200),
    ];
    let report = guard(&segments, true, 3000, &settings());
    assert!(report.reasons.contains(&GuardReason::SameSecondSegments));
}

#[test]
fn devanagari_in_a_latin_window_is_foreign() {
    let segments = vec![segment("नमस्ते दुनिया", 0, 1800)];
    let report = guard(&segments, true, 2000, &settings());
    assert!(report.reasons.contains(&GuardReason::ForeignScript));
    let any = guard(
        &segments,
        true,
        2000,
        &GuardSettings::for_script(Script::Any),
    );
    assert!(!any.reasons.contains(&GuardReason::ForeignScript));
}

#[test]
fn empty_or_punctuation_only_with_speech_flags() {
    let segments = vec![segment("", 0, 400), segment(" ... ", 500, 900)];
    let report = guard(&segments, true, 1000, &settings());
    assert!(report.reasons.contains(&GuardReason::EmptyWithSpeech));
    let no_vad = guard(&segments, false, 1000, &settings());
    assert!(!no_vad.flagged);
}

#[test]
fn implausible_word_rates_flag() {
    let fast = vec![segment(
        "one two three four five six seven eight nine ten",
        0,
        200,
    )];
    let report = guard(&fast, true, 200, &settings());
    assert!(report.reasons.contains(&GuardReason::ImplausibleWordRate));

    let slow = vec![segment("hello", 0, 500)];
    let report = guard(&slow, true, 10_000, &settings());
    assert!(report.reasons.contains(&GuardReason::ImplausibleWordRate));
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    vad_found_speech: bool,
    duration_ms: u64,
    script: Script,
    segments: Vec<Segment>,
}

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/guard")
}

#[test]
fn every_text_fixture_has_the_expected_result() {
    let cases = [
        ("clean.json", false),
        ("within_loop.json", true),
        ("cross_loop.json", true),
        ("foreign.json", true),
        ("empty.json", true),
        ("same_second.json", true),
        ("fast.json", true),
        ("slow.json", true),
    ];
    for (name, expected) in cases {
        let text = std::fs::read_to_string(fixture_dir().join(name)).expect("read fixture");
        let fixture: Fixture = serde_json::from_str(&text).expect("parse fixture");
        let options = GuardSettings::for_script(fixture.script);
        let report = guard(
            &fixture.segments,
            fixture.vad_found_speech,
            fixture.duration_ms,
            &options,
        );
        assert_eq!(report.flagged, expected, "fixture {name}: {report:?}");
    }
}

#[derive(Deserialize)]
struct BenchItem {
    text: String,
    tokens: Vec<BenchToken>,
}

#[derive(Deserialize)]
struct BenchToken {
    offsets: BenchOffsets,
}

#[derive(Deserialize)]
struct BenchOffsets {
    from: u64,
    to: u64,
}

#[derive(Deserialize)]
struct BenchRun {
    transcription: Vec<BenchItem>,
}

fn bench_run(name: &str) -> Vec<Segment> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/bench/runs")
        .join(name);
    let text = std::fs::read_to_string(path).expect("read bench fixture");
    let run: BenchRun = serde_json::from_str(&text).expect("parse bench fixture");
    run.transcription
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let start = item
                .tokens
                .first()
                .map(|token| token.offsets.from)
                .unwrap_or(index as u64 * 1000);
            let end = item
                .tokens
                .last()
                .map(|token| token.offsets.to)
                .unwrap_or(start + 800);
            segment(&item.text, start, end.max(start + 1))
        })
        .collect()
}

#[test]
fn bench_run_fixtures_are_classified_correctly() {
    for (name, expected) in [
        ("normal.json", false),
        ("within_loop.json", true),
        ("cross_loop.json", true),
        ("empty.json", true),
        ("foreign.json", true),
    ] {
        let segments = bench_run(name);
        let report = guard(&segments, true, 4000, &settings());
        assert_eq!(report.flagged, expected, "bench fixture {name}: {report:?}");
    }
}

struct MockEngine {
    results: Mutex<VecDeque<WindowResult>>,
    calls: Mutex<Vec<DecodeOpts>>,
}

impl MockEngine {
    fn new(results: Vec<WindowResult>) -> Self {
        Self {
            results: Mutex::new(results.into()),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<DecodeOpts> {
        self.calls.lock().expect("calls").clone()
    }
}

impl SttEngine for MockEngine {
    fn id(&self) -> &str {
        "mock"
    }

    fn languages(&self) -> &[LangCode] {
        &[]
    }

    fn transcribe_window(
        &self,
        _pcm16k: &[f32],
        opts: &DecodeOpts,
    ) -> core_stt::Result<WindowResult> {
        self.calls.lock().expect("calls").push(opts.clone());
        self.results
            .lock()
            .expect("results")
            .pop_front()
            .ok_or_else(|| SttError::Decode("mock results exhausted".to_string()))
    }
}

fn window(text: &str) -> WindowResult {
    WindowResult {
        segments: vec![segment(text, 0, 800)],
        language: None,
        duration_ms: 1000,
    }
}

#[test]
fn a_clean_window_does_not_retry() {
    let engine = MockEngine::new(vec![window("Hello world.")]);
    let pcm = vec![0.0f32; 32_000];
    let guarded = decode_with_guard(
        &engine,
        &pcm,
        &DecodeOpts::default(),
        &settings(),
        true,
        None,
        0,
        &|| false,
    )
    .expect("decode");
    assert!(!guarded.uncertain);
    assert_eq!(guarded.events.len(), 1);
    assert_eq!(guarded.events[0].action, GuardAction::Initial);
    assert_eq!(engine.calls().len(), 1);
}

#[test]
fn the_ladder_retries_without_context_then_with_beam() {
    let bad = window("ha ha ha ha ha ha ha ha");
    let engine = MockEngine::new(vec![bad.clone(), bad, window("Hello world.")]);
    let pcm = vec![0.0f32; 32_000];
    let guarded = decode_with_guard(
        &engine,
        &pcm,
        &DecodeOpts::default(),
        &settings(),
        true,
        None,
        0,
        &|| false,
    )
    .expect("decode");
    assert!(!guarded.uncertain);
    let actions: Vec<GuardAction> = guarded.events.iter().map(|event| event.action).collect();
    assert_eq!(
        actions,
        vec![
            GuardAction::Initial,
            GuardAction::RetryNoContext,
            GuardAction::RetryBeam
        ]
    );
    let calls = engine.calls();
    assert!(calls[1].no_context);
    assert_eq!(calls[1].beam_size, 1);
    assert_eq!(calls[2].beam_size, 5);
}

#[test]
fn the_ladder_skips_the_no_context_rung_when_the_base_decode_has_none() {
    let bad = window("ha ha ha ha ha ha ha ha");
    let engine = MockEngine::new(vec![bad, window("Hello world.")]);
    let pcm = vec![0.0f32; 32_000];
    let base = DecodeOpts {
        no_context: true,
        ..DecodeOpts::default()
    };
    let guarded = decode_with_guard(&engine, &pcm, &base, &settings(), true, None, 0, &|| false)
        .expect("decode");
    assert!(!guarded.uncertain);
    let actions: Vec<GuardAction> = guarded.events.iter().map(|event| event.action).collect();
    assert_eq!(actions, vec![GuardAction::Initial, GuardAction::RetryBeam]);
    let calls = engine.calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[1].no_context);
    assert_eq!(calls[1].beam_size, 5);
}

#[test]
fn the_ladder_uses_the_alternate_language_before_giving_up() {
    let bad = window("ha ha ha ha ha ha ha ha");
    let engine = MockEngine::new(vec![bad.clone(), bad.clone(), bad, window("Hello world.")]);
    let pcm = vec![0.0f32; 32_000];
    let alternate = LangCode::new("hi");
    let guarded = decode_with_guard(
        &engine,
        &pcm,
        &DecodeOpts::default(),
        &settings(),
        true,
        Some(&alternate),
        0,
        &|| false,
    )
    .expect("decode");
    assert!(!guarded.uncertain);
    assert_eq!(guarded.events.len(), 4);
    assert_eq!(
        guarded.events[3].action,
        GuardAction::RetryAlternateLanguage
    );
    let calls = engine.calls();
    assert_eq!(calls[3].language, Some(alternate));
    assert!(calls[3].no_context);
}

#[test]
fn every_failed_retry_marks_the_window_uncertain() {
    let bad = window("ha ha ha ha ha ha ha ha");
    let engine = MockEngine::new(vec![bad.clone(), bad.clone(), bad]);
    let pcm = vec![0.0f32; 32_000];
    let guarded = decode_with_guard(
        &engine,
        &pcm,
        &DecodeOpts::default(),
        &settings(),
        true,
        None,
        0,
        &|| false,
    )
    .expect("decode");
    assert!(guarded.uncertain);
    assert!(guarded.result.segments.is_empty());
    assert_eq!(guarded.events.len(), 4);
    assert_eq!(
        guarded.events.last().unwrap().action,
        GuardAction::Uncertain
    );
}

#[test]
fn cancellation_is_checked_inside_the_retry_ladder() {
    let bad = window("ha ha ha ha ha ha ha ha");
    let engine = MockEngine::new(vec![bad, window("Hello world.")]);
    let pcm = vec![0.0f32; 32_000];
    let error = decode_with_guard(
        &engine,
        &pcm,
        &DecodeOpts::default(),
        &settings(),
        true,
        None,
        0,
        &|| !engine.calls().is_empty(),
    )
    .expect_err("cancelled");
    assert!(matches!(error, core_stt::SttError::Cancelled), "{error}");
    assert_eq!(engine.calls().len(), 1);
}
