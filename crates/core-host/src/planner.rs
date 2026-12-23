//! Pure cut planner: turns clips, removal ranges, track modes and the
//! sequence timebase into a deterministic [`CutPlan`].
//!
//! No host state is touched here. The plan contains frame-aligned tick ranges,
//! per-track razor times, the pieces to remove, per-piece move deltas,
//! transition re-adds, marker moves and deletes, bounded operation batches
//! with the expected track state before each batch, the expected clip list
//! and a verifier for the host read-back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::protocol::{
    ClipInfo, CutOperation, MarkerDelete, MarkerInfo, MarkerMove, ScopeMode, Tick, TickRange,
    TrackConfig, TrackExpectation, TrackKind, TrackMode, TrackRef, TransitionInfo, TransitionReAdd,
};

/// Default cap on removal ranges in one `cut.batch` message.
pub const DEFAULT_BATCH_RANGE_LIMIT: u32 = 25;

/// Scope limitation for removal ranges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeLimit {
    /// Selected scope mode.
    pub mode: ScopeMode,
    /// Scope ranges in ticks (used by `inout` and `selected`; `entire` uses the whole timeline).
    #[serde(default)]
    pub ranges: Vec<TickRange>,
}

/// Inputs to the pure planner.
#[derive(Debug, Clone, PartialEq)]
pub struct CutPlanInput {
    /// Target sequence id.
    pub sequence_id: String,
    /// Ticks per frame read from the sequence.
    pub ticks_per_frame: u64,
    /// All clips on all tracks in ticks.
    pub clips: Vec<ClipInfo>,
    /// Every track with its locked flag and requested mode.
    pub tracks: Vec<TrackConfig>,
    /// Transitions on the sequence.
    pub transitions: Vec<TransitionInfo>,
    /// Sequence markers.
    pub markers: Vec<MarkerInfo>,
    /// Removal ranges supplied by silence analysis, in raw ticks.
    pub removals: Vec<TickRange>,
    /// Scope limiting the removal ranges.
    pub scope: ScopeLimit,
    /// Maximum removal ranges per batch (0 selects [`DEFAULT_BATCH_RANGE_LIMIT`]).
    pub batch_range_limit: u32,
}

/// One bounded batch of cut operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanBatch {
    /// Zero-based batch index.
    pub index: u32,
    /// Operations executed in order by the host.
    pub operations: Vec<CutOperation>,
    /// Track state expected before the batch runs.
    pub expected_before: Vec<TrackExpectation>,
}

/// Transitions handling plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TransitionPlan {
    /// Transitions at their old positions to remove.
    pub remove: Vec<TransitionInfo>,
    /// Mapped transitions to re-add with QE.
    pub add: Vec<TransitionReAdd>,
    /// Transitions dropped because they intersect a removed range.
    pub dropped: Vec<TransitionInfo>,
    /// Transitions that did not move and stay attached.
    pub unchanged: Vec<TransitionInfo>,
}

/// Sequence markers plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MarkerPlan {
    /// Marker moves.
    pub moves: Vec<MarkerMove>,
    /// Marker deletes (source time removed).
    pub deletes: Vec<MarkerDelete>,
}

/// The complete deterministic cut plan.
#[derive(Debug, Clone, PartialEq)]
pub struct CutPlan {
    /// Target sequence id.
    pub sequence_id: String,
    /// Frame-aligned, merged removal ranges in ticks.
    pub ranges: Vec<TickRange>,
    /// Every distinct razor tick needed on at least one active track.
    pub razor_times: Vec<Tick>,
    /// Clip pieces removed from active tracks (in original ticks).
    pub removed_pieces: Vec<ClipInfo>,
    /// Expected clips after all operations (sorted canonically).
    pub expected_clips: Vec<ClipInfo>,
    /// Expected mapped transitions after the cut.
    pub expected_transitions: Vec<TransitionInfo>,
    /// Expected markers after the cut.
    pub expected_markers: Vec<MarkerInfo>,
    /// Transition operations.
    pub transitions: TransitionPlan,
    /// Marker operations.
    pub markers: MarkerPlan,
    /// Bounded operation batches.
    pub batches: Vec<PlanBatch>,
    /// Total operation count before batching.
    pub operation_count: u32,
}

