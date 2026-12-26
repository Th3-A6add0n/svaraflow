//! Silence detection tests: automatic threshold, boundaries, tiling and
//! adversarial settings.

use core_audio::testing::{sine_wave, white_noise};
use core_audio::{
    analyze, analyze_with_speech, analyze_with_vad, rms_db_frames, Range, SilenceMode,
    SilenceResult, SilenceSettings, MIN_DB, TARGET_SAMPLE_RATE,
};
use proptest::prelude::*;

fn tone(level_db: f32, milliseconds: u32) -> Vec<f32> {
    let amplitude = 10.0_f32.powf(level_db / 20.0) * 2.0_f32.sqrt();
    sine_wave(440.0, TARGET_SAMPLE_RATE, milliseconds, amplitude)
}

fn noise(level_db: f32, milliseconds: u32, seed: u64) -> Vec<f32> {
    let frames = (u64::from(TARGET_SAMPLE_RATE) * u64::from(milliseconds) / 1000) as usize;
    let raw = white_noise(seed, frames, 1.0);
    let rms = (raw.iter().map(|value| value * value).sum::<f32>() / raw.len() as f32).sqrt();
    let scale = 10.0_f32.powf(level_db / 20.0) / rms;
    raw.into_iter().map(|value| value * scale).collect()
}

fn concat(parts: &[Vec<f32>]) -> Vec<f32> {
    parts.iter().flatten().copied().collect()
}

fn settings(remove: u64, keep: u64, before: u64, after: u64) -> SilenceSettings {
    SilenceSettings {
        threshold_db: -40.0,
        auto: true,
        remove_longer_than_ms: remove,
        keep_talks_longer_than_ms: keep,
        margin_before_ms: before,
        margin_after_ms: after,
        mode: SilenceMode::Remove,
    }
}

fn median_db(frames: &[f32]) -> f32 {
    let mut values: Vec<f32> = frames.iter().map(|value| value.round()).collect();
    values.sort_by(|left, right| left.partial_cmp(right).expect("finite"));
    values[values.len() / 2]
}

fn noise_floor(samples: &[f32]) -> f32 {
    let frames = rms_db_frames(samples, TARGET_SAMPLE_RATE);
    let dbs: Vec<f32> = frames.iter().map(|frame| frame.db).collect();
    median_db(&dbs)
}

fn assert_tiles(result: &SilenceResult, duration_ms: u64) {
    let mut position = 0_u64;
    let mut ranges: Vec<Range> = Vec::new();
    for window in result.keep.windows(2) {
        assert!(
            window[0].end_ms <= window[1].start_ms,
            "keep overlaps or is unsorted"
        );
    }
    for window in result.remove.windows(2) {
        assert!(
            window[0].end_ms <= window[1].start_ms,
            "remove overlaps or is unsorted"
        );
    }
    for range in result.keep.iter().chain(result.remove.iter()) {
        assert!(range.end_ms > range.start_ms, "zero-length range");
        assert!(range.end_ms <= duration_ms, "range past the end");
    }
    // Merge both kinds by start and walk the timeline.
    ranges.extend(result.keep.iter().copied());
    ranges.extend(result.remove.iter().copied());
    ranges.sort_by_key(|range| range.start_ms);
    for range in ranges {
        assert_eq!(range.start_ms, position, "gap or overlap in the tiling");
        position = range.end_ms;
    }
    assert_eq!(position, duration_ms, "tiling does not reach the end");
    let saved: u64 = result
        .remove
        .iter()
        .map(|range| range.end_ms - range.start_ms)
        .sum();
    assert_eq!(saved, result.saved_ms);
}

fn removed_ms(result: &SilenceResult) -> u64 {
    result.saved_ms
}

