//! Run orchestration tests with an in-memory host adapter and generated WAV.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use core_host::{
    execute_restore, execute_restore_with_progress, execute_silence_run, lock_states_match,
    mute_states_match, ApplyReport, AudioMap, AudioRenderRequest, AudioRenderResponse, AudioTrack,
    BackupInfo, BatchCounts, BatchReport, BridgeComponent, CancelToken, CaptionPlan,
    ClipsReadRequest, ClipsReadResponse, CutBatchRequest, CutOperation, CutPath, Error,
    HostAdapter, LocksRestoreRequest, LocksRestoreResponse, MarkerDelete, MarkerInfo, MarkerMove,
    MarkersApplyRequest, MemoryChoice, MemoryPrompt, MemorySample, MemorySampler, NoopCallbacks,
    OutputsRestoreRequest, OutputsRestoreResponse, RestoreBatchRequest, RestorePrepareRequest,
    RestorePrepareResponse, RestoreRequest, RestoreSwapIdentity, RestoreSwapRequest,
    RestoreSwapResponse, RunCallbacks, RunProgress, RunRequest, RunRuntime, RunStatus, ScopeMode,
    ScopeSelection, SequenceInfo, SequenceUsageRequest, SequenceUsageResponse, Tick, TickRange,
    TrackKind, TrackLockState, TrackModeChoice, TrackMuteState, TrackRef, TransitionInfo,
    TransitionsApplyRequest, TransitionsReadRequest, TransitionsReadResponse, UxpCutBatchRequest,
    UxpCutTransaction, VideoTrack, TICKS_PER_MS, TICKS_PER_SECOND,
};

fn frames(count: u64) -> Tick {
    Tick(count * (TICKS_PER_SECOND / 25))
}

fn three_seconds() -> Tick {
    Tick(3 * TICKS_PER_SECOND)
}

fn write_audio(path: &PathBuf, silent_middle: bool) {
    let rate = 16_000_u32;
    let mut samples = Vec::with_capacity(rate as usize * 3);
    // Three removable silences with speech between them give multi-range
    // plans (range-batched): 0.4-0.9 s, 1.4-2.1 s and 2.4-2.8 s.
    for index in 0..rate as usize * 3 {
        let ms = index as f64 * 1000.0 / rate as f64;
        let silent = (400.0..900.0).contains(&ms)
            || (1400.0..2100.0).contains(&ms)
            || (2400.0..2800.0).contains(&ms);
        if silent_middle && silent {
            samples.push(0.0_f32);
        } else {
            let phase = 2.0 * std::f32::consts::PI * 440.0 * index as f32 / rate as f32;
            samples.push(0.25 * phase.sin());
        }
    }
    core_audio::testing::write_wav(
        path,
        rate,
        1,
        &samples,
        core_audio::testing::WavFormat::Pcm16,
    )
    .expect("write wav");
}

fn settings() -> core_audio::SilenceSettings {
    core_audio::SilenceSettings {
        threshold_db: -40.0,
        auto: false,
        remove_longer_than_ms: 300,
        keep_talks_longer_than_ms: 100,
        margin_before_ms: 0,
        margin_after_ms: 0,
        mode: core_audio::SilenceMode::Remove,
    }
}

struct FakeState {
    clips: Vec<core_host::ClipInfo>,
    markers: Vec<MarkerInfo>,
    transitions: Vec<TransitionInfo>,
    cut_calls: Vec<CutBatchRequest>,
    uxp_cut_calls: Vec<UxpCutBatchRequest>,
    backup_calls: u32,
    render_calls: u32,
    backup_clips: Vec<core_host::ClipInfo>,
    backup_markers: Vec<MarkerInfo>,
    backup_transitions: Vec<TransitionInfo>,
    actual_locks: Vec<TrackLockState>,
    lock_restore_calls: Vec<LocksRestoreRequest>,
    actual_muted: Vec<TrackMuteState>,
    output_restore_calls: Vec<OutputsRestoreRequest>,
    run_muted_original: Option<Vec<TrackMuteState>>,
    muted_samples_during_cut: Vec<bool>,
    mute_state_samples_during_cut: Vec<Vec<TrackMuteState>>,
    restore_prepare_requests: Vec<RestorePrepareRequest>,
    restore_swap_phases: Vec<RestoreSwapRequest>,
    clips_read_calls: Vec<ClipsReadRequest>,
}

struct FakeHost {
    sequence: SequenceInfo,
    scope: ScopeSelection,
    audio_map: AudioMap,
    state: Mutex<FakeState>,
    components: Vec<BridgeComponent>,
    fail_backup: AtomicBool,
    timeout_batch: Mutex<Option<u32>>,
    error_batch: Mutex<Option<u32>>,
    closed_batch: Mutex<Option<u32>>,
    uxp_timeout_batch: Mutex<Option<u32>>,
    uxp_error_batch: Mutex<Option<u32>>,
    uxp_fail_once: AtomicBool,
    hide_readback_transitions: AtomicBool,
    leak_lock: Mutex<Option<TrackLockState>>,
    corrupt_after_cut: AtomicBool,
    render_silent_middle: AtomicBool,
    render_error: AtomicBool,
    fail_restore_batch: AtomicBool,
}

fn clip_on(track: core_host::TrackRef, name: &str, end: Tick) -> core_host::ClipInfo {
    core_host::ClipInfo {
        track,
        name: name.to_string(),
        start: Tick(0),
        end,
        in_point: Tick(0),
        out_point: end,
        speed: "1".to_string(),
        enabled: true,
        project_item: Some(name.to_string()),
    }
}

fn build_host(wav_path: &PathBuf, map_path: &str, with_marks: bool) -> FakeHost {
    let video = core_host::TrackRef {
        kind: core_host::TrackKind::Video,
        index: 0,
    };
    let a1 = core_host::TrackRef {
        kind: core_host::TrackKind::Audio,
        index: 0,
    };
    let a2 = core_host::TrackRef {
        kind: core_host::TrackKind::Audio,
        index: 1,
    };
    let sequence = SequenceInfo {
        id: "seq-1".to_string(),
        name: "Test sequence".to_string(),
        fps: 25.0,
        width: 1920,
        height: 1080,
        tracks: vec![
            AudioTrack {
                id: "A1".to_string(),
                name: "Dialogue".to_string(),
                locked: false,
                muted: false,
                kind: None,
            },
            AudioTrack {
                id: "A2".to_string(),
                name: "Music".to_string(),
                locked: false,
                muted: false,
                kind: None,
            },
        ],
        video_tracks: vec![VideoTrack {
            id: "V1".to_string(),
            name: "Main".to_string(),
            locked: false,
            muted: false,
        }],
        ticks_per_frame: Some(frames(1)),
    };
    let scope = ScopeSelection {
        mode: ScopeMode::Entire,
        ranges: vec![core_host::Range {
            start_ms: 0,
            end_ms: 3000,
        }],
        tick_ranges: Vec::new(),
        track_ids: vec!["A1".to_string()],
        selected_clip_ids: Vec::new(),
    };
    let _ = wav_path;
    let audio_map = AudioMap {
        duration_ms: 3000,
        clips: vec![core_host::ClipSpec {
            id: "clip-1".to_string(),
            path: map_path.to_string(),
            src_in_ms: 0,
            src_out_ms: 3000,
            timeline_start_ms: 0,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
            host_render: false,
        }],
    };
    let mut markers = Vec::new();
    let mut transitions = Vec::new();
    if with_marks {
        transitions.push(TransitionInfo {
            track: video,
            name: "Cross Dissolve".to_string(),
            start: frames(60),
            end: frames(65),
        });
        markers.push(MarkerInfo {
            name: "Mid".to_string(),
            comments: "moves".to_string(),
            start: frames(70),
        });
        markers.push(MarkerInfo {
            name: "Inside".to_string(),
            comments: "deleted".to_string(),
            start: frames(35),
        });
    }
    let actual_locks = sequence.lock_states();
    let actual_muted = sequence.mute_states();
    FakeHost {
        sequence,
        scope,
        audio_map,
        state: Mutex::new(FakeState {
            clips: vec![
                clip_on(video, "v1", three_seconds()),
                clip_on(a1, "a1", three_seconds()),
                clip_on(a2, "a2", three_seconds()),
            ],
            markers,
            transitions,
            cut_calls: Vec::new(),
            uxp_cut_calls: Vec::new(),
            backup_calls: 0,
            render_calls: 0,
            backup_clips: Vec::new(),
            backup_markers: Vec::new(),
            backup_transitions: Vec::new(),
            actual_locks,
            lock_restore_calls: Vec::new(),
            actual_muted,
            output_restore_calls: Vec::new(),
            run_muted_original: None,
            muted_samples_during_cut: Vec::new(),
            mute_state_samples_during_cut: Vec::new(),
            restore_prepare_requests: Vec::new(),
            restore_swap_phases: Vec::new(),
            clips_read_calls: Vec::new(),
        }),
        components: vec![BridgeComponent::Cep],
        fail_backup: AtomicBool::new(false),
        timeout_batch: Mutex::new(None),
        error_batch: Mutex::new(None),
        closed_batch: Mutex::new(None),
        uxp_timeout_batch: Mutex::new(None),
        uxp_error_batch: Mutex::new(None),
        uxp_fail_once: AtomicBool::new(false),
        hide_readback_transitions: AtomicBool::new(false),
        leak_lock: Mutex::new(None),
        corrupt_after_cut: AtomicBool::new(false),
        render_silent_middle: AtomicBool::new(true),
        render_error: AtomicBool::new(false),
        fail_restore_batch: AtomicBool::new(false),
    }
}

