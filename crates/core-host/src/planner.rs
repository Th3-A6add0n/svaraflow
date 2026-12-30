//! Pure cut planner: turns clips, removal ranges, track modes and the
//! sequence timebase into a deterministic [`CutPlan`].
//!
//! No host state is touched here. The plan contains frame-aligned tick ranges,
//! per-track razor times, the pieces to remove, per-piece move deltas,
//! transition re-adds, marker moves and deletes, bounded operation batches
//! with the expected track state before each batch, the expected clip list
//! and a verifier for the host read-back.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::protocol::{
    ClipInfo, CutOperation, MarkerDelete, MarkerInfo, MarkerMove, ScopeMode, Tick, TickRange,
    TrackConfig, TrackExpectation, TrackKind, TrackMode, TrackRef, TransitionInfo, TransitionReAdd,
    UxpCloneItem, UxpCutTransaction, UxpMoveItem, UxpRemoveItem, UxpSetEndItem, UxpSetInItem,
    UxpSetOutItem, TICKS_PER_SECOND,
};

/// Maximum cap on removal ranges in one `cut.batch` message.
pub const DEFAULT_BATCH_RANGE_LIMIT: u32 = 25;

/// Maximum UXP actions in one transaction.
pub const UXP_CUT_ACTION_LIMIT: u32 = 100;

/// Maximum clones from one source clip in one UXP transaction.
const UXP_CLONE_GROUP_LIMIT: usize = 10;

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

/// One bounded UXP clone/trim/move transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UxpPlanBatch {
    /// Zero-based UXP batch index.
    pub index: u32,
    /// Number of actions executed in the transaction.
    pub action_count: u32,
    /// Track clip count expected before the transaction.
    pub expected_before: Vec<TrackExpectation>,
    /// Homogeneous transaction payload.
    pub transaction: UxpCutTransaction,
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

/// One bounded stable-CEP extract batch: sequence-wide Mark In / Mark Out /
/// QE Extract ranges in execution order (back to front), on active tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractBatch {
    /// Zero-based batch index.
    pub index: u32,
    /// Removal ranges to extract in order (back to front).
    pub ranges: Vec<TickRange>,
    /// Active track state expected before the batch runs.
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
    /// Bounded CEP razor/remove/move operation batches (legacy planner path).
    pub batches: Vec<PlanBatch>,
    /// Total CEP operation count before batching.
    pub operation_count: u32,
    /// Bounded stable-CEP Mark In / Mark Out / Extract batches (E0 winner).
    pub extract_batches: Vec<ExtractBatch>,
    /// Total extract steps (`3 * ranges.len()`: Mark In, Mark Out, extract).
    pub extract_operation_count: u32,
    /// Bounded UXP clone/trim/move batches (mitigation (a)).
    pub uxp_batches: Vec<UxpPlanBatch>,
    /// Total UXP actions before batching.
    pub uxp_action_count: u32,
    /// Original clips kept as their first kept piece.
    pub uxp_kept_originals: u32,
    /// Extra kept pieces cloned from their original clip.
    pub uxp_cloned_pieces: u32,
    /// Original clips fully inside removed ranges and removed.
    pub uxp_removed_originals: u32,
    /// Scratch timeline base tick for clones.
    pub uxp_scratch_base: Tick,
    /// Scratch spacing tick between cloned pieces on one track.
    pub uxp_scratch_spacing: Tick,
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

// Host split semantics: the left out point counts back from the original out
// point by the right piece's timeline length; the right in point is the
// original in point plus the timeline offset. They only differ when a host
// clip's source span differs from its timeline span (for example a native
// Graphic).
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

#[derive(Debug, Clone)]
struct KeptSegment {
    original_start: u64,
    original_end: u64,
    original_in: u64,
    original_out: u64,
    from: u64,
    to: u64,
    layout_start: u64,
    first: bool,
}

struct TrackPieces {
    kept: Vec<ClipInfo>,
    removed: Vec<ClipInfo>,
    moves: Vec<PendingMove>,
    segments: Vec<KeptSegment>,
    fully_removed: Vec<(u64, u64)>,
}

