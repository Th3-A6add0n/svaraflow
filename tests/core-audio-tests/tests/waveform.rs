//! Waveform and RMS series tests.

use core_audio::{peak_windows, quiet_split, rms_db_frames, MIN_DB};

fn tone_with_gap(seconds: usize, gap_seconds: usize, gap_ms: usize) -> Vec<f32> {
    let mut pcm = vec![0.1_f32; 16_000 * seconds];
    let start = 16_000 * gap_seconds;
    let end = (start + 16 * gap_ms).min(pcm.len());
    pcm[start..end].fill(0.0);
    pcm
}

#[test]
fn quiet_split_finds_a_pause_in_the_middle() {
    let pcm = tone_with_gap(300, 150, 500);
    let split = quiet_split(&pcm, 16_000).expect("a pause near the middle");
    assert!(split >= 16_000 * 150, "split {split} is before the pause");
    assert!(
        split <= 16_000 * 150 + 8_000,
        "split {split} is after the pause"
    );
}

#[test]
fn quiet_split_needs_a_real_pause() {
    let pcm = vec![0.1_f32; 16_000 * 300];
    assert!(quiet_split(&pcm, 16_000).is_none());
}

#[test]
fn quiet_split_ignores_a_pause_at_the_edge() {
    let pcm = tone_with_gap(300, 10, 500);
    assert!(quiet_split(&pcm, 16_000).is_none());
}

#[test]
fn quiet_split_works_on_short_audio_too() {
    let pcm = tone_with_gap(10, 5, 500);
    let split = quiet_split(&pcm, 16_000).expect("a central pause");
    assert!(split >= 16_000 * 5);
    assert!(split <= 16_000 * 5 + 8_000);
}

#[test]
fn rms_is_constant_for_a_constant_signal() {
    let pcm = vec![0.5_f32; 16_000];
    let frames = rms_db_frames(&pcm, 16_000);
    assert_eq!(frames.len(), 100);
    for frame in &frames {
        assert!((frame.db - (-6.020_6)).abs() < 0.01);
        assert_eq!(frame.end_sample - frame.start_sample, 160);
    }
    assert_eq!(frames.last().expect("last frame").end_sample, 16_000);
}

#[test]
fn digital_silence_maps_to_the_floor() {
    let frames = rms_db_frames(&[0.0; 480], 48_000);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].db, MIN_DB);
}

#[test]
fn the_final_rms_frame_is_partial_and_the_series_tiles_input() {
    let pcm = vec![0.25_f32; 3_205];
    let frames = rms_db_frames(&pcm, 16_000);
    assert_eq!(frames.len(), 21);
    assert_eq!(frames.last().expect("last frame").end_sample, 3_205);
    assert_eq!(frames.last().expect("last frame").start_sample, 3_200);
}

#[test]
fn nan_and_infinite_samples_do_not_poison_the_series() {
    let mut pcm = vec![0.5_f32; 480];
    pcm[10] = f32::NAN;
    pcm[11] = f32::INFINITY;
    let frames = rms_db_frames(&pcm, 48_000);
    assert!(frames.iter().all(|frame| frame.db.is_finite()));
}

#[test]
fn empty_and_degenerate_inputs_return_empty_series() {
    assert!(rms_db_frames(&[], 16_000).is_empty());
    assert!(rms_db_frames(&[0.0; 10], 0).is_empty());
    assert!(peak_windows(&[], 16_000, 10).is_empty());
    assert!(peak_windows(&[0.0; 10], 0, 10).is_empty());
    assert!(peak_windows(&[0.0; 10], 16_000, 0).is_empty());
}

#[test]
fn peak_windows_report_min_and_max() {
    let pcm = [-0.5_f32, 0.25, 0.75, -1.0, 0.0, 0.5, 0.1, 0.2];
    let peaks = peak_windows(&pcm, 8_000, 1);
    assert_eq!(peaks.len(), 1);
    assert_eq!(peaks[0].start_ms, 0);
    assert_eq!(peaks[0].min, -1.0);
    assert_eq!(peaks[0].max, 0.75);
}

#[test]
fn peak_windows_tile_the_input_and_report_times() {
    let pcm = vec![0.1_f32; 1_600];
    let peaks = peak_windows(&pcm, 16_000, 10);
    assert_eq!(peaks.len(), 10);
    assert_eq!(peaks[0].start_ms, 0);
    assert_eq!(peaks[1].start_ms, 10);
    assert_eq!(peaks[9].start_ms, 90);
    assert!(peak_windows(&[0.1; 80], 16_000, 10).last().is_some());
}

#[test]
fn peak_windows_treat_nan_as_zero() {
    let pcm = [f32::NAN, -0.5, 0.5];
    let peaks = peak_windows(&pcm, 1_000, 1000);
    assert_eq!(peaks[0].min, -0.5);
    assert_eq!(peaks[0].max, 0.5);
}