fn apply_fake_operation(clips: &mut Vec<core_host::ClipInfo>, operation: &CutOperation) {
    match operation {
        CutOperation::Razor { track, at } => {
            let Some(index) = clips
                .iter()
                .position(|clip| clip.track == *track && clip.start < *at && *at < clip.end)
            else {
                return;
            };
            let clip = clips.remove(index);
            let offset = at.0 - clip.start.0;
            let left = core_host::ClipInfo {
                track: clip.track,
                name: clip.name.clone(),
                start: clip.start,
                end: *at,
                in_point: clip.in_point,
                out_point: Tick(clip.in_point.0 + offset),
                speed: clip.speed.clone(),
                enabled: clip.enabled,
                project_item: clip.project_item.clone(),
            };
            let right = core_host::ClipInfo {
                track: clip.track,
                name: clip.name,
                start: *at,
                end: clip.end,
                in_point: left.out_point,
                out_point: clip.out_point,
                speed: clip.speed,
                enabled: clip.enabled,
                project_item: clip.project_item,
            };
            clips.push(left);
            clips.push(right);
        }
        CutOperation::Remove { track, start, end } => {
            if let Some(index) = clips
                .iter()
                .position(|clip| clip.track == *track && clip.start == *start && clip.end == *end)
            {
                clips.remove(index);
            }
        }
        CutOperation::Move {
            track,
            from_start,
            from_end,
            from_in_point,
            delta,
        } => {
            if let Some(clip) = clips.iter_mut().find(|clip| {
                clip.track == *track
                    && clip.start == *from_start
                    && clip.end == *from_end
                    && clip.in_point == *from_in_point
            }) {
                clip.start = Tick((clip.start.0 as i128 + *delta as i128) as u64);
                clip.end = Tick((clip.end.0 as i128 + *delta as i128) as u64);
            }
        }
    }
}

fn uxp_fake_track(transaction: &UxpCutTransaction) -> TrackRef {
    match transaction {
        UxpCutTransaction::Clone { track, .. }
        | UxpCutTransaction::RemoveOriginals { track, .. }
        | UxpCutTransaction::SetEnd { track, .. }
        | UxpCutTransaction::SetOut { track, .. }
        | UxpCutTransaction::SetIn { track, .. }
        | UxpCutTransaction::Move { track, .. } => *track,
    }
}

fn uxp_fake_actions(transaction: &UxpCutTransaction) -> usize {
    match transaction {
        UxpCutTransaction::Clone { items, .. } => items.len(),
        UxpCutTransaction::RemoveOriginals { items, .. } => items.len(),
        UxpCutTransaction::SetEnd { items, .. } => items.len(),
        UxpCutTransaction::SetOut { items, .. } => items.len(),
        UxpCutTransaction::SetIn { items, .. } => items.len(),
        UxpCutTransaction::Move { items, .. } => items.len(),
    }
}

fn apply_fake_uxp_transaction(
    clips: &mut Vec<core_host::ClipInfo>,
    transaction: &UxpCutTransaction,
) {
    let find_start = |clips: &Vec<core_host::ClipInfo>, track: TrackRef, start: Tick| -> usize {
        clips
            .iter()
            .position(|clip| clip.track == track && clip.start == start)
            .expect("fake UXP item at start")
    };
    match transaction {
        UxpCutTransaction::Clone { track, items } => {
            for item in items {
                let source = clips
                    .iter()
                    .find(|clip| clip.track == *track && clip.start == item.source_start)
                    .cloned()
                    .expect("fake clone source");
                let delta = item.scratch_start.0 as i128 - item.source_start.0 as i128;
                let mut cloned = source;
                cloned.start = item.scratch_start;
                cloned.end = Tick((cloned.end.0 as i128 + delta) as u64);
                clips.push(cloned);
            }
        }
        UxpCutTransaction::RemoveOriginals { track, items } => {
            for item in items {
                let index = clips
                    .iter()
                    .position(|clip| {
                        clip.track == *track && clip.start == item.start && clip.end == item.end
                    })
                    .expect("fake original to remove");
                clips.remove(index);
            }
        }
        UxpCutTransaction::SetEnd { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                clips[index].end = item.end;
            }
        }
        UxpCutTransaction::SetOut { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                let clip = &mut clips[index];
                clip.out_point = item.out_point;
                let length = clip.out_point.0.saturating_sub(clip.in_point.0);
                clip.end = Tick(clip.start.0.saturating_add(length));
            }
        }
        UxpCutTransaction::SetIn { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                let clip = &mut clips[index];
                let shift = item.in_point.0 - clip.in_point.0;
                clip.in_point = item.in_point;
                clip.start = Tick(clip.start.0 + shift);
            }
        }
        UxpCutTransaction::Move { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                let clip = &mut clips[index];
                clip.start = Tick((clip.start.0 as i128 + item.delta as i128) as u64);
                clip.end = Tick((clip.end.0 as i128 + item.delta as i128) as u64);
            }
        }
    }
}

fn apply_fake_extract(clips: &mut Vec<core_host::ClipInfo>, range: TickRange, active: &[TrackRef]) {
    let s = range.start.0;
    let e = range.end.0;
    if e <= s {
        return;
    }
    let len = e - s;
    let mut out = Vec::with_capacity(clips.len() + 2);
    for clip in clips.iter() {
        if !active.contains(&clip.track) {
            out.push(clip.clone());
            continue;
        }
        let start = clip.start.0;
        let end = clip.end.0;
        if end <= s || start >= e {
            let mut piece = clip.clone();
            if start >= e {
                piece.start = Tick(start - len);
                piece.end = Tick(end - len);
            }
            out.push(piece);
            continue;
        }
        if start < s {
            let mut left = clip.clone();
            left.start = clip.start;
            left.end = Tick(s);
            left.out_point = Tick(clip.out_point.0.saturating_sub(end - s));
            out.push(left);
        }
        if end > e {
            let mut right = clip.clone();
            let final_start = e - len;
            right.start = Tick(final_start);
            right.end = Tick(final_start + (end - e));
            right.in_point = Tick(clip.in_point.0 + (e - start));
            out.push(right);
        }
    }
    *clips = out;
}

fn apply_fake_extract_markers(markers: &mut Vec<MarkerInfo>, range: TickRange) {
    let s = range.start.0;
    let e = range.end.0;
    if e <= s {
        return;
    }
    let len = e - s;
    markers.retain_mut(|marker| {
        let at = marker.start.0;
        if at >= s && at < e {
            return false;
        }
        if at >= e {
            marker.start = Tick(at - len);
        }
        true
    });
}

#[async_trait]
impl HostAdapter for FakeHost {
    async fn hello(&self) -> core_host::Result<core_host::HelloInfo> {
        Ok(core_host::HelloInfo {
            host: "Mock Premiere".to_string(),
            host_version: "26.5.2".to_string(),
            bridge_version: "0.1.0".to_string(),
            capabilities: None,
        })
    }

    async fn sequence_get(&self) -> core_host::Result<SequenceInfo> {
        Ok(self.sequence.clone())
    }

    async fn scope_get(&self, mode: ScopeMode) -> core_host::Result<ScopeSelection> {
        let mut selection = self.scope.clone();
        selection.mode = mode;
        Ok(selection)
    }

    async fn audio_map(&self, _track_ids: &[String]) -> core_host::Result<AudioMap> {
        Ok(self.audio_map.clone())
    }

    async fn backup_create(&self) -> core_host::Result<BackupInfo> {
        let mut state = self.state.lock().unwrap();
        state.backup_calls += 1;
        if self.fail_backup.load(Ordering::SeqCst) {
            return Err(Error::Host {
                code: "backup_failed".to_string(),
                message: "backup could not be created".to_string(),
            });
        }
        state.backup_clips = state.clips.clone();
        state.backup_markers = state.markers.clone();
        state.backup_transitions = state.transitions.clone();
        Ok(BackupInfo {
            backup_id: "backup-1".to_string(),
            backup_sequence_id: Some("backup-seq-1".to_string()),
            sequence_name: "Test sequence backup".to_string(),
            sequence_bin_path: Some("root".to_string()),
            clone_ms: None,
            move_ms: None,
            save_ms: None,
            elapsed_ms: None,
        })
    }

    async fn cut_apply(
        &self,
        _backup_id: &str,
        _ranges: &[core_host::Range],
    ) -> core_host::Result<ApplyReport> {
        Err(Error::Protocol("legacy cut.apply is not used".to_string()))
    }

    async fn restore(&self, _backup_id: &str) -> core_host::Result<()> {
        Ok(())
    }

    async fn captions_apply(&self, _plan: &CaptionPlan) -> core_host::Result<ApplyReport> {
        Err(Error::Protocol("captions not used".to_string()))
    }