#[test]
fn detects_a_tone_between_noise() {
    let signal = concat(&[
        noise(-50.0, 500, 7),
        tone(-20.0, 1000),
        noise(-50.0, 500, 9),
    ]);
    let result = analyze(&signal, &settings(300, 100, 0, 0)).expect("analyze");

    let floor = noise_floor(&signal[..16 * 500]);
    let speech = -20.0;
    assert!(
        result.detected_db > floor && result.detected_db < speech,
        "threshold {} is not between {floor} and {speech}",
        result.detected_db
    );
    assert!(!result.threshold_fallback);
    assert_eq!(result.remove.len(), 2);
    let leading = result.remove[0];
    let trailing = result.remove[1];
    assert!(
        (leading.start_ms as i64).abs() <= 30,
        "start {}",
        leading.start_ms
    );
    assert!(
        (leading.end_ms as i64 - 500).abs() <= 30,
        "end {}",
        leading.end_ms
    );
    assert!((trailing.start_ms as i64 - 1500).abs() <= 30);
    assert!((trailing.end_ms as i64 - 2000).abs() <= 30);
    assert_tiles(&result, 2000);
}

#[test]
fn auto_threshold_scales_with_the_noise_floor() {
    for floor in [-60.0, -55.0, -50.0, -45.0, -40.0, -35.0] {
        let signal = concat(&[
            noise(floor, 500, 11),
            tone(floor + 15.0, 800),
            noise(floor, 500, 13),
        ]);
        let result = analyze(&signal, &settings(300, 100, 0, 0)).expect("analyze");
        let measured_floor = noise_floor(&signal[..16 * 500]);
        assert!(
            result.detected_db > measured_floor,
            "floor {floor}: threshold {} <= {measured_floor}",
            result.detected_db
        );
        assert!(
            result.detected_db < floor + 15.0,
            "floor {floor}: threshold {} >= speech level",
            result.detected_db
        );
        let removals = result.remove;
        assert_eq!(removals.len(), 2, "floor {floor}");
        assert!(
            (removals[0].end_ms as i64 - 500).abs() <= 30,
            "floor {floor}: end {}",
            removals[0].end_ms
        );
        assert!(
            (removals[1].start_ms as i64 - 1300).abs() <= 30,
            "floor {floor}: start {}",
            removals[1].start_ms
        );
    }
}

#[test]
fn vad_threshold_uses_only_non_speech_frames() {
    let signal = concat(&[
        vec![0.0; 16 * 1_000],
        noise(-50.0, 1_000, 51),
        tone(-20.0, 1_000),
        noise(-50.0, 1_000, 53),
        vec![0.0; 16 * 1_000],
    ]);
    let speech = 2_000 * 16..3_000 * 16;
    let result = analyze_with_vad(&signal, &settings(300, 100, 0, 0), &[speech])
        .expect("VAD-guided analysis");
    let floor = noise_floor(&signal[16 * 1_000..16 * 2_000]);
    assert!(!result.threshold_fallback);
    assert!(
        result.detected_db > floor + 6.0 && result.detected_db < -20.0,
        "threshold {} is not above noise {} and below speech -20",
        result.detected_db,
        floor
    );
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 2_000,
            end_ms: 3_000
        }]
    );
    assert_tiles(&result, 5_000);
}

#[test]
fn vad_threshold_does_not_protect_word_edges() {
    let mut signal = noise(-50.0, 1_600, 61);
    for (start_ms, duration_ms) in [(200_u32, 60_u32), (750, 60), (900, 400)] {
        let burst = tone(-20.0, duration_ms);
        let offset = start_ms as usize * 16;
        for (index, value) in burst.iter().enumerate() {
            signal[offset + index] += *value;
        }
    }
    // Only the main 900..1300 ms tone is VAD speech. The 750..810 ms burst is
    // a short energy run and must still be swallowed by the normal keep-talk
    // rule: the AI sets the threshold only, it never protects word edges.
    let speech = 900 * 16..1_300 * 16;
    let result = analyze_with_vad(&signal, &settings(200, 300, 0, 0), &[speech])
        .expect("VAD-guided analysis");
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 900,
            end_ms: 1_300
        }]
    );
    assert_tiles(&result, 1_600);

    // The cut is exactly the energy method with the detected threshold.
    let manual = SilenceSettings {
        auto: false,
        threshold_db: result.detected_db,
        ..settings(200, 300, 0, 0)
    };
    let reference = analyze(&signal, &manual).expect("manual analysis");
    assert_eq!(result.keep, reference.keep);
    assert_eq!(result.remove, reference.remove);
    assert_eq!(result.saved_ms, reference.saved_ms);
}