/// Canonical track sort key: video before audio, then index.
pub fn track_order(track: TrackRef) -> (u8, u32) {
    let kind = match track.kind {
        TrackKind::Video => 0,
        TrackKind::Audio => 1,
    };
    (kind, track.index)
}

fn snap(value: u64, ticks_per_frame: u64) -> u64 {
    let frames = (value + ticks_per_frame / 2) / ticks_per_frame;
    frames.saturating_mul(ticks_per_frame)
}

fn removed_before(ranges: &[TickRange], at: u64) -> u64 {
    let mut total = 0_u64;
    for range in ranges {
        if range.start.0 >= at {
            break;
        }
        let end = range.end.0.min(at);
        if end > range.start.0 {
            total += end - range.start.0;
        }
    }
    total
}

fn in_ranges(ranges: &[TickRange], start: u64, end: u64) -> bool {
    ranges
        .iter()
        .any(|range| range.start.0 < end && start < range.end.0)
}

fn effective_mode(config: &TrackConfig) -> TrackMode {
    if config.locked {
        TrackMode::Untouched
    } else {
        config.mode
    }
}

/// Sort clips into the canonical expected-list order.
pub fn sort_clips(clips: &mut [ClipInfo]) {
    clips.sort_by(|left, right| {
        track_order(left.track)
            .cmp(&track_order(right.track))
            .then_with(|| left.start.0.cmp(&right.start.0))
            .then_with(|| left.end.0.cmp(&right.end.0))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.in_point.0.cmp(&right.in_point.0))
            .then_with(|| left.out_point.0.cmp(&right.out_point.0))
            .then_with(|| left.speed.cmp(&right.speed))
            .then_with(|| left.enabled.cmp(&right.enabled))
    });
}

fn split_clip(clip: &ClipInfo, at: u64) -> (ClipInfo, ClipInfo) {
    let offset = at.saturating_sub(clip.start.0);
    let left_in = clip.in_point;
    // Host split semantics: the left out point counts back from the original
    // out point by the right piece's timeline length; the right in point is
    // the original in point plus the timeline offset. They only differ when a
    // host clip's source span differs from its timeline span (for example a
    // native Graphic).
    let left_out = Tick(
        clip.out_point
            .0
            .saturating_sub(clip.end.0.saturating_sub(at)),
    );
    let right_in = Tick(clip.in_point.0.saturating_add(offset));
    (
        ClipInfo {
            track: clip.track,
            name: clip.name.clone(),
            start: clip.start,
            end: Tick(at),
            in_point: left_in,
            out_point: left_out,
            speed: clip.speed.clone(),
            enabled: clip.enabled,
            project_item: clip.project_item.clone(),
        },
        ClipInfo {
            track: clip.track,
            name: clip.name.clone(),
            start: Tick(at),
            end: clip.end,
            in_point: right_in,
            out_point: clip.out_point,
            speed: clip.speed.clone(),
            enabled: clip.enabled,
            project_item: clip.project_item.clone(),
        },
    )
}

fn piece_from_interval(clip: &ClipInfo, start: u64, end: u64, final_start: u64) -> ClipInfo {
    let offset = start.saturating_sub(clip.start.0);
    let in_point = Tick(clip.in_point.0.saturating_add(offset));
    let length = end.saturating_sub(start);
    let out_point = if end == clip.end.0 {
        clip.out_point
    } else {
        Tick(
            clip.out_point
                .0
                .saturating_sub(clip.end.0.saturating_sub(end)),
        )
    };
    ClipInfo {
        track: clip.track,
        name: clip.name.clone(),
        start: Tick(final_start),
        end: Tick(final_start.saturating_add(length)),
        in_point,
        out_point,
        speed: clip.speed.clone(),
        enabled: clip.enabled,
        project_item: clip.project_item.clone(),
    }
}