    async fn cut_batch(&self, request: &CutBatchRequest) -> core_host::Result<BatchReport> {
        let mut state = self.state.lock().unwrap();
        state.cut_calls.push(request.clone());
        if let Some(leaked) = self.leak_lock.lock().unwrap().take() {
            if let Some(row) = state
                .actual_locks
                .iter_mut()
                .find(|row| row.track == leaked.track)
            {
                row.locked = leaked.locked;
            }
        }
        if *self.error_batch.lock().unwrap() == Some(request.batch_index) {
            return Err(Error::Host {
                code: "batch_failed".to_string(),
                message: "injected batch failure".to_string(),
            });
        }
        if *self.closed_batch.lock().unwrap() == Some(request.batch_index) {
            return Err(Error::Closed);
        }
        if *self.timeout_batch.lock().unwrap() == Some(request.batch_index) {
            return Err(Error::Timeout);
        }
        let is_extract = !request.extract_ranges.is_empty();
        if is_extract && request.batch_index == 0 {
            if !request.track_outputs.is_empty()
                && !mute_states_match(&request.track_outputs, &state.actual_muted)
            {
                return Err(Error::Host {
                    code: "track_output_state_mismatch".to_string(),
                    message: "original track output state differs".to_string(),
                });
            }
            state.run_muted_original = Some(state.actual_muted.clone());
            let all_tracks: Vec<TrackRef> =
                state.actual_muted.iter().map(|row| row.track).collect();
            let disable_tracks = request.disable_output_tracks.clone().unwrap_or(all_tracks);
            for row in &mut state.actual_muted {
                if disable_tracks.contains(&row.track) {
                    row.muted = true;
                }
            }
            let all_muted = state.actual_muted.iter().all(|row| row.muted);
            state.muted_samples_during_cut.push(all_muted);
            let mute_snapshot = state.actual_muted.clone();
            state.mute_state_samples_during_cut.push(mute_snapshot);
        }
        let mut counts = BatchCounts::default();
        if is_extract {
            let active: Vec<TrackRef> = request
                .expected_before
                .iter()
                .map(|expectation| expectation.track)
                .collect();
            for range in &request.extract_ranges {
                apply_fake_extract(&mut state.clips, *range, &active);
                apply_fake_extract_markers(&mut state.markers, *range);
                counts.extracts += 1;
            }
            let all_muted = state.actual_muted.iter().all(|row| row.muted);
            state.muted_samples_during_cut.push(all_muted);
            let mute_snapshot = state.actual_muted.clone();
            state.mute_state_samples_during_cut.push(mute_snapshot);
        } else {
            for operation in &request.operations {
                match operation {
                    CutOperation::Razor { .. } => counts.razors += 1,
                    CutOperation::Remove { .. } => counts.removes += 1,
                    CutOperation::Move { .. } => counts.moves += 1,
                }
                apply_fake_operation(&mut state.clips, operation);
            }
        }
        let mut transitions_readback = Vec::new();
        if !request.transition_remove.is_empty() || !request.transition_add.is_empty() {
            for remove in &request.transition_remove {
                if let Some(position) = state.transitions.iter().position(|item| item == remove) {
                    state.transitions.remove(position);
                    counts.transitions_removed += 1;
                }
            }
            for add in &request.transition_add {
                state.transitions.push(TransitionInfo {
                    track: add.track,
                    name: add.name.clone(),
                    start: add.start,
                    end: add.end,
                });
                counts.transitions_added += 1;
            }
            transitions_readback = state.transitions.clone();
        }
        if is_extract && request.last_batch {
            if let Some(original) = state.run_muted_original.take() {
                state.actual_muted = original;
            }
        }
        if request.last_batch && self.corrupt_after_cut.load(Ordering::SeqCst) {
            if let Some(first) = state.clips.first_mut() {
                first.name = "corrupted".to_string();
            }
        }
        Ok(BatchReport {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: (request.operations.len() + request.extract_ranges.len()) as u64,
            counts,
            elapsed_ms: 1,
            transitions: transitions_readback,
        })
    }

    async fn uxp_cut_batch(&self, request: &UxpCutBatchRequest) -> core_host::Result<BatchReport> {
        let mut state = self.state.lock().unwrap();
        state.uxp_cut_calls.push(request.clone());
        if self.uxp_fail_once.swap(false, Ordering::SeqCst) {
            return Err(Error::Host {
                code: "item_handle_invalid".to_string(),
                message: "injected intermittent UXP action-handle failure".to_string(),
            });
        }
        if *self.uxp_error_batch.lock().unwrap() == Some(request.batch_index) {
            return Err(Error::Host {
                code: "uxp_batch_failed".to_string(),
                message: "injected UXP batch failure".to_string(),
            });
        }
        if *self.closed_batch.lock().unwrap() == Some(request.batch_index) {
            return Err(Error::Closed);
        }
        if *self.uxp_timeout_batch.lock().unwrap() == Some(request.batch_index) {
            return Err(Error::Timeout);
        }
        for expectation in &request.expected_before {
            let actual = state
                .clips
                .iter()
                .filter(|clip| clip.track == expectation.track)
                .count() as u32;
            if actual != expectation.clip_count {
                return Err(Error::Host {
                    code: "state_mismatch".to_string(),
                    message: format!(
                        "clip count changed on {:?}: expected {}, found {}",
                        expectation.track, expectation.clip_count, actual
                    ),
                });
            }
        }
        let actions = uxp_fake_actions(&request.transaction);
        let mut counts = BatchCounts::default();
        match &request.transaction {
            UxpCutTransaction::Clone { .. } => counts.cloned = actions as u64,
            UxpCutTransaction::RemoveOriginals { .. } => counts.removes = actions as u64,
            UxpCutTransaction::SetEnd { .. }
            | UxpCutTransaction::SetOut { .. }
            | UxpCutTransaction::SetIn { .. } => counts.trimmed = actions as u64,
            UxpCutTransaction::Move { .. } => counts.moves = actions as u64,
        }
        apply_fake_uxp_transaction(&mut state.clips, &request.transaction);
        if request.last_batch && self.corrupt_after_cut.load(Ordering::SeqCst) {
            if let Some(first) = state.clips.first_mut() {
                first.name = "corrupted".to_string();
            }
        }
        Ok(BatchReport {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: uxp_fake_actions(&request.transaction) as u64,
            counts,
            elapsed_ms: 1,
            transitions: Vec::new(),
        })
    }

    async fn connected_components(&self) -> Vec<BridgeComponent> {
        self.components.clone()
    }

    async fn restore_prepare(
        &self,
        request: &RestorePrepareRequest,
    ) -> core_host::Result<RestorePrepareResponse> {
        let mut state = self.state.lock().unwrap();
        state.restore_prepare_requests.push(request.clone());
        let mut tracks = Vec::new();
        let mut locked = Vec::new();
        for (index, track) in self.sequence.video_tracks.iter().enumerate() {
            let reference = TrackRef {
                kind: TrackKind::Video,
                index: index as u32,
            };
            tracks.push(reference);
            if track.locked {
                locked.push(reference);
            }
        }
        for (index, track) in self.sequence.tracks.iter().enumerate() {
            let reference = TrackRef {
                kind: TrackKind::Audio,
                index: index as u32,
            };
            tracks.push(reference);
            if track.locked {
                locked.push(reference);
            }
        }
        Ok(RestorePrepareResponse {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: 0,
            counts: BatchCounts::default(),
            clips: state.backup_clips.clone(),
            transitions: state.backup_transitions.clone(),
            markers: state.backup_markers.clone(),
            tracks,
            locked,
            elapsed_ms: 1,
        })
    }

    async fn restore_batch(&self, request: &RestoreBatchRequest) -> core_host::Result<BatchReport> {
        if self.fail_restore_batch.load(Ordering::SeqCst) {
            return Err(Error::Host {
                code: "host_lost".to_string(),
                message: "bridge was lost mid-restore".to_string(),
            });
        }
        let mut state = self.state.lock().unwrap();
        state.clips = state.backup_clips.clone();
        state.transitions.clear();
        let cloned = state.clips.len() as u64;
        Ok(BatchReport {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: cloned,
            counts: BatchCounts {
                cloned,
                ..BatchCounts::default()
            },
            elapsed_ms: 1,
            transitions: Vec::new(),
        })
    }

    async fn restore_swap(
        &self,
        request: &RestoreSwapRequest,
    ) -> core_host::Result<RestoreSwapResponse> {
        let mut state = self.state.lock().unwrap();
        state.restore_swap_phases.push(request.clone());
        if self.fail_restore_batch.load(Ordering::SeqCst) && request.phase == "repoint" {
            return Err(Error::Host {
                code: "host_lost".to_string(),
                message: "bridge was lost mid-restore".to_string(),
            });
        }
        let mut response = RestoreSwapResponse {
            request_id: request.request_id.clone(),
            phase: request.phase.clone(),
            old_sequence_id: request.sequence_id.clone(),
            old_sequence_present: true,
            backup_sequence_id: "backup-seq-1".to_string(),
            backup_present: true,
            backup_name: request.backup_name.clone(),
            working_name: request.sequence_name.clone(),
            elapsed_ms: 1,
            ..RestoreSwapResponse::default()
        };
        match request.phase.as_str() {
            "prepare" => {
                response.old_player_seconds = Some(1.0);
            }
            "rename" => {
                response.identity = Some(RestoreSwapIdentity {
                    compared: true,
                    bin_same: true,
                    label_same: true,
                    metadata_same: true,
                    xmp_same: true,
                    settings_same: true,
                    in_out_same: true,
                    work_area_same: true,
                    caption_tracks_same: true,
                    track_flags_same: true,
                    player_same: true,
                    details: Vec::new(),
                });
            }
            "repoint" => {
                response.references_checked = 2;
                response.references_repointed = 2;
            }
            "delete" => {
                state.clips = state.backup_clips.clone();
                state.markers = state.backup_markers.clone();
                state.transitions = state.backup_transitions.clone();
                response.old_deleted = true;
                response.old_sequence_present = false;
            }
            "finalize" => {
                response.old_sequence_present = false;
                response.active_sequence_id = Some("backup-seq-1".to_string());
                response.player_restored_seconds = Some(1.0);
                response.project_saved = true;
                response.timeline_open = true;
            }
            other => {
                return Err(Error::Protocol(format!(
                    "unknown restore swap phase {other}"
                )))
            }
        }
        Ok(response)
    }

