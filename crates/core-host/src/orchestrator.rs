//! Silence run orchestration shared by the Tauri command and the bench CLI.
//!
//! Steps (card T5a M1.3): audio map + decode (with host-render fallback),
//! silence analysis, `backup.create`, planned batches with cancel and memory
//! checks between batches, transitions/markers application, clip read-back
//! and verification, and a timed run report.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::adapter::HostAdapter;
use crate::error::{Error, Result};
use crate::memory::{
    low_memory_text, MemoryChoice, MemoryPrompt, MemorySample, MemorySampler, SysInfoSampler,
    MB_PER_CUT_MEASURED,
};
use crate::planner::{plan_cut, verify_clips, ClipVerification, CutPlanInput, ScopeLimit};
use crate::protocol::{
    lock_states_match, mute_states_match, AudioRenderRequest, BridgeComponent, ClipInfo,
    ClipsReadRequest, CutBatchRequest, LocksRestoreRequest, MarkerInfo, MarkersApplyRequest,
    OutputsRestoreRequest, RestoreBaseline, ScopeMode, Tick, TickRange, TrackConfig, TrackKind,
    TrackLockState, TrackMode, TrackMuteState, TrackRef, TransitionInfo, TransitionReAdd,
    TransitionsApplyRequest, TransitionsReadRequest, UxpCutBatchRequest,
};

static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Per-track mode request keyed by host track id (`A1`, `V1`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackModeChoice {
    /// Host track id.
    pub track_id: String,
    /// Requested mode.
    pub mode: TrackMode,
}

/// Inputs for one silence run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    /// Selected scope mode.
    pub scope: ScopeMode,
    /// Per-track modes; omitted tracks default to Follow (locked tracks are
    /// forced untouched by the planner).
    #[serde(default)]
    pub track_modes: Vec<TrackModeChoice>,
    /// Silence detection settings.
    pub settings: core_audio::SilenceSettings,
    /// Maximum removal ranges per cut batch (0 uses the planner default).
    #[serde(default)]
    pub batch_range_limit: u32,
    /// Folder for temporary host-render WAV files.
    pub work_dir: PathBuf,
    /// Path to the installed Silero v6 ONNX model. Product runs always set
    /// this; legacy callers without it keep the energy-only analyzer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vad_model_path: Option<PathBuf>,
    /// Explicit set of track outputs to disable while the cut runs. `None`
    /// uses the product default (every track with an original output state);
    /// `Some([])` disables none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_output_tracks: Option<Vec<TrackRef>>,
}

/// Cancellation flag checked between batches.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    /// Create a fresh token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation; takes effect at the next batch boundary.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    /// True when cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Progress event for the UI and bench logs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunProgress {
    /// Stage name: `analysing`, `backing_up`, `cutting`, `done`.
    pub stage: String,
    /// Completion percent 0..100.
    pub percent: u8,
    /// Optional detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Optional batch index while cutting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_index: Option<u32>,
    /// Backup id once the backup sequence exists; lets callers journal a run
    /// before the first cut batch starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_id: Option<String>,
    /// Host sequence id of the backup clone, once it exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_id: Option<String>,
    /// Full bin path of the working sequence captured at backup time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_bin_path: Option<String>,
    /// Pre-cut timeline baseline captured once for restore verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_baseline: Option<RestoreBaseline>,
}

/// UI callbacks used by run orchestration.
#[async_trait]
pub trait RunCallbacks: Send + Sync {
    /// One progress event.
    async fn on_progress(&self, progress: RunProgress);
    /// Sequence identity once the run has read it, before any progress that
    /// may create a crash-journal entry. Default ignores it.
    async fn on_sequence(&self, _sequence: &crate::protocol::SequenceInfo) {}
    /// Low free RAM between batches; the user chooses continue or stop/restore.
    async fn on_low_memory(&self, prompt: MemoryPrompt) -> MemoryChoice;
}

/// Default callbacks: ignore progress and stop/restore on low memory.
pub struct NoopCallbacks;

#[async_trait]
impl RunCallbacks for NoopCallbacks {
    async fn on_progress(&self, _progress: RunProgress) {}
    async fn on_low_memory(&self, _prompt: MemoryPrompt) -> MemoryChoice {
        MemoryChoice::StopAndRestore
    }
}

/// Runtime collaborators for one run (sampler, callbacks, cancellation).
pub struct RunRuntime {
    /// Cancellation flag checked between batches.
    pub cancel: CancelToken,
    /// Progress and low-memory callbacks.
    pub callbacks: Arc<dyn RunCallbacks>,
    /// Memory sampler.
    pub sampler: Arc<dyn MemorySampler>,
    /// MB-per-cut factor used for memory projections (measured in M5).
    pub mb_per_cut: f64,
    /// Source label of the factor.
    pub mb_per_cut_source: String,
    /// Delay before retrying a UXP batch after the host's intermittent
    /// invalid-action-handle error (milliseconds).
    pub uxp_retry_delay_ms: u64,
    /// Dev-only UXP cut switch. Ignored unless the `uxp-dev` feature was
    /// compiled in; product release builds always run the stable CEP path.
    pub uxp_dev: bool,
}

impl RunRuntime {
    /// Production runtime with the sysinfo sampler and measured MB-per-cut factor.
    pub fn production(callbacks: Arc<dyn RunCallbacks>) -> Self {
        Self {
            cancel: CancelToken::new(),
            callbacks,
            sampler: Arc::new(SysInfoSampler::new()),
            mb_per_cut: MB_PER_CUT_MEASURED,
            mb_per_cut_source: "measured-m5".to_string(),
            uxp_retry_delay_ms: 5_000,
            uxp_dev: crate::dev_switch::uxp_dev_enabled(),
        }
    }
}

/// Final run status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    /// Cut applied and verification matched.
    Completed,
    /// Analysis found no removable ranges; nothing was edited.
    NoChanges,
    /// Cancelled at a batch boundary.
    Cancelled,
    /// A host call or verification failed.
    Failed,
    /// A host request timed out; stopped at a batch boundary.
    TimedOut,
    /// The user stopped at a low-memory batch boundary.
    MemoryStopped,
}

/// One timed phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseTiming {
    /// Phase name.
    pub phase: String,
    /// Elapsed milliseconds.
    pub elapsed_ms: u64,
}

/// Cut path used by a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CutPath {
    /// Dev-only UXP clone/trim/move cut (parked; never reachable in release).
    Uxp,
    /// Stable sequence-razor path executed by CEP (always used in release).
    Fallback,
}

impl CutPath {
    /// Stable report label.
    pub fn label(self) -> &'static str {
        match self {
            CutPath::Uxp => "uxp",
            CutPath::Fallback => "fallback",
        }
    }
}

