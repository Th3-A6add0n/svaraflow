//! Silero VAD tests: pure probability smoothing and settings validation.

use core_audio::{speech_segments_from_probs, SileroVad, VadSettings};

const CHUNK: usize = 512;

fn settings() -> VadSettings {
    VadSettings {
        threshold: 0.5,
        negative_threshold: 0.35,
        min_speech_ms: 0,
        min_silence_ms: 100,
        speech_pad_ms: 0,
    }
}

#[test]
fn two_bursts_become_two_ranges() {
    let mut probabilities = vec![0.0f32; 100];
    probabilities[10..20].fill(0.9);
    probabilities[30..40].fill(0.9);
    let segments = speech_segments_from_probs(&probabilities, CHUNK, 100 * CHUNK, &settings());
    assert_eq!(
        segments,
        vec![10 * CHUNK..20 * CHUNK, 30 * CHUNK..40 * CHUNK]
    );
}

#[test]
fn a_short_dip_inside_speech_does_not_split_it() {
    let mut probabilities = vec![0.0f32; 40];
    probabilities[5..30].fill(0.9);
    probabilities[15] = 0.0;
    let segments = speech_segments_from_probs(&probabilities, CHUNK, 40 * CHUNK, &settings());
    assert_eq!(segments, vec![5 * CHUNK..30 * CHUNK]);
}

#[test]
fn short_speech_is_dropped() {
    let mut probabilities = vec![0.0f32; 40];
    probabilities[10] = 0.9;
    let mut options = settings();
    options.min_speech_ms = 250;
    let segments = speech_segments_from_probs(&probabilities, CHUNK, 40 * CHUNK, &options);
    assert!(segments.is_empty());
}

#[test]
fn padding_extends_both_sides() {
    let mut probabilities = vec![0.0f32; 40];
    probabilities[10..20].fill(0.9);
    let mut options = settings();
    options.speech_pad_ms = 30;
    let segments = speech_segments_from_probs(&probabilities, CHUNK, 40 * CHUNK, &options);
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].start, 10 * CHUNK - 480);
    assert_eq!(segments[0].end, 20 * CHUNK + 480);
}

#[test]
fn all_speech_is_one_range_and_no_speech_is_empty() {
    let speech = vec![0.9f32; 20];
    let segments = speech_segments_from_probs(&speech, CHUNK, 20 * CHUNK, &settings());
    assert_eq!(segments, vec![0..20 * CHUNK]);
    let silence = vec![0.0f32; 20];
    assert!(speech_segments_from_probs(&silence, CHUNK, 20 * CHUNK, &settings()).is_empty());
}

#[test]
fn ranges_are_clamped_to_the_signal() {
    let speech = vec![0.9f32; 10];
    let mut options = settings();
    options.speech_pad_ms = 500;
    let segments = speech_segments_from_probs(&speech, CHUNK, 4000, &options);
    assert_eq!(segments, vec![0..4000]);
}

#[test]
fn overlapping_padded_ranges_merge() {
    let mut probabilities = vec![0.0f32; 60];
    probabilities[10..20].fill(0.9);
    probabilities[21..30].fill(0.9);
    let mut options = settings();
    options.speech_pad_ms = 100;
    let segments = speech_segments_from_probs(&probabilities, CHUNK, 60 * CHUNK, &options);
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].start, 10 * CHUNK - 1600);
    assert_eq!(segments[0].end, 30 * CHUNK + 1600);
}

#[test]
fn rejects_invalid_settings() {
    let error = SileroVad::new(
        "does-not-matter.onnx",
        VadSettings {
            threshold: 2.0,
            ..VadSettings::default()
        },
    )
    .expect_err("threshold must be rejected");
    assert!(matches!(error, core_audio::AudioError::Invalid(_)));
}