    async fn transitions_apply(
        &self,
        request: &TransitionsApplyRequest,
    ) -> core_host::Result<BatchReport> {
        let mut state = self.state.lock().unwrap();
        for remove in &request.remove {
            state.transitions.retain(|transition| {
                !(transition.track == remove.track
                    && transition.name == remove.name
                    && transition.start == remove.start
                    && transition.end == remove.end)
            });
        }
        for add in &request.add {
            state.transitions.push(TransitionInfo {
                track: add.track,
                name: add.name.clone(),
                start: add.start,
                end: add.end,
            });
        }
        Ok(BatchReport {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: (request.remove.len() + request.add.len()) as u64,
            counts: BatchCounts {
                transitions_removed: request.remove.len() as u64,
                transitions_added: request.add.len() as u64,
                ..BatchCounts::default()
            },
            elapsed_ms: 1,
            transitions: if self.hide_readback_transitions.load(Ordering::SeqCst) {
                Vec::new()
            } else {
                state.transitions.clone()
            },
        })
    }

    async fn transitions_read(
        &self,
        request: &TransitionsReadRequest,
    ) -> core_host::Result<TransitionsReadResponse> {
        let state = self.state.lock().unwrap();
        Ok(TransitionsReadResponse {
            request_id: request.request_id.clone(),
            transitions: state.transitions.clone(),
            elapsed_ms: 1,
        })
    }

    async fn sequence_usage(
        &self,
        request: &SequenceUsageRequest,
    ) -> core_host::Result<SequenceUsageResponse> {
        Ok(SequenceUsageResponse {
            request_id: request.request_id.clone(),
            containing_count: 0,
            scanned_count: 0,
            capped: false,
            elapsed_ms: 1,
        })
    }

    async fn markers_apply(&self, request: &MarkersApplyRequest) -> core_host::Result<BatchReport> {
        let mut state = self.state.lock().unwrap();
        for delete in &request.deletes {
            state.markers.retain(|marker| {
                !(marker.name == delete.name
                    && marker.comments == delete.comments
                    && marker.start == delete.from)
            });
        }
        for marker_move in &request.moves {
            if let Some(marker) = state.markers.iter_mut().find(|marker| {
                marker.name == marker_move.name
                    && marker.comments == marker_move.comments
                    && marker.start == marker_move.from
            }) {
                marker.start = marker_move.to;
            }
        }
        for marker in &request.adds {
            state.markers.push(marker.clone());
        }
        Ok(BatchReport {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: (request.moves.len() + request.deletes.len() + request.adds.len()) as u64,
            counts: BatchCounts {
                markers_moved: request.moves.len() as u64,
                markers_deleted: request.deletes.len() as u64,
                ..BatchCounts::default()
            },
            elapsed_ms: 1,
            transitions: Vec::new(),
        })
    }

    async fn locks_restore(
        &self,
        request: &LocksRestoreRequest,
    ) -> core_host::Result<LocksRestoreResponse> {
        let mut state = self.state.lock().unwrap();
        state.lock_restore_calls.push(request.clone());
        let before = state.actual_locks.clone();
        for want in &request.tracks {
            if let Some(row) = state
                .actual_locks
                .iter_mut()
                .find(|row| row.track == want.track)
            {
                row.locked = want.locked;
            }
        }
        let changed = state
            .actual_locks
            .iter()
            .filter(|row| !before.iter().any(|old| old == *row))
            .count() as u32;
        Ok(LocksRestoreResponse {
            request_id: request.request_id.clone(),
            sequence_id: request.sequence_id.clone(),
            tracks: state.actual_locks.clone(),
            changed,
            elapsed_ms: 1,
        })
    }

    async fn outputs_restore(
        &self,
        request: &OutputsRestoreRequest,
    ) -> core_host::Result<OutputsRestoreResponse> {
        let mut state = self.state.lock().unwrap();
        state.output_restore_calls.push(request.clone());
        let before = state.actual_muted.clone();
        for want in &request.tracks {
            if let Some(row) = state
                .actual_muted
                .iter_mut()
                .find(|row| row.track == want.track)
            {
                row.muted = want.muted;
            }
        }
        let changed = state
            .actual_muted
            .iter()
            .filter(|row| !before.iter().any(|old| old == *row))
            .count() as u32;
        Ok(OutputsRestoreResponse {
            request_id: request.request_id.clone(),
            sequence_id: request.sequence_id.clone(),
            tracks: state.actual_muted.clone(),
            changed,
            elapsed_ms: 1,
        })
    }

    async fn clips_read(&self, request: &ClipsReadRequest) -> core_host::Result<ClipsReadResponse> {
        let mut state = self.state.lock().unwrap();
        state.clips_read_calls.push(request.clone());
        let reading_backup = request.sequence_id == "backup-seq-1";
        let source_clips = if reading_backup {
            &state.backup_clips
        } else {
            &state.clips
        };
        let clips = source_clips
            .iter()
            .filter(|clip| request.tracks.is_empty() || request.tracks.contains(&clip.track))
            .cloned()
            .collect::<Vec<_>>();
        let markers = if reading_backup {
            state.backup_markers.clone()
        } else {
            state.markers.clone()
        };
        let transitions = if reading_backup {
            state.backup_transitions.clone()
        } else {
            state.transitions.clone()
        };
        Ok(ClipsReadResponse {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: clips.len() as u64,
            counts: BatchCounts {
                read: clips.len() as u64,
                ..BatchCounts::default()
            },
            clips,
            markers,
            transitions: if self.hide_readback_transitions.load(Ordering::SeqCst) {
                Vec::new()
            } else {
                transitions
            },
            elapsed_ms: 1,
        })
    }

    async fn audio_render(
        &self,
        request: &AudioRenderRequest,
    ) -> core_host::Result<AudioRenderResponse> {
        let mut state = self.state.lock().unwrap();
        state.render_calls += 1;
        if self.render_error.load(Ordering::SeqCst) {
            return Err(Error::Host {
                code: "render_failed".to_string(),
                message: "host render failed".to_string(),
            });
        }
        write_audio(
            &PathBuf::from(&request.output_path),
            self.render_silent_middle.load(Ordering::SeqCst),
        );
        Ok(AudioRenderResponse {
            request_id: request.request_id.clone(),
            batch_index: request.batch_index,
            applied: 1,
            counts: BatchCounts::default(),
            path: request.output_path.clone(),
            elapsed_ms: 1,
        })
    }
}

struct ScriptedSampler {
    queue: Mutex<VecDeque<MemorySample>>,
    last: MemorySample,
}

fn normal_sample() -> MemorySample {
    MemorySample {
        total_mb: 16_384.0,
        available_mb: 12_000.0,
        premiere_rss_mb: Some(3_000.0),
    }
}

fn low_sample() -> MemorySample {
    MemorySample {
        total_mb: 16_384.0,
        available_mb: 1_000.0,
        premiere_rss_mb: Some(4_000.0),
    }
}

impl ScriptedSampler {
    fn new(samples: Vec<MemorySample>, last: MemorySample) -> Self {
        Self {
            queue: Mutex::new(samples.into()),
            last,
        }
    }
}

impl MemorySampler for ScriptedSampler {
    fn sample(&self) -> MemorySample {
        self.queue
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| self.last.clone())
    }
}

struct RecordingCallbacks {
    progress: Mutex<Vec<RunProgress>>,
    low_choice: MemoryChoice,
    low_calls: AtomicU32,
    cancel_on_progress: Mutex<Option<(CancelToken, u32)>>,
    cancel_on_last_batch: Mutex<Option<CancelToken>>,
}

impl RecordingCallbacks {
    fn new(choice: MemoryChoice) -> Self {
        Self {
            progress: Mutex::new(Vec::new()),
            low_choice: choice,
            low_calls: AtomicU32::new(0),
            cancel_on_progress: Mutex::new(None),
            cancel_on_last_batch: Mutex::new(None),
        }
    }
}

#[async_trait]
impl RunCallbacks for RecordingCallbacks {
    async fn on_progress(&self, progress: RunProgress) {
        if progress.stage == "cutting" {
            if let Some((token, batch_index)) = self.cancel_on_progress.lock().unwrap().clone() {
                if progress.batch_index == Some(batch_index) {
                    token.cancel();
                }
            }
            if let Some(token) = self.cancel_on_last_batch.lock().unwrap().clone() {
                if let Some(message) = progress.message.as_deref() {
                    let parts: Vec<&str> = message.split_whitespace().collect();
                    if parts.len() == 5 && parts[0] == "Cutting" && parts[2] == parts[4] {
                        token.cancel();
                    }
                }
            }
        }
        self.progress.lock().unwrap().push(progress);
    }

    async fn on_low_memory(&self, _prompt: MemoryPrompt) -> MemoryChoice {
        self.low_calls.fetch_add(1, Ordering::SeqCst);
        self.low_choice
    }
}

fn request(work_dir: &std::path::Path) -> RunRequest {
    RunRequest {
        scope: ScopeMode::Entire,
        track_modes: vec![
            TrackModeChoice {
                track_id: "A1".to_string(),
                mode: core_host::TrackMode::Analyse,
            },
            TrackModeChoice {
                track_id: "A2".to_string(),
                mode: core_host::TrackMode::Untouched,
            },
            TrackModeChoice {
                track_id: "V1".to_string(),
                mode: core_host::TrackMode::Follow,
            },
        ],
        settings: settings(),
        batch_range_limit: 2,
        work_dir: work_dir.to_path_buf(),
        vad_model_path: None,
        disable_output_tracks: None,
    }
}

