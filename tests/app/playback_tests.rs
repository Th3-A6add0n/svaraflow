//! Tests for rendered playback and the local real-audio check.

use super::*;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use core_audio::{ClipSpec, Range};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-playback-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write_sine(path: &std::path::Path, seconds: u32) {
    let samples: Vec<f32> = (0..16_000 * seconds)
        .map(|index| (index as f32 * 440.0 * 2.0 * std::f32::consts::PI / 16_000.0).sin() * 0.2)
        .collect();
    std::fs::write(path, wav_bytes(&samples, 16_000)).expect("wav");
}

fn clip(path: &std::path::Path, duration_ms: u64) -> ClipSpec {
    ClipSpec {
        path: path.to_path_buf(),
        src_in_ms: 0,
        src_out_ms: duration_ms,
        timeline_start_ms: 0,
        speed: 1.0,
        enabled: true,
        gain_db: 0.0,
    }
}

#[test]
fn wav_bytes_round_trip_through_the_decoder() {
    let dir = temp_dir("wav");
    let path = dir.join("tone.wav");
    write_sine(&path, 1);
    let decoded = core_audio::decode_mono_16k(&path).expect("decode");
    assert_eq!(decoded.len(), 16_000);
    assert!((decoded[0]).abs() < 0.01);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn render_writes_a_decodable_preview() {
    let dir = temp_dir("render");
    let source = dir.join("tone.wav");
    write_sine(&source, 1);
    let out = dir.join("out");
    let path = render(
        &[clip(&source, 1000)],
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
        &out,
    )
    .expect("render");
    assert!(path.is_file());
    let decoded = core_audio::decode_mono_16k(&path).expect("decode preview");
    assert_eq!(decoded.len(), 16_000);
    let original = core_audio::decode_mono_16k(&source).expect("decode source");
    let worst = decoded
        .iter()
        .zip(original.iter())
        .map(|(left, right)| (left - right).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1.0 / 10_000.0, "worst sample error {worst}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn waveform_map_and_analyze_silence_map_use_the_clip_map_and_range() {
    let dir = temp_dir("map");
    let first = dir.join("first.wav");
    let second = dir.join("second.wav");
    write_sine(&first, 1);
    write_sine(&second, 1);
    let clips = vec![
        clip(&first, 1000),
        ClipSpec {
            path: second.clone(),
            src_in_ms: 200,
            src_out_ms: 700,
            timeline_start_ms: 1000,
            speed: 2.0,
            enabled: true,
            gain_db: 0.0,
        },
    ];
    let range = Range {
        start_ms: 500,
        end_ms: 2000,
    };
    let pcm_cache = Mutex::new(HashMap::new());
    let mix_cache = Mutex::new(HashMap::new());
    let wave = crate::commands::waveform_map_cached(&clips, range, 20, &pcm_cache, &mix_cache)
        .expect("waveform");
    assert_eq!(wave.duration_ms, 1500);
    let pcm =
        crate::commands::mix_cached(&clips, range, &pcm_cache, &mix_cache).expect("cached mix");
    assert_eq!(
        wave.peaks.len(),
        crate::commands::waveform_map_from_pcm(&pcm, 20).peaks.len()
    );
    assert_eq!(
        crate::commands::waveform_map_cached(&clips, range, 1, &pcm_cache, &mix_cache)
            .expect("clamped low")
            .peaks
            .len(),
        crate::commands::waveform_map_from_pcm(&pcm, 5).peaks.len(),
    );
    assert_eq!(
        crate::commands::waveform_map_cached(&clips, range, u32::MAX, &pcm_cache, &mix_cache)
            .expect("clamped high")
            .peaks
            .len(),
        crate::commands::waveform_map_from_pcm(&pcm, 200)
            .peaks
            .len(),
    );
    let settings = core_audio::SilenceSettings {
        threshold_db: -40.0,
        auto: true,
        remove_longer_than_ms: 10,
        keep_talks_longer_than_ms: 0,
        margin_before_ms: 0,
        margin_after_ms: 0,
        mode: core_audio::SilenceMode::Remove,
    };
    let result = crate::commands::analyze_silence_map_cached(
        &clips, range, &settings, &pcm_cache, &mix_cache,
    )
    .expect("analysis");
    assert_eq!(result.keep.first().map(|range| range.start_ms), Some(0));
    assert_eq!(result.keep.last().map(|range| range.end_ms), Some(750));
    let aggressive = core_audio::SilenceSettings {
        threshold_db: 0.0,
        auto: false,
        ..settings
    };
    let aggressive = crate::commands::analyze_silence_map_cached(
        &clips,
        range,
        &aggressive,
        &pcm_cache,
        &mix_cache,
    )
    .expect("aggressive analysis");
    let removed = |result: &core_audio::SilenceResult| {
        result
            .remove
            .iter()
            .map(|range| range.end_ms.saturating_sub(range.start_ms))
            .sum::<u64>()
    };
    assert!(removed(&aggressive) > removed(&result));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn silence_analysis_falls_back_to_energy_when_the_vad_model_is_missing() {
    let dir = temp_dir("missing-vad");
    let pcm: Vec<f32> = (0..16_000)
        .map(|index| match index / 4_000 {
            0 | 3 => 0.0,
            1 => {
                let noise = (((index as u32)
                    .wrapping_mul(1_103_515_245)
                    .wrapping_add(12_345)
                    >> 16)
                    & 0x7fff) as f32
                    / 16_384.0
                    - 1.0;
                noise * 0.00316
            }
            _ => (index as f32 * 440.0 * 2.0 * std::f32::consts::PI / 16_000.0).sin() * 0.1414,
        })
        .collect();
    let settings = core_audio::SilenceSettings::default();
    let result =
        crate::commands::analyze_with_vad_pcm(&dir, &pcm, &settings).expect("fallback analysis");
    let reference = core_audio::analyze(&pcm, &settings).expect("energy analysis");
    assert_eq!(result, reference);
    assert!(!result.threshold_fallback);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_empty_clip_map_is_rejected() {
    let dir = temp_dir("empty");
    let error = render(
        &[],
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
        &dir,
    )
    .expect_err("no clips");
    assert_eq!(error.code, "media_missing");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[ignore = "needs the private data folder with the 48 s author clip"]
fn real_waveform_and_silence_match_direct_core_audio_calls() {
    let data = crate::models::data_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    let source = data.join("audio/test-48s-m.wav");
    assert!(source.is_file(), "missing {}", source.display());
    let pcm = core_audio::decode_mono_16k(&source).expect("decode");
    let duration = (pcm.len() as u64 * 1000) / 16_000;

    let wave = crate::commands::waveform_data(&pcm, 20);
    let peaks = core_audio::peak_windows(&pcm, 16_000, 20);
    assert_eq!(wave.peaks.len(), peaks.len());
    for (reported, direct) in wave.peaks.iter().zip(peaks.iter()) {
        assert_eq!(reported.start_ms, direct.start_ms);
        assert_eq!(reported.min, direct.min);
        assert_eq!(reported.max, direct.max);
    }
    let frames = core_audio::rms_db_frames(&pcm, 16_000);
    assert_eq!(wave.db_frames.len(), frames.len());
    for (reported, direct) in wave.db_frames.iter().zip(frames.iter()) {
        assert_eq!(*reported, direct.db);
    }

    let settings = core_audio::SilenceSettings {
        threshold_db: -40.0,
        auto: true,
        remove_longer_than_ms: 200,
        keep_talks_longer_than_ms: 100,
        margin_before_ms: 60,
        margin_after_ms: 80,
        mode: core_audio::SilenceMode::Remove,
    };
    let first = core_audio::analyze(&pcm, &settings).expect("analysis");
    let second_decode = core_audio::decode_mono_16k(&source).expect("second decode");
    let second = core_audio::analyze(&second_decode, &settings).expect("second analysis");
    assert_eq!(first, second);

    let dir = temp_dir("real");
    let rendered = render(
        &[clip(&source, duration)],
        Range {
            start_ms: 0,
            end_ms: duration,
        },
        &dir,
    )
    .expect("render real clip");
    let playback = core_audio::decode_mono_16k(&rendered).expect("decode preview");
    let expected = (duration * 16) as usize;
    assert!((playback.len() as i64 - expected as i64).abs() <= 16);
    let compare = playback.len().min(pcm.len());
    let worst = playback[..compare]
        .iter()
        .zip(pcm[..compare].iter())
        .map(|(left, right)| (left - right).abs())
        .fold(0.0_f32, f32::max);
    eprintln!("playback: 48 s render, worst sample error {worst}");
    assert!(worst < 1.0 / 10_000.0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn concurrent_renders_write_distinct_files() {
    let dir = temp_dir("concurrent");
    let source = dir.join("tone.wav");
    write_sine(&source, 1);
    let out = dir.join("out");
    let clips = vec![clip(&source, 1000)];
    let range = Range {
        start_ms: 0,
        end_ms: 1000,
    };
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let clips = clips.clone();
            let out = out.clone();
            std::thread::spawn(move || render(&clips, range, &out).expect("render"))
        })
        .collect();
    let paths: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("join"))
        .collect();
    assert_ne!(paths[0], paths[1]);
    for path in &paths {
        assert!(path.is_file());
        assert_eq!(
            core_audio::decode_mono_16k(path).expect("decode").len(),
            16_000
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_playback_source_reports_media_missing() {
    let dir = temp_dir("missing");
    let missing = dir.join("gone.wav");
    let error = render(
        &[clip(&missing, 1000)],
        Range {
            start_ms: 0,
            end_ms: 1000,
        },
        &dir.join("out"),
    )
    .expect_err("missing media");
    assert_eq!(error.code, "media_missing");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn unix_playback_files_keep_owner_only_mode_after_first_render_and_overwrite() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let source = dir.join("tone.wav");
    write_sine(&source, 1);
    let out = dir.join("out");
    let clips = [clip(&source, 1000)];
    let range = Range {
        start_ms: 0,
        end_ms: 1000,
    };
    let first = render(&clips, range, &out).expect("first render");
    let first_mode = std::fs::metadata(&first)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(first_mode, 0o600);
    let second = render(&clips, range, &out).expect("second render");
    let second_mode = std::fs::metadata(&second)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(second_mode, 0o600);
    let _ = std::fs::remove_dir_all(dir);
}