type PendingMove = (usize, u64, u64, u64, i64);

struct TrackPieces {
    kept: Vec<ClipInfo>,
    removed: Vec<ClipInfo>,
    moves: Vec<PendingMove>,
}

fn plan_track(clips: &[ClipInfo], ranges: &[TickRange], active: bool) -> Result<TrackPieces> {
    if !active {
        return Ok(TrackPieces {
            kept: clips.to_vec(),
            removed: Vec::new(),
            moves: Vec::new(),
        });
    }
    let mut sorted_clips: Vec<&ClipInfo> = clips.iter().collect();
    sorted_clips.sort_by(|left, right| {
        left.start
            .0
            .cmp(&right.start.0)
            .then(left.end.0.cmp(&right.end.0))
    });
    let mut kept: Vec<(&ClipInfo, u64, u64)> = Vec::new();
    let mut removed = Vec::new();
    let mut moves = Vec::new();
    let range_starts: Vec<u64> = ranges.iter().map(|range| range.start.0).collect();
    let range_ends: Vec<u64> = ranges.iter().map(|range| range.end.0).collect();
    let mut range_prefix: Vec<u64> = Vec::with_capacity(ranges.len() + 1);
    range_prefix.push(0);
    for range in ranges {
        let last = *range_prefix.last().unwrap_or(&0);
        range_prefix.push(last + range.end.0.saturating_sub(range.start.0));
    }
    let removed_before_at = |at: u64| -> u64 {
        let count = range_starts.partition_point(|start| *start < at);
        if count == 0 {
            return 0;
        }
        let index = count - 1;
        let full = range_prefix[index];
        let partial = range_ends[index]
            .min(at)
            .saturating_sub(range_starts[index]);
        full.saturating_add(partial)
    };
    for clip in sorted_clips {
        let start = clip.start.0;
        let end = clip.end.0;
        if end <= start {
            continue;
        }
        let mut cursor = start;
        for range in ranges {
            if range.end.0 <= cursor {
                continue;
            }
            if range.start.0 >= end {
                break;
            }
            let cut_start = range.start.0.max(start);
            let cut_end = range.end.0.min(end);
            if cut_end <= cut_start {
                continue;
            }
            if cut_start > cursor {
                kept.push((clip, cursor, cut_start));
            }
            let offset = cut_start - start;
            let in_point = Tick(clip.in_point.0.saturating_add(offset));
            let removed_out = if cut_end == clip.end.0 {
                clip.out_point
            } else {
                Tick(
                    clip.out_point
                        .0
                        .saturating_sub(clip.end.0.saturating_sub(cut_end)),
                )
            };
            removed.push(ClipInfo {
                track: clip.track,
                name: clip.name.clone(),
                start: Tick(cut_start),
                end: Tick(cut_end),
                in_point,
                out_point: removed_out,
                speed: clip.speed.clone(),
                enabled: clip.enabled,
                project_item: clip.project_item.clone(),
            });
            cursor = cut_end;
        }
        if cursor < end {
            kept.push((clip, cursor, end));
        }
    }
    kept.sort_by_key(|(_, start, end)| (*start, *end));
    let mut kept_final = Vec::with_capacity(kept.len());
    for (clip, start, end) in kept {
        // Ripple edit: every kept piece maps through the whole timeline's
        // removed time before its start, so Follow tracks keep the same cut
        // times as Analyse tracks even where a range falls in a track gap.
        let final_start = start.saturating_sub(removed_before_at(start));
        let piece = piece_from_interval(clip, start, end, final_start);
        if final_start != start {
            let delta = final_start as i128 - start as i128;
            let delta = i64::try_from(delta)
                .map_err(|_| Error::Plan("move delta out of range".to_string()))?;
            let offset = start - clip.start.0;
            let in_point = Tick(clip.in_point.0.saturating_add(offset));
            // Move each kept piece as soon as its right boundary exists:
            // when a later range starts inside the source clip, that range's
            // batch has the boundary razor; otherwise the piece reaches the
            // clip end and can move after the latest earlier range.
            let assign_range = if end == clip.end.0 {
                ranges
                    .partition_point(|range| range.start.0 < end)
                    .checked_sub(1)
                    .ok_or_else(|| {
                        Error::Plan(format!(
                            "kept piece on {:?} [{}, {}) has a move but no earlier range",
                            clip.track, start, end
                        ))
                    })?
            } else {
                ranges
                    .binary_search_by_key(&end, |range| range.start.0)
                    .map_err(|_| {
                        Error::Plan(format!(
                            "kept piece on {:?} [{}, {}) ends outside every range start",
                            clip.track, start, end
                        ))
                    })?
            };
            moves.push((assign_range, start, end, in_point.0, delta));
        }
        kept_final.push(piece);
    }
    sort_clips(&mut kept_final);
    Ok(TrackPieces {
        kept: kept_final,
        removed,
        moves,
    })
}