fn runtime(callbacks: Arc<RecordingCallbacks>, sampler: ScriptedSampler) -> RunRuntime {
    RunRuntime {
        cancel: CancelToken::new(),
        callbacks,
        sampler: Arc::new(sampler),
        mb_per_cut: 2.57,
        mb_per_cut_source: "placeholder-m1".to_string(),
        uxp_retry_delay_ms: 0,
        uxp_dev: false,
    }
}

fn runtime_uxp_dev(callbacks: Arc<RecordingCallbacks>, sampler: ScriptedSampler) -> RunRuntime {
    let mut run_time = runtime(callbacks, sampler);
    run_time.uxp_dev = true;
    run_time
}

fn write_dense_audio(path: &PathBuf) {
    let rate = 16_000_u32;
    let mut samples = Vec::with_capacity(rate as usize * 3);
    for index in 0..rate as usize * 3 {
        // 40 ms loud, 40 ms silence at 25 fps frame boundaries: ~37 removable
        // ranges in 3 s (about 750 ranges/min, above the 600/min limit) that
        // survive frame snapping without merging.
        let loud = (index / 640) % 2 == 0;
        let sample = if loud {
            0.5 * (2.0 * std::f32::consts::PI * 440.0 * index as f32 / rate as f32).sin()
        } else {
            0.0
        };
        samples.push(sample);
    }
    core_audio::testing::write_wav(
        path,
        rate,
        1,
        &samples,
        core_audio::testing::WavFormat::Pcm16,
    )
    .expect("write dense wav");
}

#[test]
fn plan_sanity_rejects_implausible_density_or_operations_per_clip() {
    // Normal 1,000-cut 15-minute run: ~66 ranges/min, ~5 ops per clip.
    assert!(core_host::validate_plan_sanity(989, 10_061, 2_000, 900_000).is_ok());
    let dense = core_host::validate_plan_sanity(10_000, 40_000, 10_000, 60_000)
        .expect_err("10,000 ranges in one minute must be refused");
    assert!(
        matches!(&dense, core_host::Error::Host { code, .. } if code == "plan_implausible"),
        "unexpected error: {dense:?}"
    );
    let ops = core_host::validate_plan_sanity(10, 51, 1, 900_000)
        .expect_err("51 operations for one clip must be refused");
    assert!(
        matches!(&ops, core_host::Error::Host { code, .. } if code == "plan_implausible"),
        "unexpected error: {ops:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn implausible_plan_is_refused_before_backup_or_edits() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("dense.wav");
    write_dense_audio(&wav);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let mut run_request = request(dir.path());
    run_request.settings.remove_longer_than_ms = 10;
    run_request.settings.keep_talks_longer_than_ms = 5;
    let error = execute_silence_run(&host, &run_request, &run_time)
        .await
        .expect_err("dense plan must be refused");
    assert!(
        matches!(&error, core_host::Error::Host { code, .. } if code == "plan_implausible"),
        "unexpected error: {error:?}"
    );
    let state = host.state.lock().unwrap();
    assert_eq!(state.backup_calls, 0, "nothing may be backed up or touched");
    assert!(state.cut_calls.is_empty(), "no CEP cut batch may run");
    assert!(state.uxp_cut_calls.is_empty(), "no UXP cut batch may run");
}

#[tokio::test(flavor = "multi_thread")]
async fn completed_run_does_all_phases_and_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), true);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(
        callbacks.clone(),
        ScriptedSampler::new(Vec::new(), normal_sample()),
    );
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.cut_path, CutPath::Fallback);
    assert_eq!(report.backup_id.as_deref(), Some("backup-1"));
    assert!(!report.restore_offered);
    assert!(!report.ranges.is_empty());
    assert!(report.saved_ms > 0);
    assert_eq!(report.decode_source, "decode");
    assert_eq!(report.batches_total, report.batches_applied);
    assert!(report.batches_applied > 0);
    let verification = report.verification.as_ref().expect("verification");
    assert!(verification.passed);
    assert_eq!(verification.difference_count, 0);
    assert!(report.expected_clips > 0);
    assert_eq!(report.markers_match, Some(true));
    assert_eq!(report.transitions_match, Some(true));
    assert!(report.transitions_report.is_some());
    assert!(
        report.markers_report.is_none(),
        "CEP extract ripples sequence markers in the host; no explicit marker batch is needed"
    );
    assert!(report.memory_samples.len() >= 2);
    assert_eq!(report.mb_per_cut, 2.57);
    assert_eq!(report.mb_per_cut_source, "placeholder-m1");
    let phase_names: Vec<&str> = report.phases.iter().map(|p| p.phase.as_str()).collect();
    for expected in [
        "audioMapDecode",
        "analysis",
        "initialRead",
        "backup",
        "cut",
        "transitions",
        "markers",
        "readBackVerify",
        "report",
    ] {
        assert!(phase_names.contains(&expected), "missing phase {expected}");
    }
    let stages: Vec<String> = callbacks
        .progress
        .lock()
        .unwrap()
        .iter()
        .map(|p| p.stage.clone())
        .collect();
    for expected in ["analysing", "backing_up", "cutting", "done"] {
        assert!(
            stages.iter().any(|s| s == expected),
            "missing stage {expected}"
        );
    }
    let original_muted = host.sequence.mute_states();
    let state = host.state.lock().unwrap();
    assert_eq!(state.backup_calls, 1);
    assert_eq!(state.cut_calls.len(), report.batches_total as usize);
    assert!(state.uxp_cut_calls.is_empty());
    assert!(state
        .cut_calls
        .iter()
        .all(|call| call.operations.is_empty() && !call.extract_ranges.is_empty()));
    assert_eq!(state.cut_calls[0].track_outputs, original_muted);
    assert_eq!(
        state.cut_calls[0].disable_output_tracks,
        Some(
            original_muted
                .iter()
                .map(|row| row.track)
                .collect::<Vec<_>>()
        )
    );
    assert!(state
        .cut_calls
        .iter()
        .skip(1)
        .all(|call| call.track_outputs.is_empty() && call.disable_output_tracks.is_none()));
    assert!(
        !state.muted_samples_during_cut.is_empty()
            && state.muted_samples_during_cut.iter().all(|muted| *muted),
        "all track outputs must be disabled while the extract batches run"
    );
    assert_eq!(state.output_restore_calls.len(), 1);
    assert!(mute_states_match(&original_muted, &state.actual_muted));
    assert!(report
        .phases
        .iter()
        .any(|phase| phase.phase == "outputsRestore"));
}