#[test]
fn vad_threshold_noise_only_removes_the_noise() {
    let noise_only = noise(-50.0, 2_000, 63);
    let result = analyze_with_vad(&noise_only, &settings(300, 100, 0, 0), &[])
        .expect("noise-only VAD-guided analysis");
    assert!(!result.threshold_fallback);
    assert!(result.detected_db > noise_floor(&noise_only));
    assert!(result.keep.is_empty());
    assert_eq!(
        result.remove,
        vec![Range {
            start_ms: 0,
            end_ms: 2_000
        }]
    );
    assert_tiles(&result, 2_000);
}

#[test]
fn vad_threshold_speech_only_falls_back_safely() {
    let speech_only = tone(-20.0, 2_000);
    let range = 0..speech_only.len();
    let result = analyze_with_vad(&speech_only, &settings(300, 100, 0, 0), &[range])
        .expect("speech-only VAD-guided analysis");
    assert!(result.threshold_fallback);
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 0,
            end_ms: 2_000
        }]
    );
    assert!(result.remove.is_empty());
    assert_tiles(&result, 2_000);
}

#[test]
fn manual_threshold_ignores_vad_ranges() {
    let signal = concat(&[noise(-50.0, 600, 71), tone(-20.0, 600)]);
    let manual = SilenceSettings {
        auto: false,
        threshold_db: -45.0,
        ..settings(200, 100, 0, 0)
    };
    let full = 0..signal.len();
    let with_vad =
        analyze_with_vad(&signal, &manual, std::slice::from_ref(&full)).expect("with ranges");
    let without = analyze(&signal, &manual).expect("without ranges");
    assert_eq!(with_vad, without);
}

#[test]
fn energy_auto_threshold_excludes_digital_silence() {
    let signal = concat(&[
        vec![0.0; 16 * 1_000],
        noise(-50.0, 1_000, 81),
        tone(-20.0, 1_000),
        vec![0.0; 16 * 1_000],
    ]);
    let result = analyze(&signal, &settings(300, 100, 0, 0)).expect("analyze");
    assert!(!result.threshold_fallback);
    let floor = noise_floor(&signal[16 * 1_000..16 * 2_000]);
    assert!(
        result.detected_db > floor && result.detected_db < -20.0,
        "threshold {} must stay between noise {floor} and speech -20",
        result.detected_db
    );
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 2_000,
            end_ms: 3_000
        }]
    );
    assert_tiles(&result, 4_000);

    // Speech plus digital zeros only: the histogram has one non-digital class,
    // so the safe fallback keeps speech and lets the zeros be removed.
    let mixed = concat(&[tone(-20.0, 1_000), vec![0.0; 16 * 1_000]]);
    let result = analyze(&mixed, &settings(300, 100, 0, 0)).expect("analyze");
    assert!(result.threshold_fallback);
    assert!(result.detected_db > MIN_DB && result.detected_db <= MIN_DB + 1.0);
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 0,
            end_ms: 1_000
        }]
    );
    assert_tiles(&result, 2_000);
}

#[test]
fn all_silence_is_removed() {
    let result = analyze(&vec![0.0; 48_000], &settings(500, 100, 0, 0)).expect("analyze");
    assert!(result.keep.is_empty());
    assert_eq!(
        result.remove,
        vec![Range {
            start_ms: 0,
            end_ms: 3000
        }]
    );
    assert_eq!(result.saved_ms, 3000);
    assert!(result.threshold_fallback);
    assert_tiles(&result, 3000);
}

#[test]
fn all_speech_is_kept_and_flagged() {
    let result = analyze(&tone(-20.0, 3000), &settings(500, 100, 0, 0)).expect("analyze");
    assert!(result.remove.is_empty());
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 0,
            end_ms: 3000
        }]
    );
    assert!(result.threshold_fallback);
    assert_tiles(&result, 3000);
}