type SimState = BTreeMap<(u8, u32), BTreeMap<(u64, u64), ClipInfo>>;

fn expectation_from_state(state: &SimState, track: TrackRef) -> TrackExpectation {
    let clip_count = state
        .get(&track_order(track))
        .map(|clips| clips.len() as u32)
        .unwrap_or(0);
    TrackExpectation { track, clip_count }
}

fn apply_operation(state: &mut SimState, operation: &CutOperation) -> Result<()> {
    match operation {
        CutOperation::Razor { track, at } => {
            let key = track_order(*track);
            let map = state.entry(key).or_default();
            let candidate = map
                .range(..=(at.0, u64::MAX))
                .next_back()
                .map(|((start, end), _)| (*start, *end));
            let Some((start, end)) = candidate else {
                return Ok(());
            };
            if !(start < at.0 && at.0 < end) {
                return Ok(());
            }
            let Some(clip) = map.remove(&(start, end)) else {
                return Ok(());
            };
            let (left, right) = split_clip(&clip, at.0);
            map.insert((left.start.0, left.end.0), left);
            map.insert((right.start.0, right.end.0), right);
        }
        CutOperation::Remove { track, start, end } => {
            let key = track_order(*track);
            let map = state.entry(key).or_default();
            if map.remove(&(start.0, end.0)).is_none() {
                return Err(Error::Plan(format!(
                    "planner simulation could not find remove piece on {:?} [{}, {})",
                    track, start.0, end.0
                )));
            }
        }
        CutOperation::Move {
            track,
            from_start,
            from_end,
            from_in_point,
            delta,
        } => {
            let key = track_order(*track);
            let map = state.entry(key).or_default();
            let Some(clip) = map.remove(&(from_start.0, from_end.0)) else {
                return Err(Error::Plan(format!(
                    "planner simulation could not find move piece on {:?} [{}, {})",
                    track, from_start.0, from_end.0
                )));
            };
            if clip.in_point != *from_in_point {
                return Err(Error::Plan(format!(
                    "planner simulation in-point mismatch on {:?} [{}, {})",
                    track, from_start.0, from_end.0
                )));
            }
            let new_start = i128::from(clip.start.0) + i128::from(*delta);
            let new_end = i128::from(clip.end.0) + i128::from(*delta);
            if new_start < 0 || new_end < 0 {
                return Err(Error::Plan("move produced a negative tick".to_string()));
            }
            let mut moved = clip;
            moved.start = Tick(new_start as u64);
            moved.end = Tick(new_end as u64);
            let moved_key = (moved.start.0, moved.end.0);
            if map.insert(moved_key, moved).is_some() {
                return Err(Error::Plan(
                    "move produced overlapping clip key in simulation".to_string(),
                ));
            }
        }
    }
    Ok(())
}