#[tokio::test(flavor = "multi_thread")]
async fn muted_tracks_survive_cut_and_are_restored_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.sequence.video_tracks[0].muted = true;
    host.sequence.tracks[1].muted = true;
    let original = host.sequence.mute_states();
    assert!(original.iter().any(|row| row.muted));
    assert!(original.iter().any(|row| !row.muted));
    host.state.lock().unwrap().actual_muted = original.clone();
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    let state = host.state.lock().unwrap();
    assert_eq!(state.cut_calls[0].track_outputs, original);
    assert!(state.muted_samples_during_cut.iter().all(|muted| *muted));
    assert!(mute_states_match(&original, &state.actual_muted));
    assert_eq!(state.actual_muted.iter().filter(|row| row.muted).count(), 2);
    let restored = state.output_restore_calls.last().expect("outputs restored");
    assert!(mute_states_match(&original, &restored.tracks));
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_disable_output_tracks_only_mutes_requested_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.sequence.tracks[1].muted = true;
    let original = host.sequence.mute_states();
    host.state.lock().unwrap().actual_muted = original.clone();
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let mut run_request = request(dir.path());
    let requested = vec![TrackRef {
        kind: TrackKind::Audio,
        index: 0,
    }];
    run_request.disable_output_tracks = Some(requested.clone());
    let report = execute_silence_run(&host, &run_request, &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    let state = host.state.lock().unwrap();
    assert_eq!(state.cut_calls[0].disable_output_tracks, Some(requested));
    let during = state
        .mute_state_samples_during_cut
        .first()
        .expect("sample during cut");
    for row in during {
        let expected_muted = if row.track
            == (TrackRef {
                kind: TrackKind::Audio,
                index: 0,
            }) {
            true
        } else {
            original
                .iter()
                .find(|item| item.track == row.track)
                .map(|item| item.muted)
                .unwrap_or(false)
        };
        assert_eq!(row.muted, expected_muted, "track {:?}", row.track);
    }
    assert_eq!(during.iter().filter(|row| row.muted).count(), 2);
    assert!(mute_states_match(&original, &state.actual_muted));
    assert_eq!(state.actual_muted.iter().filter(|row| row.muted).count(), 1);
    let restored = state.output_restore_calls.last().expect("outputs restored");
    assert!(mute_states_match(&original, &restored.tracks));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_mid_cut_restores_original_track_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.sequence.tracks[1].muted = true;
    let original = host.sequence.mute_states();
    host.state.lock().unwrap().actual_muted = original.clone();
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(
        callbacks.clone(),
        ScriptedSampler::new(Vec::new(), normal_sample()),
    );
    *callbacks.cancel_on_progress.lock().unwrap() = Some((run_time.cancel.clone(), 0));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Cancelled);
    assert_eq!(report.batches_applied, 1);
    let state = host.state.lock().unwrap();
    assert!(state.muted_samples_during_cut.iter().all(|muted| *muted));
    assert!(mute_states_match(&original, &state.actual_muted));
    assert_eq!(state.output_restore_calls.len(), 1);
    assert!(mute_states_match(
        &original,
        &state.output_restore_calls[0].tracks
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_vad_model_falls_back_to_energy_analysis() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), true);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let mut run_request = request(dir.path());
    run_request.vad_model_path = Some(dir.path().join("missing-silero-v6.onnx"));
    let report = execute_silence_run(&host, &run_request, &run_time)
        .await
        .expect("energy fallback run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert!(report.saved_ms > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_component_alone_does_not_select_the_parked_uxp_cut() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), true);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    assert!(!run_time.uxp_dev, "dev switch defaults off");
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.cut_path, CutPath::Fallback);
    let state = host.state.lock().unwrap();
    assert!(
        state.uxp_cut_calls.is_empty(),
        "the parked UXP cut must not run when the dev switch is off"
    );
    assert_eq!(state.cut_calls.len(), report.batches_total as usize);
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_path_uses_uxp_batches_and_keeps_lock_check() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), true);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime_uxp_dev(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.cut_path, CutPath::Uxp);
    assert!(!report.restore_offered);
    assert_eq!(report.batches_total, report.batches_applied);
    assert!(report.batches_applied > 0);
    let verification = report.verification.as_ref().expect("verification");
    assert!(verification.passed, "verification: {verification:?}");
    assert_eq!(report.markers_match, Some(true));
    assert_eq!(report.transitions_match, Some(true));
    assert!(report.transitions_report.is_some());
    assert!(report.markers_report.is_some());
    let state = host.state.lock().unwrap();
    assert_eq!(state.backup_calls, 1);
    assert!(
        state.cut_calls.is_empty(),
        "CEP cut.batch must not run on the UXP path"
    );
    assert_eq!(state.uxp_cut_calls.len(), report.batches_total as usize);
    let mut saw_clone = false;
    let mut saw_set_end = false;
    let mut saw_set_out = false;
    let mut saw_set_in = false;
    let mut saw_move = false;
    let mut action_total = 0_u32;
    for (index, call) in state.uxp_cut_calls.iter().enumerate() {
        assert!(call.request_id.starts_with("svf-run-"));
        assert_eq!(call.request_id, state.uxp_cut_calls[0].request_id);
        assert_eq!(call.batch_index, index as u32);
        assert_eq!(call.batch_count, report.batches_total);
        assert_eq!(call.sequence_id, "seq-1");
        assert_eq!(call.expected_before.len(), 1);
        assert_eq!(
            call.expected_before[0].track,
            uxp_fake_track(&call.transaction)
        );
        let actions = uxp_fake_actions(&call.transaction);
        assert!((1..=100).contains(&actions));
        assert_eq!(call.last_batch, index + 1 == state.uxp_cut_calls.len());
        action_total += actions as u32;
        match &call.transaction {
            UxpCutTransaction::Clone { .. } => saw_clone = true,
            UxpCutTransaction::SetEnd { .. } => saw_set_end = true,
            UxpCutTransaction::SetOut { .. } => saw_set_out = true,
            UxpCutTransaction::SetIn { .. } => saw_set_in = true,
            UxpCutTransaction::Move { .. } => saw_move = true,
            UxpCutTransaction::RemoveOriginals { .. } => {}
        }
    }
    assert!(saw_clone && saw_set_end && saw_set_out && saw_set_in && saw_move);
    assert_eq!(report.operations, action_total);
    // The UXP path takes no temporary locks but still checks/restores the
    // original lock state after the cut.
    assert_eq!(state.lock_restore_calls.len(), 1);
    assert_eq!(
        state.lock_restore_calls[0].tracks,
        host.sequence.lock_states()
    );
    assert_eq!(
        report
            .phases
            .iter()
            .filter(|phase| phase.phase == "locksRestore")
            .count(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_path_timeout_stops_at_boundary_and_keeps_lock_check() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    *host.uxp_timeout_batch.lock().unwrap() = Some(1);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime_uxp_dev(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::TimedOut, "report: {report:?}");
    assert_eq!(report.error_code.as_deref(), Some("host_timeout"));
    assert!(report.restore_offered);
    assert_eq!(report.batches_applied, 1);
    let state = host.state.lock().unwrap();
    assert_eq!(state.uxp_cut_calls.len(), 2);
    assert!(state.cut_calls.is_empty());
    assert_eq!(state.lock_restore_calls.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_path_retries_intermittent_invalid_action_handle() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    host.uxp_fail_once.store(true, Ordering::SeqCst);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime_uxp_dev(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.cut_path, CutPath::Uxp);
    assert_eq!(report.uxp_batch_retries, 1);
    assert_eq!(report.batches_applied, report.batches_total);
    let verification = report.verification.as_ref().expect("verification");
    assert!(verification.passed, "verification: {verification:?}");
    let state = host.state.lock().unwrap();
    assert!(state.cut_calls.is_empty());
    assert_eq!(state.uxp_cut_calls.len(), report.batches_total as usize + 1);
    // The failed attempt happened before any transaction; the retried
    // request carries the same batch index and expected track count.
    assert_eq!(
        state.uxp_cut_calls[0].batch_index,
        state.uxp_cut_calls[1].batch_index
    );
    assert_eq!(
        state.uxp_cut_calls[0].expected_before,
        state.uxp_cut_calls[1].expected_before
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_path_batch_error_reports_structured_code_and_offers_restore() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    *host.uxp_error_batch.lock().unwrap() = Some(0);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime_uxp_dev(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Failed, "report: {report:?}");
    assert_eq!(report.error_code.as_deref(), Some("uxp_batch_failed"));
    assert!(report.restore_offered);
    assert_eq!(report.batches_applied, 0);
    let state = host.state.lock().unwrap();
    assert_eq!(state.uxp_cut_calls.len(), 1);
    assert!(state.cut_calls.is_empty());
    assert_eq!(state.lock_restore_calls.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn host_render_fallback_runs_when_decode_fails() {
    let dir = tempfile::tempdir().unwrap();
    let host = build_host(
        &dir.path().join("unused.wav"),
        "missing/fixture-audio.wav",
        false,
    );
    let _ = &host;
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.decode_source, "hostRender");
    assert!(report.saved_ms > 0);
    let state = host.state.lock().unwrap();
    assert_eq!(state.render_calls, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn host_render_flag_forces_fallback_even_when_the_file_decodes() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.audio_map.clips[0].host_render = true;
    host.render_silent_middle.store(true, Ordering::SeqCst);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.decode_source, "hostRender");
    let state = host.state.lock().unwrap();
    assert_eq!(state.render_calls, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn backup_failure_blocks_the_run_before_any_cut() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    host.fail_backup.store(true, Ordering::SeqCst);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Failed);
    assert_eq!(report.error_code.as_deref(), Some("backup_failed"));
    assert!(!report.restore_offered);
    assert!(report.verification.is_none());
    let state = host.state.lock().unwrap();
    assert_eq!(state.backup_calls, 1);
    assert!(state.cut_calls.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn timeout_mid_run_stops_at_batch_boundary_and_offers_restore() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    *host.timeout_batch.lock().unwrap() = Some(1);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::TimedOut);
    assert_eq!(report.error_code.as_deref(), Some("host_timeout"));
    assert_eq!(report.batches_applied, 1);
    assert!(report.batches_total > 1);
    assert!(report.restore_offered);
    let state = host.state.lock().unwrap();
    assert_eq!(
        state.cut_calls.len(),
        2,
        "no batch is sent after the timeout"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_between_batches_stops_before_the_next_batch() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(
        callbacks.clone(),
        ScriptedSampler::new(Vec::new(), normal_sample()),
    );
    *callbacks.cancel_on_progress.lock().unwrap() = Some((run_time.cancel.clone(), 0));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Cancelled);
    assert_eq!(report.error_code.as_deref(), Some("cancelled"));
    assert_eq!(report.batches_applied, 1);
    assert!(report.restore_offered);
    {
        let state = host.state.lock().unwrap();
        assert_eq!(state.cut_calls.len(), 1);
        assert_eq!(state.backup_calls, 1);
    }

    // Cancelling before the first batch stops without offering restore (no edit ran).
    let host2 = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks2 = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time2 = runtime(
        callbacks2,
        ScriptedSampler::new(Vec::new(), normal_sample()),
    );
    run_time2.cancel.cancel();
    let report2 = execute_silence_run(&host2, &request(dir.path()), &run_time2)
        .await
        .expect("run");
    assert_eq!(report2.status, RunStatus::Cancelled);
    assert_eq!(report2.batches_applied, 0);
    assert!(!report2.restore_offered);
    assert!(host2.state.lock().unwrap().cut_calls.is_empty());

    // Cancel during the last batch still stops after that batch and offers restore.
    let host3 = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks3 = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time3 = runtime(
        callbacks3.clone(),
        ScriptedSampler::new(Vec::new(), normal_sample()),
    );
    *callbacks3.cancel_on_last_batch.lock().unwrap() = Some(run_time3.cancel.clone());
    let report3 = execute_silence_run(&host3, &request(dir.path()), &run_time3)
        .await
        .expect("run");
    assert_eq!(report3.status, RunStatus::Cancelled);
    assert_eq!(report3.error_code.as_deref(), Some("cancelled"));
    assert_eq!(report3.batches_applied, report3.batches_total);
    assert!(report3.restore_offered);
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_after_cut_verifies_clips_markers_and_transitions() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), true);
    let before_clips = host.state.lock().unwrap().clips.clone();
    let before_markers = host.state.lock().unwrap().markers.clone();
    let before_transitions = host.state.lock().unwrap().transitions.clone();
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let run = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(run.status, RunStatus::Completed);
    assert_ne!(host.state.lock().unwrap().clips, before_clips);
    assert_eq!(run.sequence_bin_path.as_deref(), Some("root"));
    let captured_baseline = run.restore_baseline.as_ref().expect("cut-time baseline");
    assert_eq!(captured_baseline.clips, before_clips);
    assert_eq!(captured_baseline.markers, before_markers);
    assert_eq!(captured_baseline.transitions, before_transitions);
    let reads_before_restore = host.state.lock().unwrap().clips_read_calls.len();

    let restore = execute_restore(
        &host,
        &RestoreRequest {
            sequence_id: "seq-1".to_string(),
            sequence_name: "Test sequence".to_string(),
            backup_name: "backup-1".to_string(),
            backup_sequence_id: Some("backup-seq-1".to_string()),
            sequence_bin_path: None,
            restore_baseline: None,
        },
    )
    .await
    .expect("restore");
    assert_eq!(restore.status, "completed", "report: {restore:?}");
    assert_eq!(restore.baseline_source, "backupRead");
    assert_eq!(restore.error_code, None);
    assert_eq!(restore.sequence_id, "backup-seq-1");
    assert_eq!(restore.previous_sequence_id, "seq-1");
    assert_eq!(restore.cleared, 0);
    assert_eq!(restore.cloned, before_clips.len() as u64);
    assert_eq!(restore.expected_clips, before_clips.len());
    assert!(restore.verification.passed);
    assert_eq!(restore.verification.difference_count, 0);
    assert!(restore.markers_match);
    assert!(restore.transitions_match);
    assert_eq!(restore.transitions_expected, before_transitions.len());
    assert!(restore.transitions_report.is_none());
    assert!(restore.markers_report.is_none());
    assert_eq!(restore.references_repointed, 2);
    assert!(restore.unresolved_references.is_empty());
    assert!(restore.old_deleted);
    assert!(restore.project_saved);
    assert!(restore
        .identity
        .as_ref()
        .is_some_and(|identity| identity.compared));
    let phase_names: Vec<&str> = restore
        .phases
        .iter()
        .map(|phase| phase.phase.as_str())
        .collect();
    for expected in [
        "restoreSwapPrepare",
        "restoreSwapBaselineRead",
        "restoreSwapRename",
        "restoreSwapRepoint",
        "restoreSwapDelete",
        "restoreSwapFinalize",
        "restoreSwapReadBack",
        "report",
    ] {
        assert!(phase_names.contains(&expected), "missing phase {expected}");
    }
    let state = host.state.lock().unwrap();
    assert_eq!(state.clips, before_clips);
    assert_eq!(state.markers, before_markers);
    assert_eq!(state.transitions, before_transitions);
    assert_eq!(state.restore_prepare_requests.len(), 0);
    let new_reads = &state.clips_read_calls[reads_before_restore..];
    assert_eq!(
        new_reads.len(),
        2,
        "fallback restore reads the backup baseline and then the read-back"
    );
    assert!(new_reads
        .iter()
        .all(|read| read.sequence_id == "backup-seq-1"));
    assert_eq!(new_reads[0].request_id, "restore-swap-baseline");
    assert_eq!(new_reads[1].request_id, "restore-swap-readback");
    let swap_phases: Vec<&str> = state
        .restore_swap_phases
        .iter()
        .map(|phase| phase.phase.as_str())
        .collect();
    assert_eq!(
        swap_phases,
        vec!["prepare", "rename", "repoint", "delete", "finalize"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_uses_cut_time_baseline_without_rereading_the_backup() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), true);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let run = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    let baseline = run.restore_baseline.clone().expect("cut-time baseline");
    let bin_path = run.sequence_bin_path.clone();
    assert_eq!(bin_path.as_deref(), Some("root"));
    let reads_before_restore = host.state.lock().unwrap().clips_read_calls.len();

    let restore = execute_restore(
        &host,
        &RestoreRequest {
            sequence_id: "seq-1".to_string(),
            sequence_name: "Test sequence".to_string(),
            backup_name: "backup-1".to_string(),
            backup_sequence_id: Some("backup-seq-1".to_string()),
            sequence_bin_path: bin_path.clone(),
            restore_baseline: Some(baseline),
        },
    )
    .await
    .expect("restore");
    assert_eq!(restore.status, "completed", "report: {restore:?}");
    assert_eq!(restore.baseline_source, "cutTime");
    assert!(restore.verification.passed);
    assert!(restore.markers_match);
    assert!(restore.transitions_match);
    let baseline_phase = restore
        .swap_timings
        .iter()
        .find(|phase| phase.phase == "restoreSwapBaselineRead")
        .expect("baseline phase present");
    assert!(
        baseline_phase.elapsed_ms < 50,
        "cut-time baseline should not wait on a host read ({} ms)",
        baseline_phase.elapsed_ms
    );
    let state = host.state.lock().unwrap();
    let new_reads = &state.clips_read_calls[reads_before_restore..];
    assert_eq!(
        new_reads.len(),
        1,
        "only the restored timeline read-back is needed"
    );
    assert_eq!(new_reads[0].request_id, "restore-swap-readback");
    assert!(state
        .restore_swap_phases
        .iter()
        .all(|phase| phase.sequence_bin_path == bin_path));
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_with_wrong_cut_time_baseline_fails_verification() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), true);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let run = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    let mut baseline = run.restore_baseline.clone().expect("cut-time baseline");
    baseline.clips.first_mut().expect("baseline clip").name = "wrong clip".to_string();
    let reads_before_restore = host.state.lock().unwrap().clips_read_calls.len();
    let restore = execute_restore(
        &host,
        &RestoreRequest {
            sequence_id: "seq-1".to_string(),
            sequence_name: "Test sequence".to_string(),
            backup_name: "backup-1".to_string(),
            backup_sequence_id: Some("backup-seq-1".to_string()),
            sequence_bin_path: run.sequence_bin_path.clone(),
            restore_baseline: Some(baseline),
        },
    )
    .await
    .expect("restore");
    assert_eq!(restore.status, "failed");
    assert_eq!(
        restore.error_code.as_deref(),
        Some("restore_verification_failed")
    );
    assert_eq!(restore.baseline_source, "cutTime");
    assert!(!restore.verification.passed);
    assert!(restore.verification.difference_count >= 1);
    let state = host.state.lock().unwrap();
    assert_eq!(
        state.clips_read_calls.len() - reads_before_restore,
        1,
        "the supplied baseline must be used instead of re-reading the backup"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_reports_each_step_and_leaves_the_failed_step_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), true);
    let steps = Arc::new(Mutex::new(Vec::<String>::new()));
    let recorder = steps.clone();
    let report = execute_restore_with_progress(
        &host,
        &RestoreRequest {
            sequence_id: "seq-1".to_string(),
            sequence_name: "Test sequence".to_string(),
            backup_name: "backup-1".to_string(),
            backup_sequence_id: Some("backup-seq-1".to_string()),
            sequence_bin_path: None,
            restore_baseline: None,
        },
        move |step| recorder.lock().unwrap().push(step.to_string()),
    )
    .await
    .expect("restore");
    assert_eq!(report.status, "completed");
    let recorded = steps.lock().unwrap().clone();
    for expected in [
        "restoreSwapPrepare",
        "restoreSwapBaselineRead",
        "restoreSwapRename",
        "restoreSwapRepoint",
        "restoreSwapDelete",
        "restoreSwapFinalize",
        "restoreSwapReadBack",
    ] {
        assert!(
            recorded.iter().any(|step| step == expected),
            "missing step {expected} in {recorded:?}"
        );
    }
    assert_eq!(
        recorded.first().map(String::as_str),
        Some("restoreSwapPrepare")
    );
    assert_eq!(
        recorded.last().map(String::as_str),
        Some("restoreSwapReadBack")
    );

    // A bridge loss mid-restore stops at the failed step; the journal keeps
    // the last recorded step so the next session resumes the restore.
    host.fail_restore_batch.store(true, Ordering::SeqCst);
    let failed_steps = Arc::new(Mutex::new(Vec::<String>::new()));
    let failed_recorder = failed_steps.clone();
    let failed = execute_restore_with_progress(
        &host,
        &RestoreRequest {
            sequence_id: "seq-1".to_string(),
            sequence_name: "Test sequence".to_string(),
            backup_name: "backup-1".to_string(),
            backup_sequence_id: Some("backup-seq-1".to_string()),
            sequence_bin_path: None,
            restore_baseline: None,
        },
        move |step| failed_recorder.lock().unwrap().push(step.to_string()),
    )
    .await;
    assert!(failed.is_err());
    let failed_recorded = failed_steps.lock().unwrap().clone();
    assert_eq!(
        failed_recorded.last().map(String::as_str),
        Some("restoreSwapRepoint")
    );
    assert!(!failed_recorded
        .iter()
        .any(|step| step == "restoreSwapDelete"));
    assert!(!failed_recorded
        .iter()
        .any(|step| step == "restoreSwapReadBack"));
}