#[test]
fn constant_noise_is_one_class_and_is_kept() {
    let signal = noise(-50.0, 3000, 17);
    let result = analyze(&signal, &settings(100, 50, 0, 0)).expect("analyze");
    assert!(result.threshold_fallback);
    assert!(result.remove.is_empty(), "constant noise must stay");
    assert_tiles(&result, 3000);
}

#[test]
fn empty_and_tiny_inputs_do_not_panic() {
    let empty = analyze(&[], &settings(500, 100, 0, 0)).expect("empty");
    assert!(empty.keep.is_empty() && empty.remove.is_empty());
    assert_eq!(empty.saved_ms, 0);

    let tiny = analyze(&[0.1, -0.1, 0.2, 0.0, 0.0], &settings(500, 100, 0, 0)).expect("tiny");
    assert_tiles(&tiny, 1);

    let one = analyze(&[0.5], &settings(500, 100, 0, 0)).expect("one sample");
    assert_tiles(&one, 1);
}

#[test]
fn overlapping_margins_merge_kept_speech() {
    let signal = concat(&[tone(-20.0, 500), vec![0.0; 16 * 100], tone(-20.0, 500)]);
    let result = analyze(&signal, &settings(50, 0, 100, 100)).expect("analyze");
    assert_eq!(result.remove.len(), 0);
    assert_eq!(result.keep.len(), 1);
    assert_eq!(result.keep[0].start_ms, 0);
    assert_eq!(result.keep[0].end_ms, 1100);
    assert_tiles(&result, 1100);
}

#[test]
fn the_removal_length_is_measured_before_margins() {
    // The raw quiet run is 500 ms; the 200 ms margin would leave only 300 ms,
    // below the 400 ms limit. The run must still be removed.
    let signal = concat(&[vec![0.0; 16 * 500], tone(-20.0, 500)]);
    let result = analyze(&signal, &settings(400, 0, 200, 200)).expect("analyze");
    assert_eq!(result.remove.len(), 1);
    assert_eq!(result.remove[0].start_ms, 0);
    assert_eq!(result.remove[0].end_ms, 300);
    assert_eq!(result.saved_ms, 300);
    assert_tiles(&result, 1000);
}

#[test]
fn manual_infinite_threshold_is_rejected() {
    let mut config = settings(500, 100, 0, 0);
    config.auto = false;
    config.threshold_db = f32::INFINITY;
    assert!(analyze(&[0.0; 160], &config).is_err());
}

#[test]
fn manual_threshold_is_used_verbatim() {
    let signal = concat(&[tone(-20.0, 1000), vec![0.0; 16_000], tone(-20.0, 1000)]);
    let mut config = settings(300, 100, 0, 0);
    config.auto = false;
    config.threshold_db = -40.0;
    let result = analyze(&signal, &config).expect("analyze");
    assert_eq!(result.detected_db, -40.0);
    assert!(!result.threshold_fallback);
    assert_eq!(result.remove.len(), 1);
    assert!((result.remove[0].start_ms as i64 - 1000).abs() <= 30);
    assert!((result.remove[0].end_ms as i64 - 2000).abs() <= 30);
    assert_tiles(&result, 3000);
}

#[test]
fn margins_shrink_removal_from_both_sides() {
    let signal = concat(&[tone(-20.0, 1000), vec![0.0; 16_000], tone(-20.0, 1000)]);
    let result = analyze(&signal, &settings(300, 100, 100, 200)).expect("analyze");
    assert_eq!(result.remove.len(), 1);
    assert!((result.remove[0].start_ms as i64 - 1200).abs() <= 30);
    // The trailing speech gets its own 100 ms pre-margin, so the removal ends
    // at 1900 ms rather than at the raw 1800 ms.
    assert!((result.remove[0].end_ms as i64 - 1900).abs() <= 30);
    assert_tiles(&result, 3000);
}