/// Build the deterministic cut plan.
pub fn plan_cut(input: &CutPlanInput) -> Result<CutPlan> {
    if input.ticks_per_frame == 0 {
        return Err(Error::Plan(
            "ticksPerFrame must be greater than zero".to_string(),
        ));
    }
    let mut configs: BTreeMap<(u8, u32), TrackConfig> = BTreeMap::new();
    for config in &input.tracks {
        let key = track_order(config.track);
        if configs.insert(key, config.clone()).is_some() {
            return Err(Error::Plan(format!(
                "duplicate track config for {:?}",
                config.track
            )));
        }
        if config.track.kind == TrackKind::Video && config.mode == TrackMode::Analyse {
            return Err(Error::Plan(
                "video tracks support follow or untouched only".to_string(),
            ));
        }
    }
    let analyse_tracks = configs
        .values()
        .filter(|config| {
            config.track.kind == TrackKind::Audio
                && !config.locked
                && config.mode == TrackMode::Analyse
        })
        .count();
    if analyse_tracks == 0 {
        return Err(Error::Plan(
            "at least one unlocked audio track must be analyse".to_string(),
        ));
    }
    let timeline_end = input.clips.iter().map(|clip| clip.end.0).max().unwrap_or(0);

    // Clip removal ranges to the scope, the timeline end and frame alignment.
    let mut effective: Vec<TickRange> = Vec::new();
    for removal in &input.removals {
        if removal.end.0 <= removal.start.0 {
            continue;
        }
        let mut pieces = vec![*removal];
        if input.scope.mode != ScopeMode::Entire {
            let mut clipped = Vec::new();
            for piece in pieces {
                for scope in &input.scope.ranges {
                    let start = piece.start.0.max(scope.start.0);
                    let end = piece.end.0.min(scope.end.0);
                    if end > start {
                        clipped.push(TickRange {
                            start: Tick(start),
                            end: Tick(end),
                        });
                    }
                }
            }
            pieces = clipped;
        }
        for piece in pieces {
            let start = snap(piece.start.0.min(timeline_end), input.ticks_per_frame);
            let end = snap(piece.end.0.min(timeline_end), input.ticks_per_frame);
            if end > start {
                effective.push(TickRange {
                    start: Tick(start),
                    end: Tick(end),
                });
            }
        }
    }
    effective.sort_by_key(|range| (range.start.0, range.end.0));
    let mut ranges: Vec<TickRange> = Vec::new();
    for range in effective {
        if let Some(last) = ranges.last_mut() {
            if range.start.0 <= last.end.0 {
                last.end = Tick(last.end.0.max(range.end.0));
                continue;
            }
        }
        ranges.push(range);
    }

    // Active tracks and their per-track razor times.
    let mut active: BTreeMap<(u8, u32), bool> = BTreeMap::new();
    for (key, config) in &configs {
        active.insert(*key, effective_mode(config) != TrackMode::Untouched);
    }
    let mut clips_by_track: BTreeMap<(u8, u32), Vec<ClipInfo>> = BTreeMap::new();
    for clip in &input.clips {
        if !configs.contains_key(&track_order(clip.track)) {
            return Err(Error::Plan(format!(
                "clip on track {:?} has no track configuration",
                clip.track
            )));
        }
        clips_by_track
            .entry(track_order(clip.track))
            .or_default()
            .push(clip.clone());
    }
    let track_list: Vec<TrackRef> = configs
        .keys()
        .map(|(kind, index)| TrackRef {
            kind: if *kind == 0 {
                TrackKind::Video
            } else {
                TrackKind::Audio
            },
            index: *index,
        })
        .collect();

    let mut track_results: BTreeMap<(u8, u32), TrackPieces> = BTreeMap::new();
    let mut razor_ops_by_time: BTreeMap<u64, Vec<TrackRef>> = BTreeMap::new();
    for track in &track_list {
        let key = track_order(*track);
        let is_active = active.get(&key).copied().unwrap_or(false);
        let track_clips = clips_by_track.get(&key).cloned().unwrap_or_default();
        let result = plan_track(&track_clips, &ranges, is_active)?;
        if is_active {
            for range in &ranges {
                for at in [range.start.0, range.end.0] {
                    if at == 0 || at >= timeline_end {
                        continue;
                    }
                    let needed = track_clips
                        .iter()
                        .any(|clip| clip.start.0 < at && at < clip.end.0);
                    if needed {
                        let entry = razor_ops_by_time.entry(at).or_default();
                        if !entry.contains(track) {
                            entry.push(*track);
                        }
                    }
                }
            }
        }
        track_results.insert(key, result);
    }
    let razor_times: Vec<Tick> = razor_ops_by_time.keys().copied().map(Tick).collect();

    let range_index_for_point = |at: u64| -> Option<usize> {
        let index = ranges.partition_point(|range| range.end.0 < at);
        ranges
            .get(index)
            .filter(|range| range.start.0 <= at && at <= range.end.0)
            .map(|_| index)
    };
    let range_index_for_piece = |piece: &ClipInfo| -> Option<usize> {
        let index = ranges.partition_point(|range| range.end.0 < piece.start.0);
        ranges
            .get(index)
            .filter(|range| range.start.0 <= piece.start.0 && piece.end.0 <= range.end.0)
            .map(|_| index)
    };

    // Group razor and remove operations by removal range. Each range chunk
    // becomes one bounded host eval. Gap-close moves join the earliest chunk
    // whose right boundary exists (left-to-right order inside the batch), so
    // deferred cleanup is not concentrated in the final eval.
    let mut razor_ops_by_range: Vec<Vec<CutOperation>> = vec![Vec::new(); ranges.len()];
    for (at, tracks) in razor_ops_by_time.iter().rev() {
        let index = range_index_for_point(*at).ok_or_else(|| {
            Error::Plan(format!("razor tick {} is outside every removal range", at))
        })?;
        for track in tracks {
            razor_ops_by_range[index].push(CutOperation::Razor {
                track: *track,
                at: Tick(*at),
            });
        }
    }
    let mut removes: Vec<&ClipInfo> = track_results
        .values()
        .flat_map(|result| result.removed.iter())
        .collect();
    removes.sort_by(|left, right| {
        right
            .start
            .0
            .cmp(&left.start.0)
            .then(track_order(left.track).cmp(&track_order(right.track)))
            .then(right.end.0.cmp(&left.end.0))
    });
    let mut remove_ops_by_range: Vec<Vec<CutOperation>> = vec![Vec::new(); ranges.len()];
    let mut removed_pieces = Vec::new();
    for piece in removes {
        let index = range_index_for_piece(piece).ok_or_else(|| {
            Error::Plan(format!(
                "removed piece on {:?} [{}, {}) is outside every removal range",
                piece.track, piece.start.0, piece.end.0
            ))
        })?;
        remove_ops_by_range[index].push(CutOperation::Remove {
            track: piece.track,
            start: piece.start,
            end: piece.end,
        });
        removed_pieces.push(piece.clone());
    }
    type ChunkMove = (TrackRef, u64, u64, u64, i64);
    let mut moves_by_range: Vec<Vec<ChunkMove>> = vec![Vec::new(); ranges.len()];
    let mut move_count = 0_usize;
    for (key, result) in &track_results {
        let track = TrackRef {
            kind: if key.0 == 0 {
                TrackKind::Video
            } else {
                TrackKind::Audio
            },
            index: key.1,
        };
        for (range_index, start, end, in_point, delta) in &result.moves {
            moves_by_range
                .get_mut(*range_index)
                .ok_or_else(|| Error::Plan("move assigned outside ranges".to_string()))?
                .push((track, *start, *end, *in_point, *delta));
            move_count += 1;
        }
    }
    let operation_count = (razor_ops_by_range.iter().map(Vec::len).sum::<usize>()
        + remove_ops_by_range.iter().map(Vec::len).sum::<usize>()
        + move_count) as u32;

    let mut expected_clips: Vec<ClipInfo> = track_results
        .values()
        .flat_map(|result| result.kept.iter().cloned())
        .collect();
    sort_clips(&mut expected_clips);

    // Batch by ranges and simulate the expected track clip counts before
    // every batch. Razor/remove work and the newly bounded gap-close moves
    // share each range-chunk batch; each piece moves once, in original-start
    // order, so moves never collide with pieces not yet moved.
    let range_limit = if input.batch_range_limit == 0 {
        DEFAULT_BATCH_RANGE_LIMIT as usize
    } else {
        input.batch_range_limit as usize
    }
    .max(1);
    let mut batches = Vec::new();
    let mut simulation: SimState = BTreeMap::new();
    for clip in &input.clips {
        let map = simulation.entry(track_order(clip.track)).or_default();
        if map
            .insert((clip.start.0, clip.end.0), clip.clone())
            .is_some()
        {
            return Err(Error::Plan(format!(
                "two clips share the same span on {:?}",
                clip.track
            )));
        }
    }
    let mut range_start = 0usize;
    let mut batch_index = 0u32;
    while range_start < ranges.len() {
        let range_end = (range_start + range_limit).min(ranges.len());
        let mut batch_operations: Vec<CutOperation> = Vec::new();
        for index in (range_start..range_end).rev() {
            batch_operations.extend(std::mem::take(&mut razor_ops_by_range[index]));
        }
        for index in (range_start..range_end).rev() {
            batch_operations.extend(std::mem::take(&mut remove_ops_by_range[index]));
        }
        let mut chunk_moves = Vec::new();
        for moves in &mut moves_by_range[range_start..range_end] {
            chunk_moves.extend(std::mem::take(moves));
        }
        chunk_moves.sort_by_key(|(track, start, end, in_point, _)| {
            (track_order(*track), *start, *end, *in_point)
        });
        for (track, start, end, in_point, delta) in chunk_moves {
            batch_operations.push(CutOperation::Move {
                track,
                from_start: Tick(start),
                from_end: Tick(end),
                from_in_point: Tick(in_point),
                delta,
            });
        }
        if !batch_operations.is_empty() {
            let mut touched: Vec<TrackRef> = Vec::new();
            for operation in &batch_operations {
                let track = match operation {
                    CutOperation::Razor { track, .. }
                    | CutOperation::Remove { track, .. }
                    | CutOperation::Move { track, .. } => *track,
                };
                if !touched.contains(&track) {
                    touched.push(track);
                }
            }
            touched.sort_by_key(|track| track_order(*track));
            let expected_before = touched
                .iter()
                .map(|track| expectation_from_state(&simulation, *track))
                .collect();
            for operation in &batch_operations {
                apply_operation(&mut simulation, operation)?;
            }
            batches.push(PlanBatch {
                index: batch_index,
                operations: batch_operations,
                expected_before,
            });
            batch_index += 1;
        }
        range_start = range_end;
    }
    let mut expected_from_simulation: Vec<ClipInfo> = simulation
        .values()
        .flat_map(|map| map.values().cloned())
        .collect();
    sort_clips(&mut expected_from_simulation);
    if expected_from_simulation != expected_clips {
        let first = expected_clips
            .iter()
            .zip(expected_from_simulation.iter())
            .position(|(left, right)| left != right);
        let detail = first
            .map(|index| {
                format!(
                    " at {index}: expected {:?} got {:?}",
                    expected_clips[index], expected_from_simulation[index]
                )
            })
            .unwrap_or_else(|| {
                format!(
                    " (lengths {} vs {})",
                    expected_clips.len(),
                    expected_from_simulation.len()
                )
            });
        return Err(Error::Plan(format!(
            "planner simulation disagrees with the expected clip list{detail}"
        )));
    }

    // Transitions.
    let mut transitions = TransitionPlan::default();
    let mut expected_transitions = Vec::new();
    for transition in &input.transitions {
        if in_ranges(&ranges, transition.start.0, transition.end.0) {
            transitions.dropped.push(transition.clone());
            transitions.remove.push(transition.clone());
            continue;
        }
        let mapped_start = transition.start.0 - removed_before(&ranges, transition.start.0);
        let mapped_end = transition.end.0 - removed_before(&ranges, transition.end.0);
        let mapped = TransitionInfo {
            track: transition.track,
            name: transition.name.clone(),
            start: Tick(mapped_start),
            end: Tick(mapped_end),
        };
        if mapped_start != transition.start.0 || mapped_end != transition.end.0 {
            transitions.remove.push(transition.clone());
            transitions.add.push(TransitionReAdd {
                track: transition.track,
                name: transition.name.clone(),
                start: Tick(mapped_start),
                end: Tick(mapped_end),
                target_start: Tick(mapped_end),
            });
        } else {
            transitions.unchanged.push(transition.clone());
        }
        expected_transitions.push(mapped);
    }
    expected_transitions.sort_by(|left, right| {
        (
            track_order(left.track),
            left.start.0,
            left.end.0,
            left.name.clone(),
        )
            .cmp(&(
                track_order(right.track),
                right.start.0,
                right.end.0,
                right.name.clone(),
            ))
    });

    // Sequence markers.
    let mut marker_plan = MarkerPlan::default();
    let mut expected_markers = Vec::new();
    for marker in &input.markers {
        let at = marker.start.0;
        if ranges
            .iter()
            .any(|range| range.start.0 <= at && at < range.end.0)
        {
            marker_plan.deletes.push(MarkerDelete {
                name: marker.name.clone(),
                comments: marker.comments.clone(),
                from: marker.start,
            });
            continue;
        }
        let mapped = at - removed_before(&ranges, at);
        if mapped != at {
            marker_plan.moves.push(MarkerMove {
                name: marker.name.clone(),
                comments: marker.comments.clone(),
                from: marker.start,
                to: Tick(mapped),
            });
        }
        expected_markers.push(MarkerInfo {
            name: marker.name.clone(),
            comments: marker.comments.clone(),
            start: Tick(mapped),
        });
    }
    expected_markers.sort_by(|left, right| {
        (left.start.0, left.name.clone(), left.comments.clone()).cmp(&(
            right.start.0,
            right.name.clone(),
            right.comments.clone(),
        ))
    });

    Ok(CutPlan {
        sequence_id: input.sequence_id.clone(),
        ranges,
        razor_times,
        removed_pieces,
        expected_clips,
        expected_transitions,
        expected_markers,
        transitions,
        markers: marker_plan,
        batches,
        operation_count,
    })
}

