//! Mixing tests: placement, speed, gain, gaps and adversarial input.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use core_audio::testing::WavFormat;
use core_audio::{mix, AudioError, ClipSpec, Range};
use proptest::prelude::*;
use tempfile::tempdir;

fn constant_file(
    directory: &std::path::Path,
    name: &str,
    value: f32,
    milliseconds: u32,
) -> PathBuf {
    let samples = vec![value; 16 * milliseconds as usize];
    common::wav_file(directory, name, 16_000, 1, &samples, WavFormat::Pcm16)
}

fn clip(path: &std::path::Path, src_in: u64, src_out: u64, start: u64) -> ClipSpec {
    ClipSpec {
        path: path.to_path_buf(),
        src_in_ms: src_in,
        src_out_ms: src_out,
        timeline_start_ms: start,
        speed: 1.0,
        enabled: true,
        gain_db: 0.0,
    }
}

#[test]
fn places_clip_at_the_exact_sample() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.25, 100);
    let result = mix(
        &[clip(&path, 0, 100, 500)],
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
    )
    .expect("mix");

    assert_eq!(result.sample_rate, 16_000);
    assert_eq!(result.samples.len(), 16_000);
    assert!(result.samples[..8_000].iter().all(|value| *value == 0.0));
    for value in &result.samples[8_000..9_600] {
        assert!((value - 0.25).abs() < 0.001);
    }
    assert!(result.samples[9_600..].iter().all(|value| *value == 0.0));
}

#[test]
fn placement_is_accurate_to_one_sample() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 10);
    let result = mix(
        &[clip(&path, 0, 10, 10)],
        Range {
            start_ms: 0,
            end_ms: 30,
        },
    )
    .expect("mix");
    assert_eq!(result.samples.len(), 480);
    assert_eq!(result.samples[159], 0.0);
    assert!((result.samples[160] - 0.5).abs() < 0.001);
    assert!((result.samples[319] - 0.5).abs() < 0.001);
}

#[test]
fn source_in_and_out_are_honoured() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 200);
    let result = mix(
        &[clip(&path, 50, 100, 0)],
        Range {
            start_ms: 0,
            end_ms: 100,
        },
    )
    .expect("mix");
    assert_eq!(result.samples.len(), 1_600);
    assert!((result.samples[0] - 0.5).abs() < 0.001);
    assert!((result.samples[799] - 0.5).abs() < 0.001);
    assert_eq!(result.samples[800], 0.0);
}

#[test]
fn gaps_are_zeros() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 50);
    let result = mix(
        &[clip(&path, 0, 50, 200)],
        Range {
            start_ms: 0,
            end_ms: 400,
        },
    )
    .expect("mix");
    assert!(result.samples[..3_200].iter().all(|value| *value == 0.0));
    assert!(result.samples[3_200..4_000]
        .iter()
        .all(|value| (value - 0.5).abs() < 0.001));
    assert!(result.samples[4_000..].iter().all(|value| *value == 0.0));
}

#[test]
fn overlapping_clips_sum_without_clipping() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.8, 100);
    let result = mix(
        &[clip(&path, 0, 100, 0), clip(&path, 0, 100, 0)],
        Range {
            start_ms: 0,
            end_ms: 100,
        },
    )
    .expect("mix");
    let peak = result.samples.iter().cloned().fold(0.0_f32, f32::max);
    assert!((peak - 1.6).abs() < 0.01, "peak was {peak}");
}

#[test]
fn gain_is_applied_in_db() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 50);
    let mut spec = clip(&path, 0, 50, 0);
    spec.gain_db = -6.020_6;
    let result = mix(
        &[spec],
        Range {
            start_ms: 0,
            end_ms: 50,
        },
    )
    .expect("mix");
    assert!((result.samples[10] - 0.25).abs() < 0.002);
}

#[test]
fn speed_two_halves_the_duration() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 200);
    let mut spec = clip(&path, 0, 200, 0);
    spec.speed = 2.0;
    let result = mix(
        &[spec],
        Range {
            start_ms: 0,
            end_ms: 300,
        },
    )
    .expect("mix");
    assert!((result.samples[1_500] - 0.5).abs() < 0.001);
    assert!(result.samples[1_600..].iter().all(|value| *value == 0.0));
}