/// Complete run report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    /// Unique run id.
    pub run_id: String,
    /// Final status.
    pub status: RunStatus,
    /// Stable error code when status is Failed/TimedOut/MemoryStopped/Cancelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Human-readable error message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    /// Sequence id.
    pub sequence_id: String,
    /// Sequence name.
    pub sequence_name: String,
    /// Backup id created before the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_id: Option<String>,
    /// Backup sequence name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_name: Option<String>,
    /// Host sequence id of the backup clone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_id: Option<String>,
    /// Full bin path of the working sequence captured at backup time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_bin_path: Option<String>,
    /// Pre-cut timeline baseline captured for restore verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_baseline: Option<RestoreBaseline>,
    /// True when the report offers Restore for the backup.
    pub restore_offered: bool,
    /// Frame-aligned removal ranges in ticks.
    pub ranges: Vec<TickRange>,
    /// Total milliseconds saved by the analysis.
    pub saved_ms: u64,
    /// Detected/used threshold in dBFS.
    pub detected_db: f32,
    /// True when the safe fallback threshold was used.
    pub threshold_fallback: bool,
    /// `decode` or `hostRender` (or `mixed` when only some ranges fell back).
    pub decode_source: String,
    /// Cut path selected for the run (`uxp` or `fallback`).
    pub cut_path: CutPath,
    /// Planned operation count.
    pub operations: u32,
    /// Total batches planned.
    pub batches_total: u32,
    /// Batches applied successfully.
    pub batches_applied: u32,
    /// Retry attempts made after the host's intermittent UXP action-handle
    /// error (`item_handle_invalid`).
    #[serde(default)]
    pub uxp_batch_retries: u32,
    /// Results of applied cut batches.
    pub batch_reports: Vec<crate::protocol::BatchReport>,
    /// Transition step report when it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions_report: Option<crate::protocol::BatchReport>,
    /// Marker step report when it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers_report: Option<crate::protocol::BatchReport>,
    /// Number of expected clips.
    pub expected_clips: usize,
    /// Clip list verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<ClipVerification>,
    /// Marker read-back match when checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers_match: Option<bool>,
    /// Transition read-back match when the host supplied a read-back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions_match: Option<bool>,
    /// Timed phases.
    pub phases: Vec<PhaseTiming>,
    /// Memory samples recorded at start, between batches and at the end.
    pub memory_samples: Vec<MemorySample>,
    /// Number of low-memory prompts shown.
    pub memory_prompts: u32,
    /// MB-per-cut factor used for projections.
    pub mb_per_cut: f64,
    /// Factor source label.
    pub mb_per_cut_source: String,
    /// Wall time in milliseconds.
    pub wall_ms: u64,
}

fn new_run_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("svf-run-{nanos}-{sequence}")
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn canonical_marker_key(marker: &MarkerInfo) -> (u64, String, String) {
    (marker.start.0, marker.name.clone(), marker.comments.clone())
}

fn markers_match(expected: &[MarkerInfo], actual: &[MarkerInfo]) -> bool {
    let mut left = expected.to_vec();
    let mut right = actual.to_vec();
    left.sort_by_key(canonical_marker_key);
    right.sort_by_key(canonical_marker_key);
    left == right
}

fn transitions_match(expected: &[TransitionInfo], actual: &[TransitionInfo]) -> bool {
    let key = |transition: &TransitionInfo| {
        (
            transition.track.kind as u8,
            transition.track.index,
            transition.start.0,
            transition.end.0,
            transition.name.clone(),
        )
    };
    let mut left = expected.to_vec();
    let mut right = actual.to_vec();
    left.sort_by_key(key);
    right.sort_by_key(key);
    left == right
}

fn all_tracks(sequence: &crate::protocol::SequenceInfo) -> Vec<TrackRef> {
    let mut tracks = Vec::new();
    for (index, _) in sequence.video_tracks.iter().enumerate() {
        tracks.push(TrackRef {
            kind: TrackKind::Video,
            index: index as u32,
        });
    }
    for (index, _) in sequence.tracks.iter().enumerate() {
        tracks.push(TrackRef {
            kind: TrackKind::Audio,
            index: index as u32,
        });
    }
    tracks
}

fn build_track_configs(
    sequence: &crate::protocol::SequenceInfo,
    request: &RunRequest,
) -> Vec<TrackConfig> {
    let choice = |id: &str| {
        request
            .track_modes
            .iter()
            .find(|choice| choice.track_id == id)
            .map(|choice| choice.mode)
    };
    let mut configs = Vec::new();
    for (index, track) in sequence.video_tracks.iter().enumerate() {
        let id = if track.id.is_empty() {
            format!("V{}", index + 1)
        } else {
            track.id.clone()
        };
        configs.push(TrackConfig {
            track: TrackRef {
                kind: TrackKind::Video,
                index: index as u32,
            },
            name: track.name.clone(),
            locked: track.locked,
            mode: choice(&id).unwrap_or(TrackMode::Follow),
        });
    }
    for (index, track) in sequence.tracks.iter().enumerate() {
        let id = if track.id.is_empty() {
            format!("A{}", index + 1)
        } else {
            track.id.clone()
        };
        configs.push(TrackConfig {
            track: TrackRef {
                kind: TrackKind::Audio,
                index: index as u32,
            },
            name: track.name.clone(),
            locked: track.locked,
            mode: choice(&id).unwrap_or(TrackMode::Follow),
        });
    }
    configs
}

fn to_core_clips(clips: &[crate::protocol::ClipSpec]) -> Vec<core_audio::ClipSpec> {
    clips
        .iter()
        .map(|clip| core_audio::ClipSpec {
            path: PathBuf::from(&clip.path),
            src_in_ms: clip.src_in_ms,
            src_out_ms: clip.src_out_ms,
            timeline_start_ms: clip.timeline_start_ms,
            speed: clip.speed,
            enabled: clip.enabled,
            gain_db: clip.gain_db,
        })
        .collect()
}

fn host_failure_code(error: &Error, fallback: &str) -> String {
    match error {
        Error::Host { code, .. } => code.clone(),
        Error::Timeout => "host_timeout".to_string(),
        Error::Closed | Error::NotConnected => "host_disconnected".to_string(),
        _ => fallback.to_string(),
    }
}

/// Maximum removal ranges per minute of analysed audio that a plan may ask
/// for. A normal 1,000-cut 15-minute run is about 66 ranges/min; the limit is
/// deliberately far outside any plausible silence density.
pub const MAX_RANGES_PER_MINUTE: f64 = 600.0;
/// Maximum planned operations per expected clip. Normal plans use about 3-8
/// operations per expected clip; implausible plans are refused before any
/// host edit or backup.
pub const MAX_OPERATIONS_PER_CLIP: f64 = 50.0;