#[tokio::test(flavor = "multi_thread")]
async fn low_memory_between_batches_stops_or_continues_on_user_choice() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);

    // Choice StopAndRestore: initial normal, then low after batch 0 -> stops before batch 1.
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(
        callbacks.clone(),
        ScriptedSampler::new(vec![normal_sample(), low_sample()], low_sample()),
    );
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::MemoryStopped);
    assert_eq!(report.error_code.as_deref(), Some("low_memory"));
    assert_eq!(report.batches_applied, 1);
    assert!(report.restore_offered);
    assert_eq!(report.memory_prompts, 1);
    assert_eq!(callbacks.low_calls.load(Ordering::SeqCst), 1);
    assert_eq!(host.state.lock().unwrap().cut_calls.len(), 1);

    // Choice Continue: low after batch 0 prompts once, then normal RAM allows completion.
    let host2 = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks2 = Arc::new(RecordingCallbacks::new(MemoryChoice::Continue));
    let run_time2 = runtime(
        callbacks2.clone(),
        ScriptedSampler::new(
            vec![normal_sample(), low_sample(), normal_sample()],
            normal_sample(),
        ),
    );
    let report2 = execute_silence_run(&host2, &request(dir.path()), &run_time2)
        .await
        .expect("run");
    assert_eq!(report2.status, RunStatus::Completed, "report: {report2:?}");
    assert_eq!(report2.memory_prompts, 1);
    assert_eq!(callbacks2.low_calls.load(Ordering::SeqCst), 1);
    assert_eq!(report2.batches_applied, report2.batches_total);
}