#[test]
fn short_talks_become_quiet() {
    let signal = concat(&[vec![0.0; 16 * 500], tone(-20.0, 50), vec![0.0; 16 * 500]]);
    let with_keep = analyze(&signal, &settings(300, 100, 0, 0)).expect("keep talks");
    let without_keep = analyze(&signal, &settings(300, 0, 0, 0)).expect("no keep talks");
    assert!(
        removed_ms(&with_keep) > removed_ms(&without_keep),
        "the short talk should be swallowed: {} vs {}",
        removed_ms(&with_keep),
        removed_ms(&without_keep)
    );
    assert_tiles(&with_keep, 1050);
    assert_tiles(&without_keep, 1050);
}

#[test]
fn quiet_gaps_shorter_than_the_limit_are_kept() {
    let signal = concat(&[tone(-20.0, 1000), vec![0.0; 16 * 100], tone(-20.0, 1000)]);
    let result = analyze(&signal, &settings(300, 100, 0, 0)).expect("analyze");
    assert!(result.remove.is_empty(), "a 100 ms gap must stay");
    assert_tiles(&result, 2100);
}

#[test]
fn analysis_is_deterministic() {
    let signal = concat(&[noise(-50.0, 400, 3), tone(-20.0, 700), noise(-50.0, 400, 5)]);
    let config = settings(200, 100, 20, 30);
    let first = analyze(&signal, &config).expect("first");
    let second = analyze(&signal, &config).expect("second");
    assert_eq!(first, second);
}

#[test]
fn schema_serializes_in_camel_case() {
    let config = settings(200, 100, 20, 30);
    let value = serde_json::to_value(config).expect("settings");
    assert_eq!(value["thresholdDb"], -40.0);
    assert_eq!(value["removeLongerThanMs"], 200);
    assert_eq!(value["keepTalksLongerThanMs"], 100);
    assert_eq!(value["marginBeforeMs"], 20);
    assert_eq!(value["marginAfterMs"], 30);
    assert_eq!(value["mode"], "remove");

    let range = Range {
        start_ms: 10,
        end_ms: 20,
    };
    let value = serde_json::to_value(range).expect("range");
    assert_eq!(value["startMs"], 10);
    assert_eq!(value["endMs"], 20);

    let result = analyze(&tone(-20.0, 500), &config).expect("analyze");
    let value = serde_json::to_value(result).expect("result");
    assert!(value["savedMs"].is_u64());
    assert!(value["detectedDb"].is_f64() || value["detectedDb"].is_i64());
    assert_eq!(value["keep"][0]["startMs"], 0);
}

#[test]
fn rejects_non_finite_manual_threshold() {
    let mut config = settings(500, 100, 0, 0);
    config.auto = false;
    config.threshold_db = f32::NAN;
    assert!(analyze(&[0.0; 160], &config).is_err());
}

proptest! {
    #[test]
    fn random_settings_tile_the_input(
        floor in -70.0f32..-30.0,
        snr in 10.0f32..40.0,
        remove in 0u64..1000,
        keep in 0u64..300,
        before in 0u64..300,
        after in 0u64..300,
    ) {
        let signal = concat(&[noise(floor, 400, 21), tone(floor + snr, 600), noise(floor, 400, 23)]);
        let result = analyze(&signal, &settings(remove, keep, before, after)).expect("analyze");
        assert_tiles(&result, 1400);
    }

    #[test]
    fn raising_the_removal_limit_never_removes_more(
        limit in 0u64..1500,
        keep in 0u64..200,
        before in 0u64..200,
        after in 0u64..200,
    ) {
        let signal = concat(&[
            noise(-50.0, 300, 31),
            tone(-20.0, 500),
            noise(-50.0, 300, 33),
            tone(-20.0, 300),
            noise(-50.0, 300, 35),
        ]);
        let lower = analyze(&signal, &settings(limit, keep, before, after)).expect("lower");
        let higher = analyze(&signal, &settings(limit + 100, keep, before, after)).expect("higher");
        prop_assert!(higher.saved_ms <= lower.saved_ms);
    }

    #[test]
    fn wider_margins_never_remove_more(
        before in 0u64..400,
        after in 0u64..400,
    ) {
        let signal = concat(&[tone(-20.0, 500), vec![0.0; 16 * 600], tone(-20.0, 500)]);
        let narrow = analyze(&signal, &settings(200, 100, before, after)).expect("narrow");
        let wider = analyze(&signal, &settings(200, 100, before + 100, after + 100)).expect("wider");
        prop_assert!(wider.saved_ms <= narrow.saved_ms);
    }
}