#[test]
fn speed_half_doubles_the_duration() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 100);
    let mut spec = clip(&path, 0, 100, 0);
    spec.speed = 0.5;
    let result = mix(
        &[spec],
        Range {
            start_ms: 0,
            end_ms: 300,
        },
    )
    .expect("mix");
    assert!((result.samples[3_100] - 0.5).abs() < 0.001);
    assert!(result.samples[3_200..].iter().all(|value| *value == 0.0));
}

#[test]
fn absurd_finite_gain_is_rejected() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 10);
    let mut spec = clip(&path, 0, 10, 0);
    spec.gain_db = 800.0;
    assert!(mix(
        &[spec],
        Range {
            start_ms: 0,
            end_ms: 10
        }
    )
    .is_err());
}

#[test]
fn a_clip_entirely_outside_the_range_contributes_nothing() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 10);
    let result = mix(
        &[clip(&path, 0, 10, 500)],
        Range {
            start_ms: 0,
            end_ms: 100,
        },
    )
    .expect("mix");
    assert!(result.samples.iter().all(|value| *value == 0.0));
}

#[test]
fn disabled_clips_are_ignored() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 50);
    let mut spec = clip(&path, 0, 50, 0);
    spec.enabled = false;
    let result = mix(
        &[spec],
        Range {
            start_ms: 0,
            end_ms: 50,
        },
    )
    .expect("mix");
    assert!(result.samples.iter().all(|value| *value == 0.0));
}

#[test]
fn range_subset_clips_the_clip() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 200);
    let result = mix(
        &[clip(&path, 0, 200, 100)],
        Range {
            start_ms: 150,
            end_ms: 250,
        },
    )
    .expect("mix");
    assert_eq!(result.start_ms, 150);
    assert_eq!(result.samples.len(), 1_600);
    for value in &result.samples {
        assert!((value - 0.5).abs() < 0.001);
    }
}

#[test]
fn empty_ranges_and_clips_are_empty() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 10);
    let result = mix(
        &[clip(&path, 0, 10, 0)],
        Range {
            start_ms: 0,
            end_ms: 0,
        },
    )
    .expect("mix");
    assert!(result.samples.is_empty());
}

#[test]
fn rejects_invalid_arguments() {
    let directory = tempdir().expect("temp dir");
    let path = constant_file(directory.path(), "dc.wav", 0.5, 10);
    let base = clip(&path, 0, 10, 0);

    let mut bad_speed = base.clone();
    bad_speed.speed = 0.0;
    assert!(mix(
        &[bad_speed],
        Range {
            start_ms: 0,
            end_ms: 10
        }
    )
    .is_err());

    let mut nan_speed = base.clone();
    nan_speed.speed = f64::NAN;
    assert!(mix(
        &[nan_speed],
        Range {
            start_ms: 0,
            end_ms: 10
        }
    )
    .is_err());

    let mut inf_gain = base.clone();
    inf_gain.gain_db = f64::INFINITY;
    assert!(mix(
        &[inf_gain],
        Range {
            start_ms: 0,
            end_ms: 10
        }
    )
    .is_err());

    let mut reversed = base.clone();
    reversed.src_in_ms = 5;
    reversed.src_out_ms = 1;
    assert!(mix(
        &[reversed],
        Range {
            start_ms: 0,
            end_ms: 10
        }
    )
    .is_err());

    assert!(mix(
        &[],
        Range {
            start_ms: 10,
            end_ms: 5
        }
    )
    .is_err());
    assert!(mix(
        &[],
        Range {
            start_ms: 0,
            end_ms: u64::MAX
        }
    )
    .is_err());
}

#[test]
fn missing_clip_media_is_reported() {
    let spec = ClipSpec {
        path: PathBuf::from("definitely-missing-input.wav"),
        src_in_ms: 0,
        src_out_ms: 10,
        timeline_start_ms: 0,
        speed: 1.0,
        enabled: true,
        gain_db: 0.0,
    };
    match mix(
        &[spec],
        Range {
            start_ms: 0,
            end_ms: 10,
        },
    ) {
        Err(AudioError::MissingMedia(_)) => {}
        other => panic!("expected MissingMedia, got {other:?}"),
    }
}