/// Sanity-check a cut plan before anything is executed or backed up.
///
/// Returns `plan_implausible` when the plan's range density per minute of
/// analysed audio or its operation count per expected clip is far outside the
/// plausible range.
pub fn validate_plan_sanity(
    ranges: usize,
    operations: u32,
    expected_clips: usize,
    analysed_audio_ms: u64,
) -> Result<()> {
    let minutes = (analysed_audio_ms.max(1) as f64) / 60_000.0;
    let ranges_per_minute = ranges as f64 / minutes;
    if ranges > 0 && ranges_per_minute > MAX_RANGES_PER_MINUTE {
        return Err(Error::Host {
            code: "plan_implausible".to_string(),
            message: format!(
                "plan has {ranges} removal ranges over {minutes:.2} min of analysed audio ({ranges_per_minute:.1} ranges/min, limit {MAX_RANGES_PER_MINUTE:.1})"
            ),
        });
    }
    if expected_clips > 0 && operations as f64 / expected_clips as f64 > MAX_OPERATIONS_PER_CLIP {
        return Err(Error::Host {
            code: "plan_implausible".to_string(),
            message: format!(
                "plan has {operations} operations for {expected_clips} expected clips ({:.1} per clip, limit {MAX_OPERATIONS_PER_CLIP:.1})",
                operations as f64 / expected_clips as f64
            ),
        });
    }
    Ok(())
}

async fn failure_report(
    mut report: RunReport,
    status: RunStatus,
    code: &str,
    message: impl Into<String>,
    restore_offered: bool,
) -> RunReport {
    report.status = status;
    report.error_code = Some(code.to_string());
    report.error_message = Some(message.into());
    report.restore_offered = restore_offered;
    report
}