fn speech_settings(remove: u64, keep: u64, before: u64, after: u64) -> SilenceSettings {
    SilenceSettings {
        mode: SilenceMode::SpeechAware,
        ..settings(remove, keep, before, after)
    }
}

#[test]
fn analyze_rejects_speech_aware_without_ranges() {
    let signal = vec![0.1_f32; 16_000];
    let error = analyze(&signal, &speech_settings(500, 100, 0, 0)).expect_err("must fail");
    assert!(error.to_string().contains("analyze_with_speech"));
}

#[test]
fn analyze_with_speech_requires_the_speech_aware_mode() {
    let signal = vec![0.1_f32; 16_000];
    let error =
        analyze_with_speech(&signal, &settings(500, 100, 0, 0), &[]).expect_err("must fail");
    assert!(error.to_string().contains("SpeechAware"));
}

#[test]
fn speech_aware_keeps_the_vad_ranges_and_removes_long_gaps() {
    let signal = vec![0.0_f32; 16_000 * 10];
    let speech = [16_000..48_000, 64_000..96_000];
    let result =
        analyze_with_speech(&signal, &speech_settings(500, 100, 0, 0), &speech).expect("analyze");
    assert_eq!(result.mode, SilenceMode::SpeechAware);
    assert_eq!(result.detected_db, MIN_DB);
    assert!(!result.threshold_fallback);
    assert_eq!(
        result.keep,
        vec![
            Range {
                start_ms: 1_000,
                end_ms: 3_000
            },
            Range {
                start_ms: 4_000,
                end_ms: 6_000
            }
        ]
    );
    assert_eq!(
        result.remove,
        vec![
            Range {
                start_ms: 0,
                end_ms: 1_000
            },
            Range {
                start_ms: 3_000,
                end_ms: 4_000
            },
            Range {
                start_ms: 6_000,
                end_ms: 10_000
            }
        ]
    );
    assert_eq!(result.saved_ms, 6_000);
    assert_tiles(&result, 10_000);
}

#[test]
fn speech_aware_applies_margins_before_the_removal_length() {
    let signal = vec![0.0_f32; 16_000 * 10];
    let speech = [16_000..48_000, 64_000..96_000];
    let result = analyze_with_speech(&signal, &speech_settings(500, 100, 100, 200), &speech)
        .expect("analyze");
    assert_eq!(
        result.keep,
        vec![
            Range {
                start_ms: 900,
                end_ms: 3_200
            },
            Range {
                start_ms: 3_900,
                end_ms: 6_200
            }
        ]
    );
    assert_eq!(result.saved_ms, 900 + 700 + 3_800);
    assert_tiles(&result, 10_000);
}

#[test]
fn speech_aware_drops_short_runs_before_measuring_gaps() {
    let signal = vec![0.0_f32; 16_000 * 5];
    let speech = [8_000..9_000, 32_000..48_000];
    let result =
        analyze_with_speech(&signal, &speech_settings(500, 100, 0, 0), &speech).expect("analyze");
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 2_000,
            end_ms: 3_000
        }]
    );
    assert_eq!(
        result.remove,
        vec![
            Range {
                start_ms: 0,
                end_ms: 2_000
            },
            Range {
                start_ms: 3_000,
                end_ms: 5_000
            }
        ]
    );
    assert_eq!(result.saved_ms, 4_000);
    assert_tiles(&result, 5_000);
}

#[test]
fn speech_aware_merges_overlapping_ranges() {
    let signal = vec![0.0_f32; 16_000 * 6];
    let speech = [16_000..48_000, 40_000..64_000];
    let result =
        analyze_with_speech(&signal, &speech_settings(500, 100, 0, 0), &speech).expect("analyze");
    assert_eq!(
        result.keep,
        vec![Range {
            start_ms: 1_000,
            end_ms: 4_000
        }]
    );
    assert_eq!(result.saved_ms, 3_000);
    assert_tiles(&result, 6_000);
}