#[test]
fn mixes_resampled_48k_source() {
    let directory = tempdir().expect("temp dir");
    let signal = core_audio::testing::sine_wave(1000.0, 48_000, 100, 0.5);
    let path = common::wav_file(
        directory.path(),
        "tone48.wav",
        48_000,
        1,
        &signal,
        WavFormat::Pcm16,
    );
    let result = mix(
        &[clip(&path, 0, 100, 0)],
        Range {
            start_ms: 0,
            end_ms: 100,
        },
    )
    .expect("mix");
    assert_eq!(result.samples.len(), 1_600);
    let body = &result.samples[100..1_500];
    let rms = (body.iter().map(|value| value * value).sum::<f32>() / body.len() as f32).sqrt();
    assert!((rms - 0.5 / 2.0_f32.sqrt()).abs() < 0.02);
}

proptest! {
    #[test]
    fn identity_mix_matches_the_source(
        start_ms in 0u64..500,
        length_ms in 1u64..100,
        timeline_ms in 0u64..500,
    ) {
        let directory = tempdir().expect("temp dir");
        let frames = (length_ms * 16) as usize;
        let samples: Vec<f32> = (0..frames)
            .map(|index| ((index as f32) * 0.001).sin() * 0.5)
            .collect();
        let path = common::wav_file(
            directory.path(),
            "source.wav",
            16_000,
            1,
            &samples,
            WavFormat::Float32,
        );
        let spec = ClipSpec {
            path,
            src_in_ms: 0,
            src_out_ms: length_ms,
            timeline_start_ms: timeline_ms,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
        };
        let range = Range {
            start_ms,
            end_ms: start_ms + length_ms + 10,
        };
        let result = mix(&[spec], range).expect("mix");
        prop_assert_eq!(result.samples.len(), ((length_ms + 10) * 16) as usize);

        let offset = timeline_ms.saturating_sub(start_ms) * 16;
        let visible = ((timeline_ms + length_ms).saturating_sub(start_ms) * 16).min(result.samples.len() as u64) as usize;
        if offset as usize >= result.samples.len() {
            prop_assert!(result.samples.iter().all(|value| *value == 0.0));
        } else {
            let source_start = (start_ms.saturating_sub(timeline_ms) * 16) as usize;
            for (index, value) in result.samples[offset as usize..visible].iter().enumerate() {
                let expected = samples[source_start + index];
                // Float WAV stores exact f32 values, so placement is exact.
                prop_assert!((*value - expected).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn a_map_with_more_than_the_clip_budget_is_rejected() {
    let clips: Vec<ClipSpec> = (0..513)
        .map(|index| ClipSpec {
            path: PathBuf::from(format!("missing-{index}.wav")),
            src_in_ms: 0,
            src_out_ms: 1000,
            timeline_start_ms: 0,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
        })
        .collect();
    let error = mix(
        &clips,
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
    )
    .expect_err("clip budget");
    assert!(error.to_string().contains("512"), "{error}");
}

#[test]
fn the_total_source_frame_budget_is_enforced_without_decoding() {
    let day_ms = 24 * 60 * 60 * 1000;
    let clips: Vec<ClipSpec> = (0..5)
        .map(|index| ClipSpec {
            path: PathBuf::from(format!("fake-{index}.wav")),
            src_in_ms: 0,
            src_out_ms: day_ms,
            timeline_start_ms: 0,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
        })
        .collect();
    let error = core_audio::mix_with(
        &clips,
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
        |_| Ok(Arc::new(Vec::new())),
    )
    .expect_err("source budget");
    assert!(error.to_string().contains("source limit"), "{error}");
}

#[test]
fn mix_with_decodes_each_path_once() {
    let mut decodes = 0_u32;
    let clips = vec![
        ClipSpec {
            path: PathBuf::from("same.wav"),
            src_in_ms: 0,
            src_out_ms: 1000,
            timeline_start_ms: 0,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
        },
        ClipSpec {
            path: PathBuf::from("same.wav"),
            src_in_ms: 0,
            src_out_ms: 1000,
            timeline_start_ms: 500,
            speed: 1.0,
            enabled: true,
            gain_db: -6.0,
        },
    ];
    let result = core_audio::mix_with(
        &clips,
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
        |_| {
            decodes += 1;
            Ok(Arc::new(vec![0.1; 16_000]))
        },
    )
    .expect("mix");
    assert_eq!(decodes, 1);
    assert_eq!(result.samples.len(), 16_000);
}