/// Execute one silence run through the typed host adapter.
pub async fn execute_silence_run<H: HostAdapter + ?Sized>(
    host: &H,
    request: &RunRequest,
    runtime: &RunRuntime,
) -> Result<RunReport> {
    let started = Instant::now();
    let run_id = new_run_id();
    let mut phases: Vec<PhaseTiming> = Vec::new();
    let mut report = RunReport {
        run_id: run_id.clone(),
        status: RunStatus::Failed,
        error_code: None,
        error_message: None,
        sequence_id: String::new(),
        sequence_name: String::new(),
        backup_id: None,
        backup_sequence_id: None,
        sequence_bin_path: None,
        restore_baseline: None,
        backup_sequence_name: None,
        restore_offered: false,
        ranges: Vec::new(),
        saved_ms: 0,
        detected_db: 0.0,
        threshold_fallback: false,
        decode_source: "decode".to_string(),
        cut_path: CutPath::Fallback,
        operations: 0,
        batches_total: 0,
        batches_applied: 0,
        uxp_batch_retries: 0,
        batch_reports: Vec::new(),
        transitions_report: None,
        markers_report: None,
        expected_clips: 0,
        verification: None,
        markers_match: None,
        transitions_match: None,
        phases: Vec::new(),
        memory_samples: Vec::new(),
        memory_prompts: 0,
        mb_per_cut: runtime.mb_per_cut,
        mb_per_cut_source: runtime.mb_per_cut_source.clone(),
        wall_ms: 0,
    };

    // Step 1: scope, audio map, decode (with host-render fallback) and analysis.
    let decode_started = Instant::now();
    runtime
        .callbacks
        .on_progress(RunProgress {
            stage: "analysing".to_string(),
            percent: 2,
            message: Some("Reading the sequence and audio map".to_string()),
            batch_index: None,
            backup_id: None,
            backup_sequence_id: None,
            sequence_bin_path: None,
            restore_baseline: None,
        })
        .await;
    let sequence = host.sequence_get().await?;
    let original_locks: Vec<TrackLockState> = sequence.lock_states();
    let original_muted: Vec<TrackMuteState> = sequence.mute_states();
    let output_disable_tracks: Vec<TrackRef> = request
        .disable_output_tracks
        .clone()
        .unwrap_or_else(|| original_muted.iter().map(|row| row.track).collect());
    runtime.callbacks.on_sequence(&sequence).await;
    report.sequence_id = sequence.id.clone();
    report.sequence_name = sequence.name.clone();
    let ticks_per_frame = sequence
        .ticks_per_frame
        .map(|tick| tick.0)
        .filter(|value| *value > 0)
        .ok_or_else(|| Error::Host {
            code: "sequence_timebase_missing".to_string(),
            message: "the host did not report ticksPerFrame for the active sequence".to_string(),
        })?;
    let configs = build_track_configs(&sequence, request);
    let analyse_tracks: Vec<&TrackConfig> = configs
        .iter()
        .filter(|config| {
            config.track.kind == TrackKind::Audio
                && !config.locked
                && config.mode == TrackMode::Analyse
        })
        .collect();
    if analyse_tracks.is_empty() {
        return Err(Error::Plan(
            "at least one unlocked audio track must be analyse".to_string(),
        ));
    }
    let analyse_ids: Vec<String> = analyse_tracks
        .iter()
        .map(|config| {
            let audio = &sequence.tracks[config.track.index as usize];
            if audio.id.is_empty() {
                format!("A{}", config.track.index + 1)
            } else {
                audio.id.clone()
            }
        })
        .collect();
    let selection = host.scope_get(request.scope).await?;
    if selection.ranges.is_empty() {
        return Err(Error::Host {
            code: "empty_scope".to_string(),
            message: "the host returned no range for the selected scope".to_string(),
        });
    }
    let audio_map = host.audio_map(&analyse_ids).await?;
    phases.push(PhaseTiming {
        phase: "audioMapDecode".to_string(),
        elapsed_ms: elapsed_ms(decode_started),
    });
    if audio_map.clips.is_empty() {
        return Err(Error::Host {
            code: "no_audio_scope".to_string(),
            message: "the selected analyse tracks have no audio clips in scope".to_string(),
        });
    }

    let analysis_started = Instant::now();
    let core_clips = to_core_clips(&audio_map.clips);
    let force_host_render = audio_map.clips.iter().any(|clip| {
        clip.enabled
            && (clip.host_render
                || clip.path.is_empty()
                || !Path::new(&clip.path).is_file()
                || (clip.speed - 1.0).abs() > 0.001)
    });
    let scope_ticks: Vec<TickRange> = if !selection.tick_ranges.is_empty() {
        selection.tick_ranges.clone()
    } else {
        selection
            .ranges
            .iter()
            .map(|range| TickRange {
                start: Tick::from_ms(range.start_ms),
                end: Tick::from_ms(range.end_ms),
            })
            .collect()
    };
    let mut decode_cache: std::collections::HashMap<PathBuf, Arc<Vec<f32>>> =
        std::collections::HashMap::new();
    let mut removals: Vec<TickRange> = Vec::new();
    let mut saved_ms = 0_u64;
    let mut detected_db = 0.0_f32;
    let mut threshold_fallback = false;
    let mut first_result = true;
    let mut used_decode = false;
    let mut used_host_render = false;
    let vad = match request.vad_model_path.as_ref() {
        Some(path) if request.settings.auto => {
            core_audio::SileroVad::new(path, core_audio::VadSettings::default()).ok()
        }
        _ => None,
    };
    let ranges_count = selection.ranges.len().max(1);
    for (range_index, range) in selection.ranges.iter().enumerate() {
        if runtime.cancel.is_cancelled() {
            phases.push(PhaseTiming {
                phase: "analysis".to_string(),
                elapsed_ms: elapsed_ms(analysis_started),
            });
            phases.push(PhaseTiming {
                phase: "report".to_string(),
                elapsed_ms: elapsed_ms(started),
            });
            report.phases = phases;
            report.wall_ms = elapsed_ms(started);
            return Ok(failure_report(
                report,
                RunStatus::Cancelled,
                "cancelled",
                "the run was cancelled before cutting",
                false,
            )
            .await);
        }
        let percent = 10 + ((range_index * 35) / ranges_count) as u8;
        runtime
            .callbacks
            .on_progress(RunProgress {
                stage: "analysing".to_string(),
                percent,
                message: Some(format!(
                    "Analysing range {} of {}",
                    range_index + 1,
                    selection.ranges.len()
                )),
                batch_index: None,
                backup_id: None,
                backup_sequence_id: None,
                sequence_bin_path: None,
                restore_baseline: None,
            })
            .await;
        let audio_range = core_audio::Range {
            start_ms: range.start_ms,
            end_ms: range.end_ms,
        };
        let pcm_result = if force_host_render {
            Err(core_audio::AudioError::Invalid(
                "host-render fallback required by the clip map".to_string(),
            ))
        } else {
            core_audio::mix_with(&core_clips, audio_range, |path| {
                if let Some(cached) = decode_cache.get(path) {
                    return Ok(cached.clone());
                }
                let decoded = Arc::new(crate::audio_decode::decode_mono_16k(path)?);
                decode_cache.insert(path.to_path_buf(), decoded.clone());
                Ok(decoded)
            })
        };
        let pcm = match pcm_result {
            Ok(mixed) => {
                used_decode = true;
                mixed.samples
            }
            Err(decode_error) => {
                // Host-render fallback for nested, missing or undecodable media.
                std::fs::create_dir_all(&request.work_dir)?;
                let output_path = request
                    .work_dir
                    .join(format!("{run_id}-host-render-{range_index}.wav"));
                let output_text = output_path.to_string_lossy().to_string();
                let rendered = host
                    .audio_render(&AudioRenderRequest {
                        request_id: format!("{run_id}-render-{range_index}"),
                        batch_index: range_index as u32,
                        sequence_id: sequence.id.clone(),
                        sequence_name: sequence.name.clone(),
                        start: Tick::from_ms(range.start_ms),
                        end: Tick::from_ms(range.end_ms),
                        output_path: output_text.clone(),
                    })
                    .await
                    .map_err(|render_error| Error::Host {
                        code: "audio_decode".to_string(),
                        message: format!(
                            "decode failed ({decode_error}) and host render failed ({render_error})"
                        ),
                    })?;
                let rendered_path = if rendered.path.is_empty() {
                    output_path.clone()
                } else {
                    PathBuf::from(&rendered.path)
                };
                if !rendered_path.is_file() {
                    return Err(Error::Host {
                        code: "audio_render_missing".to_string(),
                        message: format!("host render did not write {}", rendered_path.display()),
                    });
                }
                let decoded =
                    crate::audio_decode::decode_mono_16k(&rendered_path).map_err(|error| {
                        Error::Host {
                            code: "audio_render_decode".to_string(),
                            message: format!("host-rendered WAV could not be decoded: {error}"),
                        }
                    })?;
                let _ = std::fs::remove_file(&rendered_path);
                used_host_render = true;
                decoded
            }
        };
        let analysis = if let Some(detector) = vad.as_ref() {
            let speech = detector.speech(&pcm).map_err(|error| Error::Host {
                code: "vad_failed".to_string(),
                message: error.to_string(),
            })?;
            core_audio::analyze_with_vad(&pcm, &request.settings, &speech).map_err(|error| {
                Error::Host {
                    code: "silence_analysis".to_string(),
                    message: error.to_string(),
                }
            })?
        } else {
            core_audio::analyze(&pcm, &request.settings).map_err(|error| Error::Host {
                code: "silence_analysis".to_string(),
                message: error.to_string(),
            })?
        };
        if first_result {
            detected_db = analysis.detected_db;
            first_result = false;
        }
        threshold_fallback |= analysis.threshold_fallback;
        saved_ms += analysis.saved_ms;
        for removal in analysis.remove {
            let start_ms = range.start_ms.saturating_add(removal.start_ms);
            let end_ms = range.start_ms.saturating_add(removal.end_ms);
            if end_ms > start_ms {
                removals.push(TickRange {
                    start: Tick::from_ms(start_ms),
                    end: Tick::from_ms(end_ms),
                });
            }
        }
    }
    report.saved_ms = saved_ms;
    report.detected_db = detected_db;
    report.threshold_fallback = threshold_fallback;
    report.decode_source = match (used_decode, used_host_render) {
        (true, true) => "mixed".to_string(),
        (_, true) => "hostRender".to_string(),
        _ => "decode".to_string(),
    };
    phases.push(PhaseTiming {
        phase: "analysis".to_string(),
        elapsed_ms: elapsed_ms(analysis_started),
    });

    // Read current timeline state for the planner.
    let read_started = Instant::now();
    let tracks = all_tracks(&sequence);
    let initial = host
        .clips_read(&ClipsReadRequest {
            request_id: run_id.clone(),
            batch_index: 0,
            sequence_id: sequence.id.clone(),
            sequence_name: sequence.name.clone(),
            tracks: tracks.clone(),
        })
        .await?;
    let initial_transitions = host
        .transitions_read(&TransitionsReadRequest {
            request_id: format!("{run_id}-transitions-read"),
            sequence_id: sequence.id.clone(),
            sequence_name: sequence.name.clone(),
        })
        .await?;
    phases.push(PhaseTiming {
        phase: "initialRead".to_string(),
        elapsed_ms: elapsed_ms(read_started),
    });
    let restore_baseline = RestoreBaseline {
        clips: initial.clips.clone(),
        markers: initial.markers.clone(),
        transitions: initial_transitions.transitions.clone(),
    };
    if runtime.cancel.is_cancelled() {
        phases.push(PhaseTiming {
            phase: "report".to_string(),
            elapsed_ms: elapsed_ms(started),
        });
        report.phases = phases;
        report.wall_ms = elapsed_ms(started);
        return Ok(failure_report(
            report,
            RunStatus::Cancelled,
            "cancelled",
            "the run was cancelled before cutting",
            false,
        )
        .await);
    }

    let plan = plan_cut(&CutPlanInput {
        sequence_id: sequence.id.clone(),
        ticks_per_frame,
        clips: initial.clips.clone(),
        tracks: configs,
        transitions: initial_transitions.transitions.clone(),
        markers: initial.markers.clone(),
        removals,
        scope: ScopeLimit {
            mode: request.scope,
            ranges: scope_ticks,
        },
        batch_range_limit: request.batch_range_limit,
    })?;
    let analysed_audio_ms: u64 = selection
        .ranges
        .iter()
        .map(|range| range.end_ms.saturating_sub(range.start_ms))
        .sum();
    validate_plan_sanity(
        plan.ranges.len(),
        plan.operation_count,
        plan.expected_clips.len(),
        analysed_audio_ms,
    )?;
    let components = host.connected_components().await;
    let use_uxp =
        cfg!(feature = "uxp-dev") && runtime.uxp_dev && components.contains(&BridgeComponent::Uxp);
    let cut_path = if use_uxp {
        CutPath::Uxp
    } else {
        CutPath::Fallback
    };
    let selected_batch_count = if use_uxp {
        plan.uxp_batches.len()
    } else {
        plan.extract_batches.len()
    };
    report.cut_path = cut_path;
    report.ranges = plan.ranges.clone();
    report.operations = if use_uxp {
        plan.uxp_action_count
    } else {
        plan.extract_operation_count
    };
    report.expected_clips = plan.expected_clips.len();
    report.batches_total = selected_batch_count as u32;
    if plan.ranges.is_empty() || selected_batch_count == 0 {
        report.status = RunStatus::NoChanges;
        report.verification = Some(verify_clips(&initial.clips, &initial.clips));
        phases.push(PhaseTiming {
            phase: "report".to_string(),
            elapsed_ms: elapsed_ms(started),
        });
        report.phases = phases;
        report.wall_ms = elapsed_ms(started);
        runtime
            .callbacks
            .on_progress(RunProgress {
                stage: "done".to_string(),
                percent: 100,
                message: Some("No removable ranges were found".to_string()),
                batch_index: None,
                backup_id: None,
                backup_sequence_id: None,
                sequence_bin_path: None,
                restore_baseline: None,
            })
            .await;
        return Ok(report);
    }

    // Step 3: backup before any edit; a failure blocks the run.
    let backup_started = Instant::now();
    runtime
        .callbacks
        .on_progress(RunProgress {
            stage: "backing_up".to_string(),
            percent: 48,
            message: Some("Creating the backup sequence".to_string()),
            batch_index: None,
            backup_id: None,
            backup_sequence_id: None,
            sequence_bin_path: None,
            restore_baseline: None,
        })
        .await;
    let backup = match host.backup_create().await {
        Ok(backup) => backup,
        Err(error) => {
            phases.push(PhaseTiming {
                phase: "backup".to_string(),
                elapsed_ms: elapsed_ms(backup_started),
            });
            report.phases = phases;
            report.wall_ms = elapsed_ms(started);
            return Ok(failure_report(
                report,
                RunStatus::Failed,
                "backup_failed",
                error.to_string(),
                false,
            )
            .await);
        }
    };
    report.backup_id = Some(backup.backup_id.clone());
    report.backup_sequence_name = Some(backup.sequence_name.clone());
    report.backup_sequence_id = backup.backup_sequence_id.clone();
    report.sequence_bin_path = backup.sequence_bin_path.clone();
    report.restore_baseline = Some(restore_baseline.clone());
    phases.push(PhaseTiming {
        phase: "backup".to_string(),
        elapsed_ms: elapsed_ms(backup_started),
    });
    runtime
        .callbacks
        .on_progress(RunProgress {
            stage: "backed_up".to_string(),
            percent: 49,
            message: Some("Backup sequence created".to_string()),
            batch_index: None,
            backup_id: Some(backup.backup_id.clone()),
            backup_sequence_id: backup.backup_sequence_id.clone(),
            sequence_bin_path: backup.sequence_bin_path.clone(),
            restore_baseline: Some(restore_baseline.clone()),
        })
        .await;

    // Step 4: planned batches with cancel and memory checks between batches.
    let cut_started = Instant::now();
    let initial_sample = runtime.sampler.sample();
    report.memory_samples.push(initial_sample.clone());
    let mut last_sample = initial_sample;
    let mut stop_status: Option<(RunStatus, String, String, bool)> = None;
    let total_batches = selected_batch_count;
    let inline_transition_plan =
        !use_uxp && (!plan.transitions.remove.is_empty() || !plan.transitions.add.is_empty());
    let mut inline_transitions: Option<crate::protocol::BatchReport> = None;
    let mut cut_attempted = false;
    for index in 0..total_batches {
        let batch_index = index as u32;
        if runtime.cancel.is_cancelled() {
            stop_status = Some((
                RunStatus::Cancelled,
                "cancelled".to_string(),
                "the run was cancelled before the next batch".to_string(),
                report.batches_applied > 0,
            ));
            break;
        }
        if last_sample.below_pause_threshold() {
            report.memory_prompts += 1;
            let prompt = MemoryPrompt {
                sample: last_sample.clone(),
                next_batch_index: batch_index,
                message: low_memory_text(&last_sample),
            };
            let choice = runtime.callbacks.on_low_memory(prompt).await;
            if choice == MemoryChoice::StopAndRestore {
                stop_status = Some((
                    RunStatus::MemoryStopped,
                    "low_memory".to_string(),
                    "stopped at a batch boundary because free RAM is below 10%".to_string(),
                    report.batches_applied > 0,
                ));
                break;
            }
        }
        let percent = 50 + (((index * 35) / total_batches.max(1)) as u8);
        runtime
            .callbacks
            .on_progress(RunProgress {
                stage: "cutting".to_string(),
                percent,
                message: Some(format!("Cutting batch {} of {}", index + 1, total_batches)),
                batch_index: Some(batch_index),
                backup_id: Some(backup.backup_id.clone()),
                backup_sequence_id: backup.backup_sequence_id.clone(),
                sequence_bin_path: None,
                restore_baseline: None,
            })
            .await;
        let is_last_batch = index + 1 == total_batches;
        let batch_result = if use_uxp {
            let batch = &plan.uxp_batches[index];
            let request = UxpCutBatchRequest {
                request_id: run_id.clone(),
                batch_index: batch.index,
                batch_count: total_batches as u32,
                sequence_id: sequence.id.clone(),
                sequence_name: sequence.name.clone(),
                expected_before: batch.expected_before.clone(),
                last_batch: is_last_batch,
                transaction: batch.transaction.clone(),
            };
            cut_attempted = true;
            let mut outcome = Err(Error::Host {
                code: "uxp_retry_exhausted".to_string(),
                message: "UXP cut batch did not complete".to_string(),
            });
            for attempt in 1..=6_u32 {
                match host.uxp_cut_batch(&request).await {
                    Ok(batch_report) => {
                        if batch_report.applied == batch.action_count as u64
                            && batch_report.batch_index == batch.index
                        {
                            outcome = Ok(batch_report);
                        } else {
                            outcome = Err(Error::Host {
                                code: "batch_action_mismatch".to_string(),
                                message: format!(
                                    "UXP batch {} applied {} actions (index {}), expected {} actions (index {})",
                                    batch.index,
                                    batch_report.applied,
                                    batch_report.batch_index,
                                    batch.action_count,
                                    batch.index
                                ),
                            });
                        }
                        break;
                    }
                    Err(error) => {
                        let retry = attempt < 6
                            && matches!(&error, Error::Host { code, .. } if code == "item_handle_invalid");
                        if retry {
                            // Premiere 26.5.2 intermittently throws
                            // "script object is no longer valid" from native
                            // action constructors under load. The UXP plugin
                            // constructs every action before adding any, so a
                            // failed request leaves the timeline untouched and
                            // a fresh request after a short settle succeeds.
                            report.uxp_batch_retries += 1;
                            tokio::time::sleep(Duration::from_millis(runtime.uxp_retry_delay_ms))
                                .await;
                            continue;
                        }
                        outcome = Err(error);
                        break;
                    }
                }
            }
            outcome
        } else {
            let batch = &plan.extract_batches[index];
            let cut_request = CutBatchRequest {
                request_id: run_id.clone(),
                batch_index: batch.index,
                batch_count: total_batches as u32,
                sequence_id: sequence.id.clone(),
                sequence_name: sequence.name.clone(),
                operations: Vec::new(),
                extract_ranges: batch.ranges.clone(),
                track_outputs: if batch.index == 0 {
                    original_muted.clone()
                } else {
                    Vec::new()
                },
                disable_output_tracks: if batch.index == 0 {
                    Some(output_disable_tracks.clone())
                } else {
                    None
                },
                expected_before: batch.expected_before.clone(),
                transition_remove: if is_last_batch && inline_transition_plan {
                    plan.transitions.remove.clone()
                } else {
                    Vec::new()
                },
                transition_add: if is_last_batch && inline_transition_plan {
                    plan.transitions.add.clone()
                } else {
                    Vec::new()
                },
                last_batch: is_last_batch,
            };
            cut_attempted = true;
            host.cut_batch(&cut_request).await
        };
        match batch_result {
            Ok(batch_report) => {
                if is_last_batch && inline_transition_plan {
                    inline_transitions = Some(batch_report.clone());
                }
                report.batch_reports.push(batch_report);
                report.batches_applied += 1;
                let sample = runtime.sampler.sample();
                report.memory_samples.push(sample.clone());
                last_sample = sample;
            }
            Err(Error::Timeout) => {
                stop_status = Some((
                    RunStatus::TimedOut,
                    "host_timeout".to_string(),
                    "the host did not answer a batch in time".to_string(),
                    true,
                ));
                break;
            }
            Err(error) => {
                let code = host_failure_code(&error, "host_batch_failed");
                stop_status = Some((RunStatus::Failed, code, error.to_string(), true));
                break;
            }
        }
    }
    phases.push(PhaseTiming {
        phase: "cut".to_string(),
        elapsed_ms: elapsed_ms(cut_started),
    });
    if stop_status.is_none() && runtime.cancel.is_cancelled() {
        stop_status = Some((
            RunStatus::Cancelled,
            "cancelled".to_string(),
            "the run was cancelled after the last cut batch".to_string(),
            report.batches_applied > 0,
        ));
    }
    // The fallback CEP path holds temporary razor locks across batches and
    // releases them in its final batch/error path; the UXP cut path takes no
    // temporary locks. Keep the lock-state check and restore for both so a
    // leak or external lock change on success, error, cancel, timeout or
    // crash recovery cannot survive the run.
    if cut_attempted {
        let locks_started = Instant::now();
        let locks_result = host
            .locks_restore(&LocksRestoreRequest {
                request_id: format!("{run_id}-locks"),
                sequence_id: sequence.id.clone(),
                sequence_name: sequence.name.clone(),
                tracks: original_locks.clone(),
            })
            .await;
        phases.push(PhaseTiming {
            phase: "locksRestore".to_string(),
            elapsed_ms: elapsed_ms(locks_started),
        });
        let lock_error = match locks_result {
            Ok(response) if lock_states_match(&original_locks, &response.tracks) => None,
            Ok(_) => Some(Error::Host {
                code: "lock_restore_failed".to_string(),
                message: "host track lock state did not match the original state".to_string(),
            }),
            Err(error) => Some(error),
        };
        if let Some(error) = lock_error {
            let code = host_failure_code(&error, "lock_restore_failed");
            let message = error.to_string();
            stop_status = Some((RunStatus::Failed, code, message, true));
        }
        let outputs_started = Instant::now();
        let outputs_result = host
            .outputs_restore(&OutputsRestoreRequest {
                request_id: format!("{run_id}-outputs"),
                sequence_id: sequence.id.clone(),
                sequence_name: sequence.name.clone(),
                tracks: original_muted.clone(),
            })
            .await;
        phases.push(PhaseTiming {
            phase: "outputsRestore".to_string(),
            elapsed_ms: elapsed_ms(outputs_started),
        });
        let output_error = match outputs_result {
            Ok(response) if mute_states_match(&original_muted, &response.tracks) => None,
            Ok(_) => Some(Error::Host {
                code: "output_restore_failed".to_string(),
                message: "host track output state did not match the original state".to_string(),
            }),
            Err(error) => Some(error),
        };
        if let Some(error) = output_error {
            let code = host_failure_code(&error, "output_restore_failed");
            let message = error.to_string();
            stop_status = Some((RunStatus::Failed, code, message, true));
        }
    }
    if let Some((status, code, message, restore)) = stop_status {
        phases.push(PhaseTiming {
            phase: "report".to_string(),
            elapsed_ms: elapsed_ms(started),
        });
        report.phases = phases;
        report.wall_ms = elapsed_ms(started);
        return Ok(failure_report(report, status, &code, message, restore).await);
    }

    // Transitions and markers steps. The fallback CEP final cut batch applies
    // transitions in the same host eval when present. After the UXP moves,
    // read the track transitions first and re-add every mapped transition with
    // QE only when the host state differs from the plan (removing whatever the
    // moves left behind, including in-range drops).
    let mut transitions_report: Option<crate::protocol::BatchReport> = None;
    let mut verified_transitions: Option<Vec<TransitionInfo>> = None;
    if inline_transition_plan {
        runtime
            .callbacks
            .on_progress(RunProgress {
                stage: "transitions".to_string(),
                percent: 88,
                message: Some("Restoring transitions".to_string()),
                batch_index: None,
                backup_id: Some(backup.backup_id.clone()),
                backup_sequence_id: backup.backup_sequence_id.clone(),
                sequence_bin_path: None,
                restore_baseline: None,
            })
            .await;
        transitions_report = inline_transitions.map(|mut item| {
            item.applied = item.counts.transitions_removed + item.counts.transitions_added;
            item
        });
        if let Some(report_ref) = transitions_report.as_ref() {
            report.transitions_report = Some(report_ref.clone());
        }
        phases.push(PhaseTiming {
            phase: "transitions".to_string(),
            elapsed_ms: 0,
        });
    } else if use_uxp {
        if !initial_transitions.transitions.is_empty() || !plan.expected_transitions.is_empty() {
            runtime
                .callbacks
                .on_progress(RunProgress {
                    stage: "transitions".to_string(),
                    percent: 88,
                    message: Some("Restoring transitions".to_string()),
                    batch_index: None,
                    backup_id: Some(backup.backup_id.clone()),
                    backup_sequence_id: backup.backup_sequence_id.clone(),
                    sequence_bin_path: None,
                    restore_baseline: None,
                })
                .await;
            let transitions_started = Instant::now();
            let read = host
                .transitions_read(&TransitionsReadRequest {
                    request_id: format!("{run_id}-transitions-read"),
                    sequence_id: sequence.id.clone(),
                    sequence_name: sequence.name.clone(),
                })
                .await;
            let actual = match read {
                Ok(response) => response.transitions,
                Err(error) => {
                    let code = host_failure_code(&error, "transitions_failed");
                    phases.push(PhaseTiming {
                        phase: "transitions".to_string(),
                        elapsed_ms: elapsed_ms(transitions_started),
                    });
                    phases.push(PhaseTiming {
                        phase: "report".to_string(),
                        elapsed_ms: elapsed_ms(started),
                    });
                    report.phases = phases;
                    report.wall_ms = elapsed_ms(started);
                    return Ok(failure_report(
                        report,
                        if matches!(error, Error::Timeout) {
                            RunStatus::TimedOut
                        } else {
                            RunStatus::Failed
                        },
                        &code,
                        error.to_string(),
                        true,
                    )
                    .await);
                }
            };
            let mut phase_ms = elapsed_ms(transitions_started);
            if !transitions_match(&plan.expected_transitions, &actual) {
                let add: Vec<TransitionReAdd> = plan
                    .expected_transitions
                    .iter()
                    .map(|transition| TransitionReAdd {
                        track: transition.track,
                        name: transition.name.clone(),
                        start: transition.start,
                        end: transition.end,
                        target_start: transition.end,
                    })
                    .collect();
                let result = host
                    .transitions_apply(&TransitionsApplyRequest {
                        request_id: format!("{run_id}-transitions"),
                        batch_index: 0,
                        sequence_id: sequence.id.clone(),
                        sequence_name: sequence.name.clone(),
                        remove: actual,
                        add,
                    })
                    .await;
                phase_ms = elapsed_ms(transitions_started);
                match result {
                    Ok(batch_report) => {
                        if !batch_report.transitions.is_empty() {
                            verified_transitions = Some(batch_report.transitions.clone());
                        }
                        transitions_report = Some(batch_report.clone());
                        report.transitions_report = Some(batch_report);
                    }
                    Err(error) => {
                        let code = host_failure_code(&error, "transitions_failed");
                        phases.push(PhaseTiming {
                            phase: "transitions".to_string(),
                            elapsed_ms: phase_ms,
                        });
                        phases.push(PhaseTiming {
                            phase: "report".to_string(),
                            elapsed_ms: elapsed_ms(started),
                        });
                        report.phases = phases;
                        report.wall_ms = elapsed_ms(started);
                        return Ok(failure_report(
                            report,
                            if matches!(error, Error::Timeout) {
                                RunStatus::TimedOut
                            } else {
                                RunStatus::Failed
                            },
                            &code,
                            error.to_string(),
                            true,
                        )
                        .await);
                    }
                }
            } else {
                report.transitions_match = Some(true);
                verified_transitions = Some(actual);
            }
            phases.push(PhaseTiming {
                phase: "transitions".to_string(),
                elapsed_ms: phase_ms,
            });
        }
    } else if !plan.transitions.remove.is_empty() || !plan.transitions.add.is_empty() {
        runtime
            .callbacks
            .on_progress(RunProgress {
                stage: "transitions".to_string(),
                percent: 88,
                message: Some("Restoring transitions".to_string()),
                batch_index: None,
                backup_id: Some(backup.backup_id.clone()),
                backup_sequence_id: backup.backup_sequence_id.clone(),
                sequence_bin_path: None,
                restore_baseline: None,
            })
            .await;
        let transitions_started = Instant::now();
        let result = host
            .transitions_apply(&TransitionsApplyRequest {
                request_id: format!("{run_id}-transitions"),
                batch_index: 0,
                sequence_id: sequence.id.clone(),
                sequence_name: sequence.name.clone(),
                remove: plan.transitions.remove.clone(),
                add: plan.transitions.add.clone(),
            })
            .await;
        phases.push(PhaseTiming {
            phase: "transitions".to_string(),
            elapsed_ms: elapsed_ms(transitions_started),
        });
        match result {
            Ok(batch_report) => {
                if !batch_report.transitions.is_empty() {
                    verified_transitions = Some(batch_report.transitions.clone());
                }
                transitions_report = Some(batch_report.clone());
                report.transitions_report = Some(batch_report);
            }
            Err(error) => {
                let code = host_failure_code(&error, "transitions_failed");
                phases.push(PhaseTiming {
                    phase: "report".to_string(),
                    elapsed_ms: elapsed_ms(started),
                });
                report.phases = phases;
                report.wall_ms = elapsed_ms(started);
                return Ok(failure_report(
                    report,
                    if matches!(error, Error::Timeout) {
                        RunStatus::TimedOut
                    } else {
                        RunStatus::Failed
                    },
                    &code,
                    error.to_string(),
                    true,
                )
                .await);
            }
        }
    }
    // QE extract ripples sequence markers with the extracted content; only
    // the UXP clone/move path needs explicit marker moves/deletes.
    if use_uxp && (!plan.markers.moves.is_empty() || !plan.markers.deletes.is_empty()) {
        runtime
            .callbacks
            .on_progress(RunProgress {
                stage: "markers".to_string(),
                percent: 92,
                message: Some("Moving sequence markers".to_string()),
                batch_index: None,
                backup_id: Some(backup.backup_id.clone()),
                backup_sequence_id: backup.backup_sequence_id.clone(),
                sequence_bin_path: None,
                restore_baseline: None,
            })
            .await;
        let markers_started = Instant::now();
        let result = host
            .markers_apply(&MarkersApplyRequest {
                request_id: format!("{run_id}-markers"),
                batch_index: 0,
                sequence_id: sequence.id.clone(),
                sequence_name: sequence.name.clone(),
                moves: plan.markers.moves.clone(),
                deletes: plan.markers.deletes.clone(),
                adds: Vec::new(),
                last_batch: true,
            })
            .await;
        phases.push(PhaseTiming {
            phase: "markers".to_string(),
            elapsed_ms: elapsed_ms(markers_started),
        });
        match result {
            Ok(batch_report) => {
                report.markers_report = Some(batch_report);
            }
            Err(error) => {
                let code = host_failure_code(&error, "markers_failed");
                phases.push(PhaseTiming {
                    phase: "report".to_string(),
                    elapsed_ms: elapsed_ms(started),
                });
                report.phases = phases;
                report.wall_ms = elapsed_ms(started);
                return Ok(failure_report(
                    report,
                    if matches!(error, Error::Timeout) {
                        RunStatus::TimedOut
                    } else {
                        RunStatus::Failed
                    },
                    &code,
                    error.to_string(),
                    true,
                )
                .await);
            }
        }
    } else if !use_uxp {
        phases.push(PhaseTiming {
            phase: "markers".to_string(),
            elapsed_ms: 0,
        });
    }

    // Step 5: read back and verify.
    runtime
        .callbacks
        .on_progress(RunProgress {
            stage: "readBackVerify".to_string(),
            percent: 96,
            message: Some("Reading the sequence back".to_string()),
            batch_index: None,
            backup_id: Some(backup.backup_id.clone()),
            backup_sequence_id: backup.backup_sequence_id.clone(),
            sequence_bin_path: None,
            restore_baseline: None,
        })
        .await;
    let verify_started = Instant::now();
    let readback = match host
        .clips_read(&ClipsReadRequest {
            request_id: format!("{run_id}-verify"),
            batch_index: 0,
            sequence_id: sequence.id.clone(),
            sequence_name: sequence.name.clone(),
            tracks,
        })
        .await
    {
        Ok(readback) => readback,
        Err(error) => {
            phases.push(PhaseTiming {
                phase: "readBackVerify".to_string(),
                elapsed_ms: elapsed_ms(verify_started),
            });
            phases.push(PhaseTiming {
                phase: "report".to_string(),
                elapsed_ms: elapsed_ms(started),
            });
            report.phases = phases;
            report.wall_ms = elapsed_ms(started);
            let code = host_failure_code(&error, "readback_failed");
            return Ok(failure_report(
                report,
                if matches!(error, Error::Timeout) {
                    RunStatus::TimedOut
                } else {
                    RunStatus::Failed
                },
                &code,
                error.to_string(),
                true,
            )
            .await);
        }
    };
    let verification = verify_clips(&plan.expected_clips, &readback.clips);
    report.verification = Some(verification.clone());
    let marker_ok = markers_match(&plan.expected_markers, &readback.markers);
    report.markers_match = Some(marker_ok);
    let readback_transitions = if !readback.transitions.is_empty() {
        Some(readback.transitions.clone())
    } else {
        transitions_report
            .as_ref()
            .map(|batch| batch.transitions.clone())
            .filter(|transitions| !transitions.is_empty())
            .or(verified_transitions)
    };
    let transitions_ok = match readback_transitions {
        Some(actual) => {
            let ok = transitions_match(&plan.expected_transitions, &actual);
            report.transitions_match = Some(ok);
            Some(ok)
        }
        None => {
            if plan.expected_transitions.is_empty() {
                report.transitions_match = Some(true);
                Some(true)
            } else {
                report.transitions_match = Some(false);
                Some(false)
            }
        }
    };
    let final_sample = runtime.sampler.sample();
    report.memory_samples.push(final_sample);
    phases.push(PhaseTiming {
        phase: "readBackVerify".to_string(),
        elapsed_ms: elapsed_ms(verify_started),
    });

    let passed = verification.passed && marker_ok && transitions_ok == Some(true);
    if passed {
        report.status = RunStatus::Completed;
    } else {
        report.status = RunStatus::Failed;
        report.error_code = Some("verification_failed".to_string());
        report.error_message = Some(format!(
            "read-back did not match the expected clip list ({} differences){}{}",
            verification.difference_count,
            if marker_ok { "" } else { "; markers differ" },
            if transitions_ok == Some(false) {
                "; transitions differ"
            } else {
                ""
            }
        ));
        report.restore_offered = true;
    }
    phases.push(PhaseTiming {
        phase: "report".to_string(),
        elapsed_ms: elapsed_ms(started),
    });
    report.phases = phases;
    report.wall_ms = elapsed_ms(started);
    runtime
        .callbacks
        .on_progress(RunProgress {
            stage: "done".to_string(),
            percent: 100,
            message: Some(match report.status {
                RunStatus::Completed => "Run completed and verified".to_string(),
                _ => "Run finished with verification differences".to_string(),
            }),
            batch_index: None,
            backup_id: None,
            backup_sequence_id: None,
            sequence_bin_path: None,
            restore_baseline: None,
        })
        .await;
    Ok(report)
}

/// Convenience wrapper used by tools that only have a path-like work folder.
pub fn default_work_dir(root: &Path) -> PathBuf {
    root.join("svaraflow-runs")
}

/// Canonical helper: read clip list from an existing read response.
pub fn clips_of(read: &crate::protocol::ClipsReadResponse) -> &[ClipInfo] {
    &read.clips
}
