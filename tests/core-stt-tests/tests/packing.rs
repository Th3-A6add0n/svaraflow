//! Window packing tests: speech never splits unless a run is longer than the
//! limit, and then only at the quietest frame.

#![allow(clippy::single_range_in_vec_init)]

use core_audio::TARGET_SAMPLE_RATE;
use core_stt::pack_windows;

const SECOND: usize = TARGET_SAMPLE_RATE as usize;

#[test]
fn short_bursts_pack_into_one_window() {
    let pcm = vec![0.1f32; 10 * SECOND];
    let windows = pack_windows(
        &pcm,
        &[SECOND..2 * SECOND, 5 * SECOND..6 * SECOND],
        30 * SECOND,
    );
    assert_eq!(windows, vec![SECOND..6 * SECOND]);
}

#[test]
fn bursts_that_do_not_fit_make_separate_windows() {
    let pcm = vec![0.1f32; 60 * SECOND];
    let windows = pack_windows(
        &pcm,
        &[SECOND..2 * SECOND, 40 * SECOND..41 * SECOND],
        30 * SECOND,
    );
    assert_eq!(windows, vec![SECOND..2 * SECOND, 40 * SECOND..41 * SECOND]);
}

#[test]
fn long_speech_is_cut_at_the_quietest_frame() {
    let mut pcm = vec![0.1f32; 40 * SECOND];
    let quiet = 25 * SECOND;
    pcm[quiet..quiet + 160].fill(0.0);
    let windows = pack_windows(&pcm, &[0..40 * SECOND], 30 * SECOND);
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0], 0..quiet);
    assert_eq!(windows[1], quiet..40 * SECOND);
    assert!(windows.iter().all(|window| window.len() <= 30 * SECOND));
}

#[test]
fn a_long_run_without_quiet_frames_is_cut_at_the_limit() {
    let pcm = vec![0.1f32; 60 * SECOND];
    let windows = pack_windows(&pcm, &[0..60 * SECOND], 30 * SECOND);
    assert_eq!(windows, vec![0..30 * SECOND, 30 * SECOND..60 * SECOND]);
}

#[test]
fn indic_windows_stay_under_fifteen_seconds() {
    let pcm = vec![0.1f32; 20 * SECOND];
    let windows = pack_windows(&pcm, &[0..20 * SECOND], 15 * SECOND);
    assert_eq!(windows.len(), 2);
    assert!(windows.iter().all(|window| window.len() <= 15 * SECOND));
}

#[test]
fn unsorted_and_overlapping_ranges_are_normalised() {
    let pcm = vec![0.1f32; 20 * SECOND];
    let windows = pack_windows(
        &pcm,
        &[
            5 * SECOND..8 * SECOND,
            SECOND..3 * SECOND,
            2 * SECOND..4 * SECOND,
        ],
        30 * SECOND,
    );
    assert_eq!(windows, vec![SECOND..8 * SECOND]);
}

#[test]
fn empty_or_out_of_range_speech_yields_no_windows() {
    let pcm = vec![0.1f32; SECOND];
    assert!(pack_windows(&pcm, &[], 30 * SECOND).is_empty());
    assert!(pack_windows(&pcm, &[SECOND..2 * SECOND], 30 * SECOND).is_empty());
    assert!(pack_windows(&pcm, &[0..SECOND], 0).is_empty());
}