/// One expected-vs-actual clip difference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipDiff {
    /// Expected row when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<ClipInfo>,
    /// Actual row when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual: Option<ClipInfo>,
}

/// Result of comparing a host clip read-back with the expected list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipVerification {
    /// True when every row matches exactly.
    pub passed: bool,
    /// Number of expected clips.
    pub expected_count: usize,
    /// Number of clips the host returned.
    pub actual_count: usize,
    /// Number of differing rows or extra/missing rows.
    pub difference_count: usize,
    /// First differences (capped for compact reports).
    pub sample_diffs: Vec<ClipDiff>,
}

/// Compare host clips with the expected list; rows match on all fields.
pub fn verify_clips(expected: &[ClipInfo], actual: &[ClipInfo]) -> ClipVerification {
    let mut expected_sorted = expected.to_vec();
    let mut actual_sorted = actual.to_vec();
    sort_clips(&mut expected_sorted);
    sort_clips(&mut actual_sorted);
    let mut diffs: Vec<ClipDiff> = Vec::new();
    let mut difference_count = 0_usize;
    let max_index = expected_sorted.len().max(actual_sorted.len());
    for index in 0..max_index {
        let left = expected_sorted.get(index);
        let right = actual_sorted.get(index);
        if left != right {
            difference_count += 1;
            if diffs.len() < 25 {
                diffs.push(ClipDiff {
                    expected: left.cloned(),
                    actual: right.cloned(),
                });
            }
        }
    }
    ClipVerification {
        passed: difference_count == 0,
        expected_count: expected_sorted.len(),
        actual_count: actual_sorted.len(),
        difference_count,
        sample_diffs: diffs,
    }
}
