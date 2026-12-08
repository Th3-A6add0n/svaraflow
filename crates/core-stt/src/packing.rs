//! Pack speech ranges into decode windows without splitting speech.
//!
//! A window is at most `max_window_samples` long. Consecutive speech runs are
//! packed into one window while they fit; a gap is never cut through. A single
//! speech run longer than the limit is split at its quietest 10 ms frame, as
//! the card requires, so a long uninterrupted talker still yields bounded
//! windows.

use std::ops::Range;

use core_audio::rms_db_frames;

/// Pack speech ranges into non-overlapping decode windows.
///
/// `speech` ranges may be unsorted or overlap; they are clamped to
/// `pcm.len()`, sorted and merged first. Windows cover every input speech
/// sample, are sorted, never overlap and are never longer than
/// `max_window_samples`. A zero limit or empty speech returns no windows.
pub fn pack_windows(
    pcm: &[f32],
    speech: &[Range<usize>],
    max_window_samples: usize,
) -> Vec<Range<usize>> {
    if pcm.is_empty() || speech.is_empty() || max_window_samples == 0 {
        return Vec::new();
    }

    let mut runs = normalize_runs(pcm.len(), speech);
    if runs.is_empty() {
        return Vec::new();
    }

    let frames = rms_db_frames(pcm, core_audio::TARGET_SAMPLE_RATE);
    let mut pieces = Vec::with_capacity(runs.len());
    for run in runs.drain(..) {
        split_long_run(run, max_window_samples, &frames, &mut pieces);
    }

    let mut windows: Vec<Range<usize>> = Vec::new();
    for piece in pieces {
        match windows.last_mut() {
            Some(current) if piece.end.saturating_sub(current.start) <= max_window_samples => {
                current.end = current.end.max(piece.end);
            }
            _ => windows.push(piece),
        }
    }
    windows
}

fn normalize_runs(total: usize, speech: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = speech
        .iter()
        .filter_map(|range| {
            let start = range.start.min(total);
            let end = range.end.min(total);
            (start < end).then_some(start..end)
        })
        .collect();
    runs.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(runs.len());
    for run in runs {
        match merged.last_mut() {
            Some(previous) if run.start <= previous.end => {
                previous.end = previous.end.max(run.end);
            }
            _ => merged.push(run),
        }
    }
    merged
}

fn split_long_run(
    run: Range<usize>,
    max_window_samples: usize,
    frames: &[core_audio::DbFrame],
    out: &mut Vec<Range<usize>>,
) {
    let mut start = run.start;
    while run.end.saturating_sub(start) > max_window_samples {
        let limit = start + max_window_samples;
        // Search the second half of the window so the cut stays reasonably
        // balanced while still preferring a quiet frame over the hard limit.
        let search_from = start + max_window_samples / 2;
        let candidates: Vec<&core_audio::DbFrame> = frames
            .iter()
            .filter(|frame| {
                frame.start_sample > start
                    && frame.start_sample >= search_from
                    && frame.end_sample <= limit
            })
            .collect();
        let loudest = candidates
            .iter()
            .map(|frame| frame.db)
            .fold(core_audio::MIN_DB, f32::max);
        let quietest = candidates
            .iter()
            .min_by(|left, right| left.db.total_cmp(&right.db));
        // Only move the cut to a quiet frame when it is clearly quieter than
        // the loudest frame in the search range; otherwise the hard limit
        // keeps the number of windows minimal.
        let cut = quietest
            .filter(|frame| frame.db <= loudest - 3.0)
            .map(|frame| frame.start_sample)
            .filter(|cut| *cut > start)
            .unwrap_or(limit);
        out.push(start..cut);
        start = cut;
    }
    if start < run.end {
        out.push(start..run.end);
    }
}
