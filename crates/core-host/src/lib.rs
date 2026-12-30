//! Host integration for SvaraFlow: the bridge protocol, host adapters, host
//! discovery, the pure cut planner, run orchestration, memory monitoring, and
//! backup and restore orchestration.
//!
//! The app runs a loopback WebSocket server ([`BridgeServer`]); the host-side
//! bridges (CEP and UXP) authenticate with a per-session token and answer
//! typed requests ([`HostAdapter`]). Host discovery is read-only and uses the
//! tested-version table in `assets/hosts.json`.

#![deny(missing_docs)]

mod adapter;
mod audio_decode;
mod dev_switch;
mod error;
mod hosts;
mod installer;
mod memory;
mod orchestrator;
mod planner;
mod protocol;
mod restore;
mod security;
mod server;

pub use adapter::{HostAdapter, RemoteHost};
pub use audio_decode::{decode_mono_16k, decode_quicktime_pcm_mono};
pub use dev_switch::{uxp_dev_compiled, uxp_dev_enabled};
pub use error::{Error, Result};
pub use hosts::{
    detect_hosts, detect_installed, DetectedHost, HostRule, HostStatus, HostsConfig, InstalledApp,
    SetupInfo, HOSTS_SCHEMA_VERSION,
};
pub use installer::{
    csxs_version_for_premiere_major, csxs_versions_for_premiere_versions, required_csxs_versions,
    HostInstaller, MockInstaller, SystemInstaller, CEP_EXTENSION_ID,
};
pub use memory::{
    guard_ok, low_memory_text, projected_growth_mb, warning_needed, warning_text, MemoryChoice,
    MemoryPrompt, MemorySample, MemorySampler, SysInfoSampler, FREE_MIN_FRACTION,
    FREE_PAUSE_FRACTION, MB_PER_CUT_MEASURED, PROJECTED_RSS_MAX_FRACTION, RSS_MAX_FRACTION,
    TARGET_PC_RAM_MB,
};
pub use orchestrator::{
    clips_of, default_work_dir, execute_silence_run, validate_plan_sanity, CancelToken, CutPath,
    NoopCallbacks, PhaseTiming, RunCallbacks, RunProgress, RunReport, RunRequest, RunRuntime,
    RunStatus, TrackModeChoice, MAX_OPERATIONS_PER_CLIP, MAX_RANGES_PER_MINUTE,
};
pub use planner::{
    plan_cut, sort_clips, track_order, verify_clips, ClipDiff, ClipVerification, CutPlan,
    CutPlanInput, ExtractBatch, MarkerPlan, PlanBatch, ScopeLimit, TransitionPlan, UxpPlanBatch,
    DEFAULT_BATCH_RANGE_LIMIT, UXP_CUT_ACTION_LIMIT,
};
pub use protocol::{lock_states_match, mute_states_match};
pub use protocol::{
    version_major, ApplyReport, AudioMap, AudioRenderRequest, AudioRenderResponse, AudioTrack,
    BackupInfo, BatchCounts, BatchReport, BridgeComponent, CaptionChunk, CaptionPlan, CaptionWord,
    ClipInfo, ClipSpec, ClipsReadRequest, ClipsReadResponse, CutBatchRequest, CutOperation,
    Envelope, ErrorPayload, Hello, HelloInfo, HostCapabilities, HostError, LocksRestoreRequest,
    LocksRestoreResponse, MarkerDelete, MarkerInfo, MarkerMove, MarkersApplyRequest,
    OutputsRestoreRequest, OutputsRestoreResponse, ProgressEvent, Range, RestoreBaseline,
    RestoreBatchRequest, RestorePrepareRequest, RestorePrepareResponse, RestoreSwapBinCleanup,
    RestoreSwapIdentity, RestoreSwapRequest, RestoreSwapResponse, RestoreSwapTimings, ScopeMode,
    ScopeSelection, SequenceInfo, SequenceUsageRequest, SequenceUsageResponse, Tick, TickRange,
    TrackConfig, TrackExpectation, TrackKind, TrackLockState, TrackMode, TrackMuteState, TrackRef,
    TransitionInfo, TransitionReAdd, TransitionsApplyRequest, TransitionsReadRequest,
    TransitionsReadResponse, UxpCloneItem, UxpCutBatchRequest, UxpCutTransaction, UxpMoveItem,
    UxpRemoveItem, UxpSetEndItem, UxpSetInItem, UxpSetOutItem, VideoTrack, AUDIO_MAP, AUDIO_RENDER,
    BACKUP_CREATE, CAPTIONS_APPLY, CLIPS_READ, CUT_APPLY, CUT_BATCH, ERROR, HELLO, LOCKS_RESTORE,
    MARKERS_APPLY, MESSAGE_TYPES, OUTPUTS_RESTORE, PROGRESS, PROTOCOL_MAJOR, PROTOCOL_VERSION,
    RESTORE, RESTORE_BATCH, RESTORE_PREPARE, RESTORE_SWAP, SCOPE_GET, SEQUENCE_GET, SEQUENCE_USAGE,
    TICKS_PER_MS, TICKS_PER_SECOND, TRANSITIONS_APPLY, TRANSITIONS_READ, UXP_CUT_BATCH,
};
pub use restore::{
    execute_restore, execute_restore_with_progress, RestoreReport, RestoreRequest,
    RestoreSwapPhaseTiming,
};
pub use security::{constant_time_eq, generate_token};
pub use server::{
    protocol_major, protocol_version, BridgeServer, HANDSHAKE_TIMEOUT, MAX_MESSAGE_BYTES,
    REQUEST_TIMEOUT,
};
