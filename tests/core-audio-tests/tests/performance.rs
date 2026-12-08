//! Release-only performance budget from card T1 M1.
//!
//! Run locally with `cargo test --release -- --ignored` in `tests/`.
//! The test generates 15 minutes of 48 kHz stereo audio, decodes it,
//! resamples to 16 kHz and mixes it. Numbers are recorded in
//! `bench/budgets.json`.

mod common;

use std::time::Instant;

use core_audio::testing::WavFormat;
use core_audio::{analyze, decode_file, mix, resample_mono, ClipSpec, Range, SilenceSettings};
use tempfile::tempdir;

#[test]
#[ignore = "release-only performance budget"]
fn fifteen_minutes_decodes_resamples_and_mixes_in_four_seconds() {
    let directory = tempdir().expect("temp dir");
    let sample_rate = 48_000;
    let frames = sample_rate as usize * 60 * 15;
    let step = 2.0 * std::f32::consts::PI * 440.0 / sample_rate as f32;
    let mut interleaved = Vec::with_capacity(frames * 2);
    for index in 0..frames {
        let value = 0.4 * (index as f32 * step).sin();
        interleaved.push(value);
        interleaved.push(value);
    }
    let path = common::wav_file(
        directory.path(),
        "fifteen-minutes.wav",
        sample_rate,
        2,
        &interleaved,
        WavFormat::Pcm16,
    );
    drop(interleaved);

    let started = Instant::now();
    let decoded = decode_file(&path).expect("decode");
    let mono = decoded.to_mono();
    let resampled = resample_mono(&mono, sample_rate, 16_000).expect("resample");
    drop(mono);
    drop(decoded);
    let result = mix(
        &[ClipSpec {
            path,
            src_in_ms: 0,
            src_out_ms: 900_000,
            timeline_start_ms: 0,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
        }],
        Range {
            start_ms: 0,
            end_ms: 900_000,
        },
    )
    .expect("mix");
    let elapsed = started.elapsed();

    assert_eq!(resampled.len(), 16_000 * 60 * 15);
    assert_eq!(result.samples.len(), 16_000 * 60 * 15);
    println!(
        "decode+resample+mix of 15 min 48 kHz stereo: {:.3} s",
        elapsed.as_secs_f64()
    );
    assert!(
        elapsed.as_secs_f64() <= 4.0,
        "budget is 4.0 s, measured {:.3} s",
        elapsed.as_secs_f64()
    );
}

#[test]
#[ignore = "release-only performance budget"]
fn fifteen_minutes_of_silence_analysis_in_five_seconds() {
    let mut pcm = Vec::with_capacity(16_000 * 60 * 15);
    let mut seed = 1_u64;
    for block in 0..90 {
        let speech = block % 3 != 2;
        if speech {
            let step = 2.0 * std::f32::consts::PI * 220.0 / 16_000.0;
            let offset = pcm.len();
            pcm.extend((0..16_000 * 10).map(|index| {
                let noise = {
                    seed = seed
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    ((seed >> 40) as f32 / (1_u64 << 24) as f32 - 0.5) * 0.002
                };
                ((index + offset) as f32 * step).sin() * 0.25 + noise
            }));
        } else {
            pcm.extend((0..16_000 * 10).map(|_| {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                ((seed >> 40) as f32 / (1_u64 << 24) as f32 - 0.5) * 0.002
            }));
        }
    }

    let settings = SilenceSettings {
        threshold_db: -40.0,
        auto: true,
        remove_longer_than_ms: 500,
        keep_talks_longer_than_ms: 100,
        margin_before_ms: 60,
        margin_after_ms: 80,
        mode: core_audio::SilenceMode::Remove,
    };
    let started = Instant::now();
    let result = analyze(&pcm, &settings).expect("analyze");
    let elapsed = started.elapsed();
    println!(
        "silence analysis of 15 min 16 kHz mono: {:.3} s, saved {} ms",
        elapsed.as_secs_f64(),
        result.saved_ms
    );
    assert!(
        result.saved_ms > 60_000,
        "expected the quiet blocks to be found"
    );
    assert!(
        elapsed.as_secs_f64() <= 5.0,
        "budget is 5.0 s, measured {:.3} s",
        elapsed.as_secs_f64()
    );
}