fn plan_track(clips: &[ClipInfo], ranges: &[TickRange], active: bool) -> Result<TrackPieces> {
    if !active {
        return Ok(TrackPieces {
            kept: clips.to_vec(),
            removed: Vec::new(),
            moves: Vec::new(),
            segments: Vec::new(),
            fully_removed: Vec::new(),
        });
    }
    let mut sorted_clips: Vec<&ClipInfo> = clips.iter().collect();
    sorted_clips.sort_by(|left, right| {
        left.start
            .0
            .cmp(&right.start.0)
            .then(left.end.0.cmp(&right.end.0))
    });
    let originals: Vec<(u64, u64)> = sorted_clips
        .iter()
        .map(|clip| (clip.start.0, clip.end.0))
        .collect();
    let mut seen_kept = vec![false; sorted_clips.len()];
    let mut kept: Vec<(&ClipInfo, usize, u64, u64)> = Vec::new();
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
    for (clip_index, clip) in sorted_clips.into_iter().enumerate() {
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
                kept.push((clip, clip_index, cursor, cut_start));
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
            kept.push((clip, clip_index, cursor, end));
        }
    }
    kept.sort_by_key(|(_, _, start, end)| (*start, *end));
    let mut kept_final = Vec::with_capacity(kept.len());
    let mut segments = Vec::with_capacity(kept.len());
    for (clip, clip_index, start, end) in kept {
        // Ripple edit: every kept piece maps through the whole timeline's
        // removed time before its start, so Follow tracks keep the same cut
        // times as Analyse tracks even where a range falls in a track gap.
        let final_start = start.saturating_sub(removed_before_at(start));
        let first = !seen_kept[clip_index];
        if first {
            seen_kept[clip_index] = true;
        }
        segments.push(KeptSegment {
            original_start: clip.start.0,
            original_end: clip.end.0,
            original_in: clip.in_point.0,
            original_out: clip.out_point.0,
            from: start,
            to: end,
            layout_start: final_start,
            first,
        });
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
    let fully_removed = originals
        .iter()
        .enumerate()
        .filter(|(index, (start, end))| end > start && !seen_kept[*index])
        .map(|(_, span)| *span)
        .collect();
    Ok(TrackPieces {
        kept: kept_final,
        removed,
        moves,
        segments,
        fully_removed,
    })
}

fn signed_delta(target: u64, current: u64) -> Result<i64> {
    let delta = target as i128 - current as i128;
    i64::try_from(delta).map_err(|_| Error::Plan("UXP move delta out of range".to_string()))
}

fn uxp_transaction_actions(transaction: &UxpCutTransaction) -> usize {
    match transaction {
        UxpCutTransaction::Clone { items, .. } => items.len(),
        UxpCutTransaction::RemoveOriginals { items, .. } => items.len(),
        UxpCutTransaction::SetEnd { items, .. } => items.len(),
        UxpCutTransaction::SetOut { items, .. } => items.len(),
        UxpCutTransaction::SetIn { items, .. } => items.len(),
        UxpCutTransaction::Move { items, .. } => items.len(),
    }
}

fn push_uxp_transaction(
    batches: &mut Vec<UxpPlanBatch>,
    action_count: &mut u32,
    track: TrackRef,
    clip_count: u32,
    transaction: UxpCutTransaction,
) -> Result<usize> {
    let actions = uxp_transaction_actions(&transaction);
    if actions == 0 || actions > UXP_CUT_ACTION_LIMIT as usize {
        return Err(Error::Plan(format!(
            "UXP cut batch has {actions} actions (allowed 1..={UXP_CUT_ACTION_LIMIT})"
        )));
    }
    let index = batches.len() as u32;
    let expected_before = vec![TrackExpectation {
        track,
        clip_count,
        first_start: None,
        last_end: None,
    }];
    batches.push(UxpPlanBatch {
        index,
        action_count: actions as u32,
        expected_before,
        transaction,
    });
    *action_count = action_count
        .checked_add(actions as u32)
        .ok_or_else(|| Error::Plan("UXP action count overflow".to_string()))?;
    Ok(actions)
}

fn push_uxp_item_chunks<T>(
    mut items: Vec<T>,
    batches: &mut Vec<UxpPlanBatch>,
    action_count: &mut u32,
    track: TrackRef,
    clip_count: u32,
    make: impl Fn(Vec<T>) -> UxpCutTransaction,
) -> Result<()> {
    let limit = UXP_CUT_ACTION_LIMIT as usize;
    while !items.is_empty() {
        let take = items.len().min(limit);
        let chunk: Vec<T> = items.drain(..take).collect();
        push_uxp_transaction(batches, action_count, track, clip_count, make(chunk))?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct UxpSimClip {
    start: u64,
    end: u64,
    in_point: u64,
    out_point: u64,
}

fn uxp_transaction_track(transaction: &UxpCutTransaction) -> TrackRef {
    match transaction {
        UxpCutTransaction::Clone { track, .. }
        | UxpCutTransaction::RemoveOriginals { track, .. }
        | UxpCutTransaction::SetEnd { track, .. }
        | UxpCutTransaction::SetOut { track, .. }
        | UxpCutTransaction::SetIn { track, .. }
        | UxpCutTransaction::Move { track, .. } => *track,
    }
}

#[derive(Default)]
struct U64Hasher(u64);

impl Hasher for U64Hasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }

    fn write_u64(&mut self, value: u64) {
        let mut mixed = value.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        mixed ^= mixed >> 32;
        self.0 = mixed;
    }
}

type SimMap = HashMap<u64, UxpSimClip, BuildHasherDefault<U64Hasher>>;

#[derive(Default)]
struct UxpSimState {
    clips: SimMap,
    first_start: Option<u64>,
    last_end: Option<u64>,
}

impl UxpSimState {
    fn from_clips(clips: &[ClipInfo]) -> Self {
        let mut state = Self::default();
        for clip in clips {
            let row = UxpSimClip {
                start: clip.start.0,
                end: clip.end.0,
                in_point: clip.in_point.0,
                out_point: clip.out_point.0,
            };
            state.clips.insert(row.start, row);
            state.first_start = Some(match state.first_start {
                Some(current) => current.min(row.start),
                None => row.start,
            });
            state.last_end = Some(match state.last_end {
                Some(current) => current.max(row.end),
                None => row.end,
            });
        }
        state
    }