#[tokio::test(flavor = "multi_thread")]
async fn verification_mismatch_fails_and_offers_restore() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    host.corrupt_after_cut.store(true, Ordering::SeqCst);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Failed);
    assert_eq!(report.error_code.as_deref(), Some("verification_failed"));
    assert!(report.restore_offered);
    let verification = report.verification.as_ref().expect("verification");
    assert!(!verification.passed);
    assert!(verification.difference_count >= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_removable_ranges_returns_no_changes_without_backup() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    write_audio(&wav, false); // continuous tone: no silence
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::NoChanges);
    assert!(report.ranges.is_empty());
    assert!(report.backup_id.is_none());
    let state = host.state.lock().unwrap();
    assert_eq!(state.backup_calls, 0);
    assert!(state.cut_calls.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_request_or_empty_scope_returns_error_before_backup() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));

    let mut bad_modes = request(dir.path());
    bad_modes.track_modes.clear();
    let error = execute_silence_run(&host, &bad_modes, &run_time)
        .await
        .expect_err("no analyse track must fail");
    assert!(matches!(error, Error::Plan(_)));
    assert_eq!(host.state.lock().unwrap().backup_calls, 0);

    let mut empty_scope = request(dir.path());
    empty_scope.scope = ScopeMode::InOut;
    let mut host2 = build_host(&wav, &wav.to_string_lossy(), false);
    host2.scope.ranges.clear();
    let error2 = execute_silence_run(&host2, &empty_scope, &run_time)
        .await
        .expect_err("empty scope must fail");
    assert!(matches!(error2, Error::Host { ref code, .. } if code == "empty_scope"));
    assert_eq!(host2.state.lock().unwrap().backup_calls, 0);
    let _ = (
        NoopCallbacks,
        frames(1),
        Tick::from_ms(1),
        TickRange {
            start: Tick(0),
            end: Tick(1),
        },
        MarkerMove {
            name: String::new(),
            comments: String::new(),
            from: Tick(0),
            to: Tick(0),
        },
        MarkerDelete {
            name: String::new(),
            comments: String::new(),
            from: Tick(0),
        },
        TICKS_PER_MS,
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn success_restores_original_track_locks_and_keeps_user_locked_tracks_locked() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    // The user had A2 locked before the run.
    host.sequence.tracks[1].locked = true;
    host.state.lock().unwrap().actual_locks = host.sequence.lock_states();
    let original = host.sequence.lock_states();
    assert!(original.iter().any(|row| row.locked));
    // Simulate a temporary lock left on V1 by a batch.
    let v1 = TrackRef {
        kind: TrackKind::Video,
        index: 0,
    };
    *host.leak_lock.lock().unwrap() = Some(TrackLockState {
        track: v1,
        locked: true,
    });
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    let state = host.state.lock().unwrap();
    assert!(
        lock_states_match(&original, &state.actual_locks),
        "{:?}",
        state.actual_locks
    );
    assert_eq!(
        state
            .actual_locks
            .iter()
            .find(|row| row.track == v1)
            .map(|row| row.locked),
        Some(false)
    );
    assert_eq!(state.actual_locks.last().map(|row| row.locked), Some(true));
    let last = state.lock_restore_calls.last().expect("locks restored");
    assert!(lock_states_match(&original, &last.tracks));
    assert!(!last.request_id.is_empty());
    assert!(report
        .phases
        .iter()
        .any(|phase| phase.phase == "locksRestore"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_between_batches_restores_original_track_locks() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.sequence.tracks[1].locked = true;
    host.state.lock().unwrap().actual_locks = host.sequence.lock_states();
    let original = host.sequence.lock_states();
    *host.leak_lock.lock().unwrap() = Some(TrackLockState {
        track: TrackRef {
            kind: TrackKind::Video,
            index: 0,
        },
        locked: true,
    });
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(
        callbacks.clone(),
        ScriptedSampler::new(Vec::new(), normal_sample()),
    );
    *callbacks.cancel_on_progress.lock().unwrap() = Some((run_time.cancel.clone(), 0));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Cancelled, "report: {report:?}");
    let state = host.state.lock().unwrap();
    assert!(
        lock_states_match(&original, &state.actual_locks),
        "{:?}",
        state.actual_locks
    );
    assert_eq!(state.lock_restore_calls.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn timeout_restores_original_track_locks() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.sequence.tracks[1].locked = true;
    host.state.lock().unwrap().actual_locks = host.sequence.lock_states();
    let original = host.sequence.lock_states();
    *host.timeout_batch.lock().unwrap() = Some(0);
    *host.leak_lock.lock().unwrap() = Some(TrackLockState {
        track: TrackRef {
            kind: TrackKind::Video,
            index: 0,
        },
        locked: true,
    });
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::TimedOut, "report: {report:?}");
    let state = host.state.lock().unwrap();
    assert!(
        lock_states_match(&original, &state.actual_locks),
        "{:?}",
        state.actual_locks
    );
    assert_eq!(state.lock_restore_calls.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_error_restores_original_track_locks() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), false);
    host.sequence.tracks[1].locked = true;
    host.state.lock().unwrap().actual_locks = host.sequence.lock_states();
    let original = host.sequence.lock_states();
    *host.error_batch.lock().unwrap() = Some(0);
    *host.leak_lock.lock().unwrap() = Some(TrackLockState {
        track: TrackRef {
            kind: TrackKind::Video,
            index: 0,
        },
        locked: true,
    });
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Failed, "report: {report:?}");
    assert_eq!(report.error_code.as_deref(), Some("batch_failed"));
    assert!(report.restore_offered);
    let state = host.state.lock().unwrap();
    assert!(
        lock_states_match(&original, &state.actual_locks),
        "{:?}",
        state.actual_locks
    );
    assert_eq!(state.lock_restore_calls.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn closed_bridge_mid_batch_maps_to_host_disconnected() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let host = build_host(&wav, &wav.to_string_lossy(), false);
    *host.closed_batch.lock().unwrap() = Some(0);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Failed, "report: {report:?}");
    assert_eq!(report.error_code.as_deref(), Some("host_disconnected"));
    assert!(report.restore_offered);
}

#[tokio::test(flavor = "multi_thread")]
async fn uxp_unchanged_transition_verifies_from_transitions_read() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("late-silence.wav");
    let rate = 16_000_u32;
    let mut samples = Vec::with_capacity(rate as usize * 3);
    for index in 0..rate as usize * 3 {
        let ms = index as f64 * 1000.0 / rate as f64;
        let silent = (2400.0..2800.0).contains(&ms);
        if silent {
            samples.push(0.0_f32);
        } else {
            let phase = 2.0 * std::f32::consts::PI * 440.0 * index as f32 / rate as f32;
            samples.push(0.25 * phase.sin());
        }
    }
    core_audio::testing::write_wav(
        &wav,
        rate,
        1,
        &samples,
        core_audio::testing::WavFormat::Pcm16,
    )
    .expect("write wav");
    let mut host = build_host(&wav, &wav.to_string_lossy(), true);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    {
        let mut state = host.state.lock().unwrap();
        state.markers.clear();
        state.transitions = vec![TransitionInfo {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            name: "Cross Dissolve".to_string(),
            start: frames(10),
            end: frames(15),
        }];
    }
    // Real UXP clips.read returns transitions: []; the earlier transitions_read
    // verified the unchanged transition and must be kept as the readback.
    host.hide_readback_transitions.store(true, Ordering::SeqCst);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime_uxp_dev(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Completed, "report: {report:?}");
    assert_eq!(report.transitions_match, Some(true));
    assert!(report.transitions_report.is_none());
    assert!(!report.restore_offered);
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_transition_readback_fails_verification() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("audio.wav");
    write_audio(&wav, true);
    let mut host = build_host(&wav, &wav.to_string_lossy(), true);
    host.components = vec![BridgeComponent::Cep, BridgeComponent::Uxp];
    {
        let mut state = host.state.lock().unwrap();
        state.markers.clear();
        state.transitions = vec![TransitionInfo {
            track: TrackRef {
                kind: TrackKind::Video,
                index: 0,
            },
            name: "Cross Dissolve".to_string(),
            start: frames(23),
            end: frames(25),
        }];
    }
    // The removal before this transition shifts its expected position; UXP
    // moves do not move it, so transitions_apply runs. With both the apply
    // report and UXP clips.read hiding transitions, no transition readback
    // exists and verification must fail.
    host.hide_readback_transitions.store(true, Ordering::SeqCst);
    let callbacks = Arc::new(RecordingCallbacks::new(MemoryChoice::StopAndRestore));
    let run_time = runtime_uxp_dev(callbacks, ScriptedSampler::new(Vec::new(), normal_sample()));
    let report = execute_silence_run(&host, &request(dir.path()), &run_time)
        .await
        .expect("run");
    assert_eq!(report.status, RunStatus::Failed, "report: {report:?}");
    assert_eq!(report.error_code.as_deref(), Some("verification_failed"));
    assert_eq!(report.transitions_match, Some(false));
    assert!(report.restore_offered);
}