    fn recompute_span(&mut self) {
        self.first_start = self.clips.keys().min().copied();
        self.last_end = self.clips.values().map(|clip| clip.end).max();
    }

    fn note_removed(
        &mut self,
        old_start: u64,
        old_end: u64,
        first_changed: &mut bool,
        last_changed: &mut bool,
    ) {
        if self.first_start == Some(old_start) {
            *first_changed = true;
        }
        if self.last_end == Some(old_end) {
            *last_changed = true;
        }
    }

    fn apply(&mut self, transaction: &UxpCutTransaction) {
        let mut first_changed = false;
        let mut last_changed = false;
        match transaction {
            UxpCutTransaction::Clone { items, .. } => {
                for item in items {
                    if let Some(source) = self.clips.get(&item.source_start.0).copied() {
                        let length = source.end.saturating_sub(source.start);
                        let mut clone = source;
                        clone.start = item.scratch_start.0;
                        clone.end = item.scratch_start.0.saturating_add(length);
                        self.first_start = Some(match self.first_start {
                            Some(current) => current.min(clone.start),
                            None => clone.start,
                        });
                        self.last_end = Some(match self.last_end {
                            Some(current) => current.max(clone.end),
                            None => clone.end,
                        });
                        self.clips.insert(clone.start, clone);
                    }
                }
            }
            UxpCutTransaction::RemoveOriginals { items, .. } => {
                for item in items {
                    if self
                        .clips
                        .get(&item.start.0)
                        .is_some_and(|clip| clip.end == item.end.0)
                    {
                        if let Some(removed) = self.clips.remove(&item.start.0) {
                            self.note_removed(
                                removed.start,
                                removed.end,
                                &mut first_changed,
                                &mut last_changed,
                            );
                        }
                    }
                }
            }
            UxpCutTransaction::SetEnd { items, .. } => {
                for item in items {
                    if let Some(clip) = self.clips.get_mut(&item.clip_start.0) {
                        let old_end = clip.end;
                        clip.end = item.end.0;
                        if self.last_end == Some(old_end) && clip.end < old_end {
                            last_changed = true;
                        }
                    }
                }
            }
            UxpCutTransaction::SetOut { items, .. } => {
                for item in items {
                    if let Some(clip) = self.clips.get_mut(&item.clip_start.0) {
                        let old_end = clip.end;
                        clip.out_point = item.out_point.0;
                        let length = clip.out_point.saturating_sub(clip.in_point);
                        clip.end = clip.start.saturating_add(length);
                        if self.last_end == Some(old_end) && clip.end < old_end {
                            last_changed = true;
                        }
                    }
                }
            }
            UxpCutTransaction::SetIn { items, .. } => {
                for item in items {
                    if let Some(mut clip) = self.clips.remove(&item.clip_start.0) {
                        let old_start = clip.start;
                        let delta = item.in_point.0 as i128 - clip.in_point as i128;
                        clip.start = (clip.start as i128 + delta).max(0) as u64;
                        clip.in_point = item.in_point.0;
                        if self.first_start == Some(old_start)
                            || self.first_start.is_some_and(|first| clip.start < first)
                        {
                            first_changed = true;
                        }
                        self.clips.insert(clip.start, clip);
                    }
                }
            }
            UxpCutTransaction::Move { items, .. } => {
                for item in items {
                    if let Some(mut clip) = self.clips.remove(&item.clip_start.0) {
                        let old_start = clip.start;
                        let old_end = clip.end;
                        let delta = item.delta as i128;
                        clip.start = (clip.start as i128 + delta).max(0) as u64;
                        clip.end = (clip.end as i128 + delta).max(0) as u64;
                        if self.first_start == Some(old_start)
                            || self.first_start.is_some_and(|first| clip.start < first)
                        {
                            first_changed = true;
                        }
                        if self.last_end == Some(old_end)
                            || self.last_end.is_some_and(|last| clip.end > last)
                        {
                            last_changed = true;
                        }
                        self.clips.insert(clip.start, clip);
                    }
                }
            }
        }
        if first_changed || last_changed {
            self.recompute_span();
        }
    }
}

fn fill_uxp_expectations(
    batches: &mut [UxpPlanBatch],
    clips_by_track: &BTreeMap<(u8, u32), Vec<ClipInfo>>,
) {
    let mut sims: BTreeMap<(u8, u32), UxpSimState> = clips_by_track
        .iter()
        .map(|(key, clips)| (*key, UxpSimState::from_clips(clips)))
        .collect();
    for batch in batches.iter_mut() {
        let track = uxp_transaction_track(&batch.transaction);
        let key = track_order(track);
        let sim = sims.entry(key).or_default();
        let count = sim.clips.len() as u32;
        let first_start = sim.first_start.map(Tick);
        let last_end = sim.last_end.map(Tick);
        for expectation in batch.expected_before.iter_mut() {
            if expectation.track == track {
                expectation.clip_count = count;
                expectation.first_start = first_start;
                expectation.last_end = last_end;
            }
        }
        sim.apply(&batch.transaction);
    }
}

struct UxpBuild {
    batches: Vec<UxpPlanBatch>,
    action_count: u32,
    kept_originals: u32,
    cloned_pieces: u32,
    removed_originals: u32,
    scratch_base: Tick,
    scratch_spacing: Tick,
}

fn ceil_to_frame_ticks(ticks: u64, ticks_per_frame: u64) -> u64 {
    let rounded = ticks.saturating_add(ticks_per_frame.saturating_sub(1));
    (rounded / ticks_per_frame).saturating_mul(ticks_per_frame)
}

fn build_uxp_plan(
    input: &CutPlanInput,
    track_list: &[TrackRef],
    active: &BTreeMap<(u8, u32), bool>,
    clips_by_track: &BTreeMap<(u8, u32), Vec<ClipInfo>>,
    track_results: &BTreeMap<(u8, u32), TrackPieces>,
) -> Result<UxpBuild> {
    let tpf = input.ticks_per_frame;
    let timeline_end = input.clips.iter().map(|clip| clip.end.0).max().unwrap_or(0);
    let max_duration = input
        .clips
        .iter()
        .map(|clip| clip.end.0.saturating_sub(clip.start.0))
        .max()
        .unwrap_or(0);
    // Scratch positions stay past the timeline end and one clip duration apart,
    // rounded up to frame boundaries like the host edit positions.
    let scratch_base = ceil_to_frame_ticks(
        timeline_end.saturating_add(60_u64.saturating_mul(TICKS_PER_SECOND)),
        tpf,
    );
    let scratch_spacing =
        ceil_to_frame_ticks(max_duration.saturating_add(TICKS_PER_SECOND), tpf).max(tpf);

    let mut batches: Vec<UxpPlanBatch> = Vec::new();
    let mut action_count = 0_u32;
    let mut kept_originals = 0_u32;
    let mut cloned_pieces = 0_u32;
    let mut removed_originals = 0_u32;

    for track in track_list {
        let key = track_order(*track);
        if !active.get(&key).copied().unwrap_or(false) {
            continue;
        }
        let result = track_results
            .get(&key)
            .ok_or_else(|| Error::Plan(format!("missing track plan for {track:?}")))?;
        if result.segments.is_empty() && result.fully_removed.is_empty() {
            continue;
        }
        let mut track_count = clips_by_track
            .get(&key)
            .map(|clips| clips.len())
            .unwrap_or(0) as u32;

        let mut ordered: Vec<(KeptSegment, u64)> = result
            .segments
            .iter()
            .cloned()
            .map(|segment| (segment, 0_u64))
            .collect();
        ordered.sort_by_key(|(segment, _)| {
            (
                segment.layout_start,
                segment
                    .layout_start
                    .saturating_add(segment.to.saturating_sub(segment.from)),
                segment.original_start,
                segment.from,
            )
        });
        for (index, slot) in ordered.iter_mut().enumerate() {
            let offset = (index as u64)
                .checked_mul(scratch_spacing)
                .ok_or_else(|| Error::Plan("UXP scratch offset overflow".to_string()))?;
            slot.1 = scratch_base
                .checked_add(offset)
                .ok_or_else(|| Error::Plan("UXP scratch start overflow".to_string()))?;
        }
        let firsts_count = ordered.iter().filter(|(segment, _)| segment.first).count();
        let extras_count = ordered.len().saturating_sub(firsts_count);
        kept_originals = kept_originals.saturating_add(firsts_count as u32);
        cloned_pieces = cloned_pieces.saturating_add(extras_count as u32);
        removed_originals = removed_originals.saturating_add(result.fully_removed.len() as u32);

        // 1. Clone extra kept pieces at scratch positions. Originals stay as
        // their first kept piece (mitigation (a)).
        let mut extras_by_source: BTreeMap<u64, Vec<&(KeptSegment, u64)>> = BTreeMap::new();
        for item in ordered.iter().filter(|(segment, _)| !segment.first) {
            extras_by_source
                .entry(item.0.original_start)
                .or_default()
                .push(item);
        }
        let mut pending: Vec<UxpCloneItem> = Vec::new();
        for (source_start, group) in &extras_by_source {
            for group_chunk in group.chunks(UXP_CLONE_GROUP_LIMIT) {
                if !pending.is_empty()
                    && pending.len() + group_chunk.len() > UXP_CUT_ACTION_LIMIT as usize
                {
                    let items = std::mem::take(&mut pending);
                    let applied = push_uxp_transaction(
                        &mut batches,
                        &mut action_count,
                        *track,
                        track_count,
                        UxpCutTransaction::Clone {
                            track: *track,
                            items,
                        },
                    )?;
                    track_count = track_count.saturating_add(applied as u32);
                }
                for (segment, scratch_start) in group_chunk {
                    pending.push(UxpCloneItem {
                        source_start: Tick(*source_start),
                        scratch_start: Tick(*scratch_start),
                    });
                    let _ = segment;
                }
            }
        }
        if !pending.is_empty() {
            let applied = push_uxp_transaction(
                &mut batches,
                &mut action_count,
                *track,
                track_count,
                UxpCutTransaction::Clone {
                    track: *track,
                    items: pending,
                },
            )?;
            track_count = track_count.saturating_add(applied as u32);
        }

        // 2. Remove original clips that were fully inside removed ranges.
        if !result.fully_removed.is_empty() {
            let mut remaining: Vec<UxpRemoveItem> = result
                .fully_removed
                .iter()
                .map(|(start, end)| UxpRemoveItem {
                    start: Tick(*start),
                    end: Tick(*end),
                })
                .collect();
            let limit = UXP_CUT_ACTION_LIMIT as usize;
            while !remaining.is_empty() {
                let take = remaining.len().min(limit);
                let items: Vec<UxpRemoveItem> = remaining.drain(..take).collect();
                let applied = push_uxp_transaction(
                    &mut batches,
                    &mut action_count,
                    *track,
                    track_count,
                    UxpCutTransaction::RemoveOriginals {
                        track: *track,
                        items,
                    },
                )?;
                track_count = track_count.checked_sub(applied as u32).ok_or_else(|| {
                    Error::Plan("UXP remove-originals count underflow".to_string())
                })?;
            }
        }

        // 3. Trim original first kept pieces at their original positions.
        let mut firsts: Vec<&(KeptSegment, u64)> = ordered
            .iter()
            .filter(|(segment, _)| segment.first)
            .collect();
        firsts.sort_by_key(|(segment, _)| (segment.original_start, segment.from));
        let mut orig_end = Vec::new();
        let mut orig_out = Vec::new();
        let mut orig_in = Vec::new();
        let mut orig_move = Vec::new();
        for (segment, _) in &firsts {
            let has_in = segment.from > segment.original_start;
            let has_out = segment.to < segment.original_end;
            if has_out {
                orig_end.push(UxpSetEndItem {
                    clip_start: Tick(segment.original_start),
                    end: Tick(segment.to),
                });
                orig_out.push(UxpSetOutItem {
                    clip_start: Tick(segment.original_start),
                    out_point: Tick(
                        segment
                            .original_out
                            .saturating_sub(segment.original_end.saturating_sub(segment.to)),
                    ),
                });
            }
            if has_in {
                orig_in.push(UxpSetInItem {
                    clip_start: Tick(segment.original_start),
                    in_point: Tick(
                        segment
                            .original_in
                            .saturating_add(segment.from.saturating_sub(segment.original_start)),
                    ),
                });
            }
            let current = if has_in {
                segment.from
            } else {
                segment.original_start
            };
            if segment.layout_start != current {
                orig_move.push(UxpMoveItem {
                    clip_start: Tick(current),
                    delta: signed_delta(segment.layout_start, current)?,
                });
            }
        }
        push_uxp_item_chunks(
            orig_end,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::SetEnd {
                track: *track,
                items,
            },
        )?;
        push_uxp_item_chunks(
            orig_out,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::SetOut {
                track: *track,
                items,
            },
        )?;
        push_uxp_item_chunks(
            orig_in,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::SetIn {
                track: *track,
                items,
            },
        )?;
        push_uxp_item_chunks(
            orig_move,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::Move {
                track: *track,
                items,
            },
        )?;

        // 4. Trim the extra clones at their scratch positions, then move them
        // into their layout slots in ascending layout order.
        let mut extras: Vec<&(KeptSegment, u64)> = ordered
            .iter()
            .filter(|(segment, _)| !segment.first)
            .collect();
        extras.sort_by_key(|(segment, _)| (segment.layout_start, segment.from));
        let mut extra_end = Vec::new();
        let mut extra_out = Vec::new();
        let mut extra_in = Vec::new();
        let mut extra_move = Vec::new();
        for (segment, scratch_start) in &extras {
            let scratch = *scratch_start;
            let has_in = segment.from > segment.original_start;
            let has_out = segment.to < segment.original_end;
            if has_out {
                extra_end.push(UxpSetEndItem {
                    clip_start: Tick(scratch),
                    end: Tick(
                        scratch.saturating_add(segment.to.saturating_sub(segment.original_start)),
                    ),
                });
                extra_out.push(UxpSetOutItem {
                    clip_start: Tick(scratch),
                    out_point: Tick(
                        segment
                            .original_out
                            .saturating_sub(segment.original_end.saturating_sub(segment.to)),
                    ),
                });
            }
            if has_in {
                extra_in.push(UxpSetInItem {
                    clip_start: Tick(scratch),
                    in_point: Tick(
                        segment
                            .original_in
                            .saturating_add(segment.from.saturating_sub(segment.original_start)),
                    ),
                });
            }
            let current = scratch.saturating_add(if has_in {
                segment.from.saturating_sub(segment.original_start)
            } else {
                0
            });
            if segment.layout_start != current {
                extra_move.push(UxpMoveItem {
                    clip_start: Tick(current),
                    delta: signed_delta(segment.layout_start, current)?,
                });
            }
        }
        push_uxp_item_chunks(
            extra_end,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::SetEnd {
                track: *track,
                items,
            },
        )?;
        push_uxp_item_chunks(
            extra_out,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::SetOut {
                track: *track,
                items,
            },
        )?;
        push_uxp_item_chunks(
            extra_in,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::SetIn {
                track: *track,
                items,
            },
        )?;
        push_uxp_item_chunks(
            extra_move,
            &mut batches,
            &mut action_count,
            *track,
            track_count,
            |items| UxpCutTransaction::Move {
                track: *track,
                items,
            },
        )?;
    }

    fill_uxp_expectations(&mut batches, clips_by_track);
    Ok(UxpBuild {
        batches,
        action_count,
        kept_originals,
        cloned_pieces,
        removed_originals,
        scratch_base: Tick(scratch_base),
        scratch_spacing: Tick(scratch_spacing),
    })
}

#[derive(Clone, Copy)]
struct SimClip {
    origin: usize,
    start: u64,
    end: u64,
    in_point: Tick,
    out_point: Tick,
}

#[derive(Default)]
struct SimState {
    tracks: Vec<((u8, u32), Vec<SimClip>)>,
}

impl SimState {
    fn track(&self, key: (u8, u32)) -> Option<&[SimClip]> {
        self.tracks
            .iter()
            .find(|(track_key, _)| *track_key == key)
            .map(|(_, clips)| clips.as_slice())
    }

    fn track_mut(&mut self, key: (u8, u32)) -> &mut Vec<SimClip> {
        if let Some(index) = self
            .tracks
            .iter()
            .position(|(track_key, _)| *track_key == key)
        {
            return &mut self.tracks[index].1;
        }
        self.tracks.push((key, Vec::new()));
        &mut self
            .tracks
            .last_mut()
            .expect("simulation track was just pushed")
            .1
    }
}

fn sim_lookup(clips: &[SimClip], start: u64, end: u64) -> std::result::Result<usize, usize> {
    clips.binary_search_by(|clip| (clip.start, clip.end).cmp(&(start, end)))
}

fn expectation_from_state(state: &SimState, track: TrackRef) -> TrackExpectation {
    let clips = state.track(track_order(track));
    let clip_count = clips.map(|clips| clips.len() as u32).unwrap_or(0);
    let first_start = clips
        .and_then(|clips| clips.first())
        .map(|clip| Tick(clip.start));
    let last_end = clips
        .and_then(|clips| clips.last())
        .map(|clip| Tick(clip.end));
    TrackExpectation {
        track,
        clip_count,
        first_start,
        last_end,
    }
}

fn apply_operation(state: &mut SimState, operation: &CutOperation) -> Result<()> {
    match operation {
        CutOperation::Razor { track, at } => {
            let key = track_order(*track);
            let clips = state.track_mut(key);
            let index = clips.partition_point(|clip| clip.start <= at.0);
            let Some(candidate) = index.checked_sub(1).and_then(|i| clips.get(i).copied()) else {
                return Ok(());
            };
            if !(candidate.start < at.0 && at.0 < candidate.end) {
                return Ok(());
            }
            let offset = at.0.saturating_sub(candidate.start);
            let left = SimClip {
                origin: candidate.origin,
                start: candidate.start,
                end: at.0,
                in_point: candidate.in_point,
                out_point: Tick(
                    candidate
                        .out_point
                        .0
                        .saturating_sub(candidate.end.saturating_sub(at.0)),
                ),
            };
            let right = SimClip {
                origin: candidate.origin,
                start: at.0,
                end: candidate.end,
                in_point: Tick(candidate.in_point.0.saturating_add(offset)),
                out_point: candidate.out_point,
            };
            let candidate_index = index - 1;
            clips[candidate_index] = left;
            clips.insert(candidate_index + 1, right);
        }
        CutOperation::Remove { track, start, end } => {
            let key = track_order(*track);
            let clips = state.track_mut(key);
            match sim_lookup(clips, start.0, end.0) {
                Ok(index) => {
                    clips.remove(index);
                }
                Err(_) => {
                    return Err(Error::Plan(format!(
                        "planner simulation could not find remove piece on {:?} [{}, {})",
                        track, start.0, end.0
                    )));
                }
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
            let clips = state.track_mut(key);
            let index = match sim_lookup(clips, from_start.0, from_end.0) {
                Ok(index) => index,
                Err(_) => {
                    return Err(Error::Plan(format!(
                        "planner simulation could not find move piece on {:?} [{}, {})",
                        track, from_start.0, from_end.0
                    )));
                }
            };
            let clip = clips[index];
            if clip.in_point != *from_in_point {
                return Err(Error::Plan(format!(
                    "planner simulation in-point mismatch on {:?} [{}, {})",
                    track, from_start.0, from_end.0
                )));
            }
            let new_start = i128::from(clip.start) + i128::from(*delta);
            let new_end = i128::from(clip.end) + i128::from(*delta);
            if new_start < 0 || new_end < 0 {
                return Err(Error::Plan("move produced a negative tick".to_string()));
            }
            clips.remove(index);
            let mut moved = clip;
            moved.start = new_start as u64;
            moved.end = new_end as u64;
            match sim_lookup(clips, moved.start, moved.end) {
                Ok(_) => {
                    return Err(Error::Plan(
                        "move produced overlapping clip key in simulation".to_string(),
                    ));
                }
                Err(insert_at) => clips.insert(insert_at, moved),
            }
        }
    }
    Ok(())
}

/// Expected clip state of one active track after removing `processed` ranges
/// with ripple delete (the same layout `plan_track` produces), reduced to the
/// R2 count/first/last guard.
fn extract_expectation(
    track: TrackRef,
    clips: &[ClipInfo],
    processed: &[TickRange],
) -> TrackExpectation {
    let mut count = 0_u32;
    let mut first: Option<u64> = None;
    let mut last = 0_u64;
    let mut range_starts: Vec<u64> = Vec::with_capacity(processed.len());
    let mut range_ends: Vec<u64> = Vec::with_capacity(processed.len());
    let mut range_prefix: Vec<u64> = Vec::with_capacity(processed.len() + 1);
    range_prefix.push(0);
    for range in processed {
        range_starts.push(range.start.0);
        range_ends.push(range.end.0);
        let last_sum = *range_prefix.last().unwrap_or(&0);
        range_prefix.push(last_sum + range.end.0.saturating_sub(range.start.0));
    }
    let removed_before = |at: u64| -> u64 {
        let index = range_starts.partition_point(|start| *start < at);
        if index == 0 {
            return 0;
        }
        let pos = index - 1;
        range_prefix[pos] + range_ends[pos].min(at).saturating_sub(range_starts[pos])
    };
    let mut add_piece = |start: u64, end: u64| {
        if end <= start {
            return;
        }
        let final_start = start.saturating_sub(removed_before(start));
        let final_end = final_start + (end - start);
        count += 1;
        first = Some(first.map_or(final_start, |current| current.min(final_start)));
        last = last.max(final_end);
    };
    for clip in clips {
        let start = clip.start.0;
        let end = clip.end.0;
        if end <= start {
            continue;
        }
        let mut cursor = start;
        for range in processed {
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
                add_piece(cursor, cut_start);
            }
            cursor = cursor.max(cut_end);
        }
        if cursor < end {
            add_piece(cursor, end);
        }
    }
    TrackExpectation {
        track,
        clip_count: count,
        first_start: first.map(Tick),
        last_end: if count > 0 { Some(Tick(last)) } else { None },
    }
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
    let mut razor_times_per_track: Vec<Vec<u64>> = Vec::with_capacity(track_list.len());
    for track in &track_list {
        let key = track_order(*track);
        let is_active = active.get(&key).copied().unwrap_or(false);
        let track_clips = clips_by_track.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let result = plan_track(track_clips, &ranges, is_active)?;
        let mut track_razor_times: Vec<u64> = Vec::new();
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
                        track_razor_times.push(at);
                    }
                }
            }
        }
        razor_times_per_track.push(track_razor_times);
        track_results.insert(key, result);
    }
    let razor_total: usize = razor_times_per_track.iter().map(Vec::len).sum();
    let mut razor_ops_by_time: Vec<(u64, TrackRef)> = Vec::with_capacity(razor_total);
    let mut razor_cursors = vec![0usize; razor_times_per_track.len()];
    loop {
        let mut next_at: Option<u64> = None;
        for (index, times) in razor_times_per_track.iter().enumerate() {
            if let Some(&at) = times.get(razor_cursors[index]) {
                next_at = Some(match next_at {
                    Some(current) => current.min(at),
                    None => at,
                });
            }
        }
        let Some(at) = next_at else {
            break;
        };
        for (index, track) in track_list.iter().enumerate() {
            let times = &razor_times_per_track[index];
            if times.get(razor_cursors[index]) == Some(&at) {
                razor_ops_by_time.push((at, *track));
                razor_cursors[index] += 1;
            }
        }
    }
    let razor_times: Vec<Tick> = {
        let mut times = Vec::new();
        for (at, _) in &razor_ops_by_time {
            if times.last().copied() != Some(*at) {
                times.push(*at);
            }
        }
        times.into_iter().map(Tick).collect()
    };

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
    let mut razor_end = razor_ops_by_time.len();
    while razor_end > 0 {
        let at = razor_ops_by_time[razor_end - 1].0;
        let mut razor_start = razor_end - 1;
        while razor_start > 0 && razor_ops_by_time[razor_start - 1].0 == at {
            razor_start -= 1;
        }
        let index = range_index_for_point(at).ok_or_else(|| {
            Error::Plan(format!("razor tick {} is outside every removal range", at))
        })?;
        for &(_, track) in &razor_ops_by_time[razor_start..razor_end] {
            razor_ops_by_range[index].push(CutOperation::Razor {
                track,
                at: Tick(at),
            });
        }
        razor_end = razor_start;
    }
    let mut removes: Vec<ClipInfo> = track_results
        .values_mut()
        .flat_map(|result| std::mem::take(&mut result.removed))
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
    let mut removed_pieces: Vec<ClipInfo> = Vec::with_capacity(removes.len());
    for piece in removes {
        let index = range_index_for_piece(&piece).ok_or_else(|| {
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
        removed_pieces.push(piece);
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
        .values_mut()
        .flat_map(|result| std::mem::take(&mut result.kept))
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
    let mut simulation = SimState::default();
    for (origin, clip) in input.clips.iter().enumerate() {
        let map = simulation.track_mut(track_order(clip.track));
        let row = SimClip {
            origin,
            start: clip.start.0,
            end: clip.end.0,
            in_point: clip.in_point,
            out_point: clip.out_point,
        };
        match sim_lookup(map, row.start, row.end) {
            Ok(_) => {
                return Err(Error::Plan(format!(
                    "two clips share the same span on {:?}",
                    clip.track
                )));
            }
            Err(index) => map.insert(index, row),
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
    let mut extract_batches: Vec<ExtractBatch> = Vec::new();
    if !ranges.is_empty() {
        let ordered: Vec<TickRange> = ranges.iter().rev().copied().collect();
        for (batch_index, chunk) in ordered.chunks(range_limit).enumerate() {
            let processed_start = ranges.len().saturating_sub(batch_index * range_limit);
            let processed = &ranges[processed_start..];
            let mut expected_before = Vec::new();
            for track in &track_list {
                let key = track_order(*track);
                if !active.get(&key).copied().unwrap_or(false) {
                    continue;
                }
                let track_clips = clips_by_track.get(&key).map(Vec::as_slice).unwrap_or(&[]);
                expected_before.push(extract_expectation(*track, track_clips, processed));
            }
            extract_batches.push(ExtractBatch {
                index: batch_index as u32,
                ranges: chunk.to_vec(),
                expected_before,
            });
        }
    }
    let extract_operation_count = ranges.len().saturating_mul(3) as u32;
    let mut expected_from_simulation: Vec<(TrackRef, SimClip)> = simulation
        .tracks
        .iter()
        .flat_map(|((kind, index), map)| {
            let track = TrackRef {
                kind: if *kind == 0 {
                    TrackKind::Video
                } else {
                    TrackKind::Audio
                },
                index: *index,
            };
            map.iter().map(move |clip| (track, *clip))
        })
        .collect();
    expected_from_simulation.sort_by(|(left_track, left), (right_track, right)| {
        let left_origin = &input.clips[left.origin];
        let right_origin = &input.clips[right.origin];
        track_order(*left_track)
            .cmp(&track_order(*right_track))
            .then_with(|| left.start.cmp(&right.start))
            .then_with(|| left.end.cmp(&right.end))
            .then_with(|| left_origin.name.cmp(&right_origin.name))
            .then_with(|| left.in_point.0.cmp(&right.in_point.0))
            .then_with(|| left.out_point.0.cmp(&right.out_point.0))
            .then_with(|| left_origin.speed.cmp(&right_origin.speed))
            .then_with(|| left_origin.enabled.cmp(&right_origin.enabled))
    });
    let sim_clip_matches = |expected: &ClipInfo, track: TrackRef, sim: &SimClip| {
        let origin = &input.clips[sim.origin];
        expected.track == track
            && expected.name == origin.name
            && expected.start == Tick(sim.start)
            && expected.end == Tick(sim.end)
            && expected.in_point == sim.in_point
            && expected.out_point == sim.out_point
            && expected.speed == origin.speed
            && expected.enabled == origin.enabled
            && expected.project_item == origin.project_item
    };
    let first_mismatch = if expected_clips.len() != expected_from_simulation.len() {
        Some(expected_clips.len().min(expected_from_simulation.len()))
    } else {
        expected_clips
            .iter()
            .zip(expected_from_simulation.iter())
            .position(|(expected, (track, sim))| !sim_clip_matches(expected, *track, sim))
    };
    if let Some(index) = first_mismatch {
        let detail = if let (Some(expected), Some((track, sim))) = (
            expected_clips.get(index),
            expected_from_simulation.get(index),
        ) {
            let origin = &input.clips[sim.origin];
            format!(
                " at {index}: expected {expected:?} got track {track:?} start {} end {} in {} out {} name {} speed {} enabled {} projectItem {:?}",
                sim.start,
                sim.end,
                sim.in_point.0,
                sim.out_point.0,
                origin.name,
                origin.speed,
                origin.enabled,
                origin.project_item
            )
        } else {
            format!(
                " (lengths {} vs {})",
                expected_clips.len(),
                expected_from_simulation.len()
            )
        };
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

    let uxp = build_uxp_plan(input, &track_list, &active, &clips_by_track, &track_results)?;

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
        extract_batches,
        extract_operation_count,
        uxp_batches: uxp.batches,
        uxp_action_count: uxp.action_count,
        uxp_kept_originals: uxp.kept_originals,
        uxp_cloned_pieces: uxp.cloned_pieces,
        uxp_removed_originals: uxp.removed_originals,
        uxp_scratch_base: uxp.scratch_base,
        uxp_scratch_spacing: uxp.scratch_spacing,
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
