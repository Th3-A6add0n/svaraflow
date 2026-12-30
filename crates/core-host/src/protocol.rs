//! The bridge protocol: envelope, message names and typed payloads.
//!
//! Every message is JSON in one envelope:
//! `{ protocolVersion, id?, type, payload }`. Requests and responses carry an
//! id; `progress` and `error` events do not. The major version is checked
//! before any payload is trusted.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Protocol version implemented by this crate.
pub const PROTOCOL_VERSION: &str = "1.1";
/// Major version accepted by this build.
pub const PROTOCOL_MAJOR: u32 = 1;

/// Ticks per second in the host timeline (Premiere `254,016,000,000`).
pub const TICKS_PER_SECOND: u64 = 254_016_000_000;
/// Ticks per millisecond (exact: `254,016,000`).
pub const TICKS_PER_MS: u64 = TICKS_PER_SECOND / 1000;

/// `bridge -> app`: host identity and authentication.
pub const HELLO: &str = "hello";
/// `app -> bridge`: active sequence metadata.
pub const SEQUENCE_GET: &str = "sequence.get";
/// `app -> bridge`: the selected time ranges and clips.
pub const SCOPE_GET: &str = "scope.get";
/// `app -> bridge`: source clips for the selected audio tracks.
pub const AUDIO_MAP: &str = "audio.map";
/// `app -> bridge`: clone the sequence into the backups bin.
pub const BACKUP_CREATE: &str = "backup.create";
/// `app -> bridge`: remove ranges in place, in batches (legacy v1.0).
pub const CUT_APPLY: &str = "cut.apply";
/// `app -> bridge`: one bounded batch of QE razor, remove and move operations (CEP).
pub const CUT_BATCH: &str = "cut.batch";
/// `app -> bridge`: one bounded UXP clone, trim and move transaction (UXP).
pub const UXP_CUT_BATCH: &str = "uxp.cut.batch";
/// `app -> bridge`: restore a backup (legacy v1.0).
pub const RESTORE: &str = "restore";
/// `app -> bridge`: clear working tracks and read backup state before restore (CEP).
pub const RESTORE_PREPARE: &str = "restore.prepare";
/// `app -> bridge`: clone backup items back into the working sequence (UXP).
pub const RESTORE_BATCH: &str = "restore.batch";
/// `app -> bridge`: swap the working sequence for its backup and repair references (CEP route B).
pub const RESTORE_SWAP: &str = "restore.swap";
/// `app -> bridge`: remove misplaced transitions and re-add mapped ones with QE (CEP).
pub const TRANSITIONS_APPLY: &str = "transitions.apply";
/// `app -> bridge`: read the target sequence's transitions before planning (CEP).
pub const TRANSITIONS_READ: &str = "transitions.read";
/// `app -> bridge`: move or delete sequence markers in batches (UXP).
pub const MARKERS_APPLY: &str = "markers.apply";
/// `app -> bridge`: restore the original locked state of sequence tracks (CEP).
pub const LOCKS_RESTORE: &str = "locks.restore";
/// `app -> bridge`: restore the original output (mute) state of sequence tracks (CEP).
pub const OUTPUTS_RESTORE: &str = "outputs.restore";
/// `app -> bridge`: read clips, markers and transitions back (UXP).
pub const CLIPS_READ: &str = "clips.read";
/// `app -> bridge`: render the sequence audio to a WAV file for the host-render fallback (CEP).
pub const AUDIO_RENDER: &str = "audio.render";
/// `app -> bridge`: count other sequences that nest this sequence (CEP; 2 s cap).
pub const SEQUENCE_USAGE: &str = "sequence.usage";
/// `app -> bridge`: build the caption sequence.
pub const CAPTIONS_APPLY: &str = "captions.apply";
/// `bridge -> app`: one-way progress.
pub const PROGRESS: &str = "progress";
/// `bridge -> app`: a structured failure.
pub const ERROR: &str = "error";

/// Every message type in protocol v1.1.
pub const MESSAGE_TYPES: &[&str] = &[
    HELLO,
    SEQUENCE_GET,
    SCOPE_GET,
    AUDIO_MAP,
    BACKUP_CREATE,
    CUT_APPLY,
    CUT_BATCH,
    UXP_CUT_BATCH,
    RESTORE,
    RESTORE_PREPARE,
    RESTORE_BATCH,
    RESTORE_SWAP,
    TRANSITIONS_APPLY,
    TRANSITIONS_READ,
    MARKERS_APPLY,
    LOCKS_RESTORE,
    OUTPUTS_RESTORE,
    CLIPS_READ,
    AUDIO_RENDER,
    SEQUENCE_USAGE,
    CAPTIONS_APPLY,
    PROGRESS,
    ERROR,
];

/// One protocol envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    /// Protocol version, for example `1.0`.
    pub protocol_version: String,
    /// Request or response id; absent on events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Message type from [`MESSAGE_TYPES`].
    #[serde(rename = "type")]
    pub message_type: String,
    /// Typed payload, kept as JSON at the transport layer.
    #[serde(default)]
    pub payload: Value,
}

impl Envelope {
    /// Build a request.
    pub fn request(id: impl Into<String>, message_type: &str, payload: Value) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION.to_string(),
            id: Some(id.into()),
            message_type: message_type.to_string(),
            payload,
        }
    }

    /// Build a response to `id`.
    pub fn response(id: impl Into<String>, message_type: &str, payload: Value) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION.to_string(),
            id: Some(id.into()),
            message_type: message_type.to_string(),
            payload,
        }
    }

    /// Build a one-way event.
    pub fn event(message_type: &str, payload: Value) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION.to_string(),
            id: None,
            message_type: message_type.to_string(),
            payload,
        }
    }

    /// Build an error response or event.
    pub fn error(id: Option<String>, code: &str, message: &str) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION.to_string(),
            id,
            message_type: ERROR.to_string(),
            payload: serde_json::to_value(ErrorPayload {
                code: code.to_string(),
                message: message.to_string(),
            })
            .unwrap_or(Value::Null),
        }
    }

    /// Check that this message uses a supported major version.
    pub fn check_version(&self) -> Result<u32, ErrorPayload> {
        let major = version_major(&self.protocol_version).ok_or_else(|| ErrorPayload {
            code: "malformed_version".to_string(),
            message: format!(
                "protocolVersion {:?} is not a version",
                self.protocol_version
            ),
        })?;
        if major != PROTOCOL_MAJOR {
            return Err(ErrorPayload {
                code: "unsupported_protocol_version".to_string(),
                message: format!(
                    "protocol major {major} is not supported; this build speaks {PROTOCOL_MAJOR}"
                ),
            });
        }
        Ok(major)
    }

    /// Decode the payload into a typed value.
    pub fn decode<T: for<'de> Deserialize<'de>>(&self) -> Result<T, ErrorPayload> {
        serde_json::from_value(self.payload.clone()).map_err(|error| ErrorPayload {
            code: "invalid_payload".to_string(),
            message: format!("{} payload is invalid: {error}", self.message_type),
        })
    }
}

/// Parse the major component of a dotted version.
pub fn version_major(version: &str) -> Option<u32> {
    version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
}

/// A structured protocol failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    /// Stable machine-readable code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
}

/// Which host-side bridge component sent a `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BridgeComponent {
    /// CEP panel with ExtendScript (cut, backup, restore orchestration, transitions).
    Cep,
    /// UXP companion plugin (restore clones, reads, bin moves, markers).
    Uxp,
}

/// A host timeline time in ticks of 1/254,016,000,000 second.
///
/// On the wire a tick is always a decimal integer string so no locale or
/// floating-point formatting can change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tick(pub u64);

impl Tick {
    /// Zero ticks.
    pub const ZERO: Tick = Tick(0);

    /// Convert milliseconds to ticks (exact, no float).
    pub fn from_ms(ms: u64) -> Self {
        Tick(ms.saturating_mul(TICKS_PER_MS))
    }

    /// Raw tick count.
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for Tick {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl Serialize for Tick {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> Deserialize<'de> for Tick {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TickVisitor;
        impl serde::de::Visitor<'_> for TickVisitor {
            type Value = Tick;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a decimal integer tick string")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Tick, E> {
                if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(E::custom(format!("invalid tick string {value:?}")));
                }
                value
                    .parse::<u64>()
                    .map(Tick)
                    .map_err(|error| E::custom(format!("invalid tick string {value:?}: {error}")))
            }
        }
        deserializer.deserialize_str(TickVisitor)
    }
}

/// What the connected bridge reports about its host capabilities at `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HostCapabilities {
    /// Quick Edit (QE) is available.
    #[serde(default)]
    pub qe: bool,
    /// QE track razor is available.
    #[serde(default)]
    pub razor: bool,
    /// QE transition add handles are available.
    #[serde(default)]
    pub add_transition: bool,
    /// ExtendScript host render is available.
    #[serde(default)]
    pub host_render: bool,
}

/// The `hello` payload sent by the host bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    /// Session token read from the per-user bridge file. A missing token is
    /// treated as an empty token and refused as unauthorized.
    #[serde(default)]
    pub token: String,
    /// Host product name.
    pub host: String,
    /// Host version.
    pub host_version: String,
    /// Bridge version.
    pub bridge_version: String,
    /// Bridge component role. Protocol 1.1 requires `cep` or `uxp`; protocol
    /// 1.0 clients omit it and are treated as a single legacy CEP client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<BridgeComponent>,
    /// Host capability report (QE calls and host render), when supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<HostCapabilities>,
}

/// The host identity kept after authentication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloInfo {
    /// Host product name.
    pub host: String,
    /// Host version.
    pub host_version: String,
    /// Bridge version.
    pub bridge_version: String,
    /// Host capability report from the CEP component, when supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<HostCapabilities>,
}

impl From<&Hello> for HelloInfo {
    fn from(hello: &Hello) -> Self {
        Self {
            host: hello.host.clone(),
            host_version: hello.host_version.clone(),
            bridge_version: hello.bridge_version.clone(),
            capabilities: hello.capabilities,
        }
    }
}

/// A time range in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Range {
    /// Inclusive start.
    pub start_ms: u64,
    /// Exclusive end.
    pub end_ms: u64,
}

/// One audio track in the active sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrack {
    /// Stable track id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Whether the host has locked the track.
    pub locked: bool,
    /// Whether the host has muted the track output.
    #[serde(default)]
    pub muted: bool,
    /// Optional host-specific kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// One video track in the active sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoTrack {
    /// Stable track id (`V1`, `V2`, ...).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Whether the host has locked the track.
    pub locked: bool,
    /// Whether the host has muted the track output.
    #[serde(default)]
    pub muted: bool,
}

/// Active sequence metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceInfo {
    /// Stable sequence id.
    pub id: String,
    /// Display name; never changed by SvaraFlow.
    pub name: String,
    /// Frames per second.
    pub fps: f64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Audio tracks in host order.
    pub tracks: Vec<AudioTrack>,
    /// Video tracks in host order (protocol 1.1 host read).
    #[serde(default)]
    pub video_tracks: Vec<VideoTrack>,
    /// Ticks per frame read from the sequence (`sequence.timebase`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks_per_frame: Option<Tick>,
}

impl SequenceInfo {
    /// Original lock state of every video and audio track in host order.
    pub fn lock_states(&self) -> Vec<TrackLockState> {
        let mut rows = Vec::with_capacity(self.video_tracks.len() + self.tracks.len());
        for (index, track) in self.video_tracks.iter().enumerate() {
            rows.push(TrackLockState {
                track: TrackRef {
                    kind: TrackKind::Video,
                    index: index as u32,
                },
                locked: track.locked,
            });
        }
        for (index, track) in self.tracks.iter().enumerate() {
            rows.push(TrackLockState {
                track: TrackRef {
                    kind: TrackKind::Audio,
                    index: index as u32,
                },
                locked: track.locked,
            });
        }
        rows
    }

    /// Original output (mute) state of every video and audio track in host order.
    pub fn mute_states(&self) -> Vec<TrackMuteState> {
        let mut rows = Vec::with_capacity(self.video_tracks.len() + self.tracks.len());
        for (index, track) in self.video_tracks.iter().enumerate() {
            rows.push(TrackMuteState {
                track: TrackRef {
                    kind: TrackKind::Video,
                    index: index as u32,
                },
                muted: track.muted,
            });
        }
        for (index, track) in self.tracks.iter().enumerate() {
            rows.push(TrackMuteState {
                track: TrackRef {
                    kind: TrackKind::Audio,
                    index: index as u32,
                },
                muted: track.muted,
            });
        }
        rows
    }
}

/// One track's original or current output (mute) state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMuteState {
    /// Track reference.
    pub track: TrackRef,
    /// Whether the track output is muted.
    pub muted: bool,
}

/// True when every expected track exists with the same output mute state.
pub fn mute_states_match(expected: &[TrackMuteState], actual: &[TrackMuteState]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .all(|want| actual.iter().any(|got| got == want))
}

/// One track's original or current lock state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLockState {
    /// Track reference.
    pub track: TrackRef,
    /// Whether the track is locked.
    pub locked: bool,
}

/// True when every expected track exists with the same lock state.
pub fn lock_states_match(expected: &[TrackLockState], actual: &[TrackLockState]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .all(|want| actual.iter().any(|got| got == want))
}

/// `locks.restore` request (CEP): restore original host track lock states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocksRestoreRequest {
    /// Request id.
    pub request_id: String,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Original lock state of each track to restore.
    pub tracks: Vec<TrackLockState>,
}

/// `locks.restore` response (CEP): actual lock state read back after restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocksRestoreResponse {
    /// Request id answered.
    pub request_id: String,
    /// Target sequence id.
    pub sequence_id: String,
    /// Actual lock state of every sequence track after restore.
    pub tracks: Vec<TrackLockState>,
    /// Number of tracks whose lock flag changed.
    pub changed: u32,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// `outputs.restore` request (CEP): restore original host track output states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsRestoreRequest {
    /// Request id.
    pub request_id: String,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Original output state of each track to restore.
    pub tracks: Vec<TrackMuteState>,
}

/// `outputs.restore` response (CEP): actual output state read back after restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsRestoreResponse {
    /// Request id answered.
    pub request_id: String,
    /// Target sequence id.
    pub sequence_id: String,
    /// Actual output state of every sequence track after restore.
    pub tracks: Vec<TrackMuteState>,
    /// Number of tracks whose output state changed.
    pub changed: u32,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// How the user scoped the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScopeMode {
    /// The whole sequence.
    Entire,
    /// The in and out points.
    InOut,
    /// Selected clips only.
    Selected,
}

/// The selected ranges, tracks and clips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSelection {
    /// Scope mode that produced the selection.
    pub mode: ScopeMode,
    /// Selected time ranges.
    pub ranges: Vec<Range>,
    /// Selected time ranges in integer tick strings (protocol 1.1 hosts).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tick_ranges: Vec<TickRange>,
    /// Selected track ids.
    pub track_ids: Vec<String>,
    /// Selected clip ids, empty for the other modes.
    #[serde(default)]
    pub selected_clip_ids: Vec<String>,
}

/// One source clip on the selected audio tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSpec {
    /// Stable clip id.
    pub id: String,
    /// Source path on the host machine; never committed.
    pub path: String,
    /// Source in point.
    pub src_in_ms: u64,
    /// Source out point.
    pub src_out_ms: u64,
    /// Placement on the sequence timeline.
    pub timeline_start_ms: u64,
    /// Playback speed multiplier.
    pub speed: f64,
    /// Whether the clip is enabled.
    pub enabled: bool,
    /// Track gain in dB.
    pub gain_db: f64,
    /// True when the host-render fallback must be used (nested, missing media,
    /// time remapping or speed change; S1e rule).
    #[serde(default)]
    pub host_render: bool,
}

/// The clip map for a scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioMap {
    /// Scope duration in milliseconds.
    pub duration_ms: u64,
    /// Clips in timeline order.
    pub clips: Vec<ClipSpec>,
}

/// A backup created by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    /// Host backup id.
    pub backup_id: String,
    /// Host sequence id of the backup clone, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_id: Option<String>,
    /// Sequence name at backup time.
    pub sequence_name: String,
    /// Full bin path of the working sequence at backup time (`root` or
    /// slash-separated bin names), when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_bin_path: Option<String>,
    /// Clone step time in milliseconds, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_ms: Option<u64>,
    /// Bin-move step time in milliseconds, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_ms: Option<u64>,
    /// Project-save step time in milliseconds, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_ms: Option<u64>,
    /// Total host time in milliseconds, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}

/// Result of a host edit batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    /// Number of edits applied.
    pub applied: u64,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// One word in a caption plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionWord {
    /// Text shown to the viewer.
    pub text: String,
    /// Inclusive start.
    pub start_ms: u64,
    /// Exclusive end.
    pub end_ms: u64,
}

/// One caption chunk in a plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionChunk {
    /// Stable chunk id.
    pub id: String,
    /// Spoken words.
    pub words: Vec<CaptionWord>,
    /// Optional pre-computed lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<Vec<String>>>,
    /// Display start, when it differs from the first word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<u64>,
    /// Display end, when it differs from the last word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
    /// Caption style document understood by the host adapter.
    #[serde(default)]
    pub style: Value,
}

/// The complete caption plan for one sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionPlan {
    /// Sequence to place the nested caption sequence in.
    pub sequence_id: String,
    /// Caption chunks in timeline order.
    pub chunks: Vec<CaptionChunk>,
}

/// A one-way progress event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    /// Stage name, for example `cutting`.
    pub stage: String,
    /// Completion in percent, from 0 to 100.
    pub percent: u8,
    /// Optional detail line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Optional estimated remaining time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_ms: Option<u64>,
}

/// A structured error returned by a host operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostError {
    /// Stable code the UI translates.
    pub code: String,
    /// Human-readable message.
    pub message: String,
}

/// Video or audio track family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// A video track.
    Video,
    /// An audio track.
    Audio,
}

/// A track reference by kind and zero-based index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRef {
    /// Track family.
    pub kind: TrackKind,
    /// Zero-based track index.
    pub index: u32,
}

/// Per-track cut mode (author decision H-165).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackMode {
    /// Audio analysis source; cut at the analysed ranges.
    Analyse,
    /// Not analysed; cut at the same ranges so the track stays in sync.
    Follow,
    /// Never cut or moved.
    Untouched,
}

/// One track's planner configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackConfig {
    /// Track reference.
    pub track: TrackRef,
    /// Display name.
    pub name: String,
    /// Locked tracks are forced untouched by the planner.
    pub locked: bool,
    /// Requested mode.
    pub mode: TrackMode,
}

/// One clip as read from the host, in ticks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipInfo {
    /// Track holding the clip.
    pub track: TrackRef,
    /// Clip name.
    pub name: String,
    /// Timeline start tick.
    pub start: Tick,
    /// Timeline end tick.
    pub end: Tick,
    /// Source in-point tick.
    pub in_point: Tick,
    /// Source out-point tick.
    pub out_point: Tick,
    /// Playback speed as a decimal string (no float on the wire).
    pub speed: String,
    /// Whether the clip is enabled.
    pub enabled: bool,
    /// Optional project item name used to check nested/title references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_item: Option<String>,
}

/// A transition attached to a track edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionInfo {
    /// Track holding the transition.
    pub track: TrackRef,
    /// Transition display name as the host reports it.
    pub name: String,
    /// Transition start tick.
    pub start: Tick,
    /// Transition end tick.
    pub end: Tick,
}

/// A sequence marker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerInfo {
    /// Marker name.
    pub name: String,
    /// Marker comments.
    pub comments: String,
    /// Marker start tick.
    pub start: Tick,
}

/// A half-open tick interval `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TickRange {
    /// Inclusive start tick.
    pub start: Tick,
    /// Exclusive end tick.
    pub end: Tick,
}

/// One host operation in a `cut.batch` message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum CutOperation {
    /// Split track items at `at` with QE razor (no ripple).
    Razor {
        /// Target track.
        track: TrackRef,
        /// Razor tick.
        at: Tick,
    },
    /// Remove the clip piece spanning `[start, end)` on the track.
    Remove {
        /// Target track.
        track: TrackRef,
        /// Piece start tick.
        start: Tick,
        /// Piece end tick.
        end: Tick,
    },
    /// Move the clip whose start/end match by `delta` ticks.
    Move {
        /// Target track.
        track: TrackRef,
        /// Piece start before the move.
        #[serde(rename = "fromStart")]
        from_start: Tick,
        /// Piece end before the move.
        #[serde(rename = "fromEnd")]
        from_end: Tick,
        /// Source in-point before the move (extra identity check).
        #[serde(rename = "fromInPoint")]
        from_in_point: Tick,
        /// Signed tick delta (can be 0 and is usually negative).
        #[serde(rename = "delta", with = "signed_tick_string")]
        delta: i64,
    },
}

/// Signed tick serialization as a decimal string (no float).
mod signed_tick_string {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty()
            || !text
                .strip_prefix('-')
                .unwrap_or(&text)
                .bytes()
                .all(|byte| byte.is_ascii_digit())
        {
            return Err(serde::de::Error::custom(format!(
                "invalid signed tick string {text:?}"
            )));
        }
        text.parse::<i64>().map_err(|error| {
            serde::de::Error::custom(format!("invalid tick delta {text:?}: {error}"))
        })
    }
}

/// Expected host state of one track before a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackExpectation {
    /// Track being checked.
    pub track: TrackRef,
    /// Number of clips expected on the track (`clips.numItems`).
    pub clip_count: u32,
    /// Start tick of the first clip on the track, when the track has clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_start: Option<Tick>,
    /// End tick of the last clip on the track, when the track has clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_end: Option<Tick>,
}

/// One bounded `cut.batch` request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutBatchRequest {
    /// Request id shared by all batches of one plan.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Total number of batches in the plan.
    pub batch_count: u32,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Operations executed in order by the host executor.
    pub operations: Vec<CutOperation>,
    /// Sequence-wide removal ranges for the stable CEP extract path, in
    /// execution order (back to front). Empty selects the legacy operation path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extract_ranges: Vec<TickRange>,
    /// Original track output states for the first extract batch (validated
    /// before any output is disabled).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub track_outputs: Vec<TrackMuteState>,
    /// Track outputs to disable on the first extract batch. `None` keeps the
    /// legacy bridge behavior (disable every enabled track); `Some([])`
    /// disables none. Ignored after the first batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_output_tracks: Option<Vec<TrackRef>>,
    /// Clip state the host checks before applying the operations.
    pub expected_before: Vec<TrackExpectation>,
    /// Transitions to remove before the final save (applied in the same host
    /// eval as the last cut batch so the run needs no second CEP round trip).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transition_remove: Vec<TransitionInfo>,
    /// Transitions to re-add after the final cut operations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transition_add: Vec<TransitionReAdd>,
    /// True for the final batch of the plan.
    pub last_batch: bool,
}

/// One bounded `uxp.cut.batch` request: one transaction of at most 100
/// same-phase UXP actions on one track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpCutBatchRequest {
    /// Request id shared by all batches of one plan.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Total number of UXP batches in the plan.
    pub batch_count: u32,
    /// Target sequence id (addressed by id, never by the active tab).
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Clip counts expected on the touched tracks before the transaction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected_before: Vec<TrackExpectation>,
    /// True for the final UXP batch of the plan.
    pub last_batch: bool,
    /// Homogeneous transaction executed by the UXP plugin.
    pub transaction: UxpCutTransaction,
}

/// One bounded UXP transaction. Every variant holds only same-phase actions:
/// dependent item edits (clone, tail trim, source out, head trim, move) never
/// share a transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum UxpCutTransaction {
    /// Clone original items at scratch positions (extra kept pieces only).
    Clone {
        /// Target track.
        track: TrackRef,
        /// Clone actions in execution order.
        items: Vec<UxpCloneItem>,
    },
    /// Remove original clips that were fully inside a removed range.
    RemoveOriginals {
        /// Target track.
        track: TrackRef,
        /// Original clip spans to remove.
        items: Vec<UxpRemoveItem>,
    },
    /// Set timeline end on track items (tail trim, first transaction step).
    SetEnd {
        /// Target track.
        track: TrackRef,
        /// End edits matched by the item's current start.
        items: Vec<UxpSetEndItem>,
    },
    /// Set source out point on track items (tail trim, second step).
    SetOut {
        /// Target track.
        track: TrackRef,
        /// Out-point edits matched by the item's current start.
        items: Vec<UxpSetOutItem>,
    },
    /// Set source in point on track items (head trim; shifts the item start).
    SetIn {
        /// Target track.
        track: TrackRef,
        /// In-point edits matched by the item's current start.
        items: Vec<UxpSetInItem>,
    },
    /// Move trimmed track items into their final layout slots.
    Move {
        /// Target track.
        track: TrackRef,
        /// Moves matched by the item's current start.
        items: Vec<UxpMoveItem>,
    },
}

/// Clone action for one extra kept piece.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpCloneItem {
    /// Current timeline start of the source original item.
    pub source_start: Tick,
    /// Scratch timeline start where the clone is placed.
    pub scratch_start: Tick,
}

/// Removal of an original clip with no kept pieces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpRemoveItem {
    /// Original clip start tick.
    pub start: Tick,
    /// Original clip end tick.
    pub end: Tick,
}

/// `setEnd` action on one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpSetEndItem {
    /// Current timeline start tick of the item.
    pub clip_start: Tick,
    /// New timeline end tick.
    pub end: Tick,
}

/// `setOutPoint` action on one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpSetOutItem {
    /// Current timeline start tick of the item.
    pub clip_start: Tick,
    /// New source out-point tick.
    pub out_point: Tick,
}

/// `setInPoint` action on one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpSetInItem {
    /// Current timeline start tick of the item before the in-point shift.
    pub clip_start: Tick,
    /// New source in-point tick.
    pub in_point: Tick,
}

/// Move action on one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UxpMoveItem {
    /// Current timeline start tick of the item before the move.
    pub clip_start: Tick,
    /// Signed tick delta serialized as a decimal string.
    #[serde(with = "signed_tick_string")]
    pub delta: i64,
}

/// Numeric counters reported by batched host calls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchCounts {
    /// Razor operations applied.
    #[serde(default)]
    pub razors: u64,
    /// Clip pieces removed.
    #[serde(default)]
    pub removes: u64,
    /// Clip moves applied.
    #[serde(default)]
    pub moves: u64,
    /// Sequence ranges extracted (Mark In + Mark Out + QE extract).
    #[serde(default)]
    pub extracts: u64,
    /// Track-item trims applied (set end/out/in actions).
    #[serde(default)]
    pub trimmed: u64,
    /// Transitions removed.
    #[serde(default)]
    pub transitions_removed: u64,
    /// Transitions re-added with QE.
    #[serde(default)]
    pub transitions_added: u64,
    /// Sequence markers moved.
    #[serde(default)]
    pub markers_moved: u64,
    /// Sequence markers deleted.
    #[serde(default)]
    pub markers_deleted: u64,
    /// Working tracks cleared.
    #[serde(default)]
    pub cleared: u64,
    /// Backup clips cloned back.
    #[serde(default)]
    pub cloned: u64,
    /// Native graphics rebuilt from a template because no original survived.
    #[serde(default)]
    pub rebuilt_graphics: u64,
    /// Clips read back.
    #[serde(default)]
    pub read: u64,
}

/// Result of one batched host call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchReport {
    /// Request id of the batch.
    pub request_id: String,
    /// Batch index answered.
    pub batch_index: u32,
    /// Number of operations or items applied.
    pub applied: u64,
    /// Detailed counters.
    #[serde(default)]
    pub counts: BatchCounts,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
    /// Transitions read back after `transitions.apply` when the host supplies them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<TransitionInfo>,
}

/// `restore.prepare` request (CEP clears working tracks and reads the backup).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePrepareRequest {
    /// Request id shared by the restore batches.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Sequence id of the working sequence.
    pub sequence_id: String,
    /// Name of the working sequence.
    pub sequence_name: String,
    /// Name of the backup sequence in `SvaraFlow/Backups`.
    pub backup_name: String,
    /// Tracks whose clips are read from the backup and cleared on the working sequence.
    /// Empty means every video and audio track of the working sequence.
    #[serde(default)]
    pub tracks: Vec<TrackRef>,
    /// True for the final prepare batch.
    #[serde(default)]
    pub last_batch: bool,
    /// Keep non-insertable clips (native graphics) that have a surviving
    /// piece in the working sequence so the CEP `restore.batch` can retrim
    /// them back to the backup state.
    #[serde(default)]
    pub preserve_unsupported: bool,
}

/// `restore.prepare` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePrepareResponse {
    /// Request id answered.
    pub request_id: String,
    /// Batch index answered.
    pub batch_index: u32,
    /// Clips cleared from the working tracks.
    pub applied: u64,
    /// Detailed counters.
    #[serde(default)]
    pub counts: BatchCounts,
    /// Backup clips of the requested tracks.
    #[serde(default)]
    pub clips: Vec<ClipInfo>,
    /// Backup transitions (sent on the final batch).
    #[serde(default)]
    pub transitions: Vec<TransitionInfo>,
    /// Backup sequence markers (sent on the final batch).
    #[serde(default)]
    pub markers: Vec<MarkerInfo>,
    /// All video and audio tracks of the working sequence.
    #[serde(default)]
    pub tracks: Vec<TrackRef>,
    /// Locked tracks that must not be cleared or cloned.
    #[serde(default)]
    pub locked: Vec<TrackRef>,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// `restore.batch` request (UXP clones backup items back).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBatchRequest {
    /// Request id shared by the restore batches.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Total restore batches.
    pub batch_count: u32,
    /// Working sequence id (must stay unchanged).
    pub sequence_id: String,
    /// Working sequence name.
    pub working_name: String,
    /// Backup sequence name in `SvaraFlow/Backups`.
    pub backup_name: String,
    /// Tracks cloned in this batch.
    pub tracks: Vec<TrackRef>,
    /// Locked tracks that must not be modified.
    #[serde(default)]
    pub locked: Vec<TrackRef>,
    /// True for the final batch.
    pub last_batch: bool,
}

/// Timeline baseline captured at cut time for route B restore verification.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBaseline {
    /// Clips on every track before the cut.
    #[serde(default)]
    pub clips: Vec<ClipInfo>,
    /// Sequence markers before the cut.
    #[serde(default)]
    pub markers: Vec<MarkerInfo>,
    /// Track transitions before the cut.
    #[serde(default)]
    pub transitions: Vec<TransitionInfo>,
}

/// `restore.swap` request: one phase of the route B backup swap (CEP).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSwapRequest {
    /// Request id shared by the swap phases.
    pub request_id: String,
    /// Swap phase: `prepare`, `rename`, `repoint`, `delete` or `finalize`.
    pub phase: String,
    /// Old working sequence id.
    pub sequence_id: String,
    /// Working sequence name that the restored sequence must keep.
    pub sequence_name: String,
    /// Backup sequence name created before the cut.
    pub backup_name: String,
    /// Host sequence id of the backup clone, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_id: Option<String>,
    /// Full bin path of the working sequence recorded before the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_bin_path: Option<String>,
    /// Playhead position captured from the working sequence before the swap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_seconds: Option<f64>,
}

/// Host step timings reported by one `restore.swap` phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSwapTimings {
    /// Finding the working and backup sequences.
    #[serde(default)]
    pub find_ms: u64,
    /// Renaming the working and backup sequences.
    #[serde(default)]
    pub rename_ms: u64,
    /// Copying project metadata, label, settings, in/out and work area.
    #[serde(default)]
    pub metadata_ms: u64,
    /// Moving the backup project item into the working bin.
    #[serde(default)]
    pub move_ms: u64,
    /// Re-pointing nested clips in other sequences.
    #[serde(default)]
    pub repoint_ms: u64,
    /// Deleting the old working sequence.
    #[serde(default)]
    pub delete_ms: u64,
    /// Removing empty backup bins.
    #[serde(default)]
    pub cleanup_ms: u64,
    /// Activating the restored sequence and restoring the playhead.
    #[serde(default)]
    pub activate_ms: u64,
    /// Verifying nested references and identity.
    #[serde(default)]
    pub verify_ms: u64,
    /// Saving the project.
    #[serde(default)]
    pub save_ms: u64,
}

/// Empty backup-bin cleanup result of `restore.swap`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSwapBinCleanup {
    /// True when the empty `Backups` bin was removed.
    #[serde(default)]
    pub backups_deleted: bool,
    /// True when the empty `SvaraFlow` bin was removed.
    #[serde(default)]
    pub svara_deleted: bool,
    /// Cleanup errors.
    #[serde(default)]
    pub errors: Vec<String>,
}

/// Identity preservation checks reported by `restore.swap`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSwapIdentity {
    /// True when an old working sequence existed and was compared.
    #[serde(default)]
    pub compared: bool,
    /// Same project bin.
    #[serde(default)]
    pub bin_same: bool,
    /// Same project-item colour label.
    #[serde(default)]
    pub label_same: bool,
    /// Same project metadata document.
    #[serde(default)]
    pub metadata_same: bool,
    /// Same XMP metadata document.
    #[serde(default)]
    pub xmp_same: bool,
    /// Same sequence settings.
    #[serde(default)]
    pub settings_same: bool,
    /// Same sequence in/out points.
    #[serde(default)]
    pub in_out_same: bool,
    /// Same work area settings.
    #[serde(default)]
    pub work_area_same: bool,
    /// Same caption tracks.
    #[serde(default)]
    pub caption_tracks_same: bool,
    /// Same track names, locks, targeting and output flags.
    #[serde(default)]
    pub track_flags_same: bool,
    /// Same playhead position.
    #[serde(default)]
    pub player_same: bool,
    /// Human-readable notes for unsupported copies or mismatches.
    #[serde(default)]
    pub details: Vec<String>,
}

/// `restore.swap` response (CEP route B).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSwapResponse {
    /// Request id answered.
    #[serde(default)]
    pub request_id: String,
    /// Swap phase answered.
    #[serde(default)]
    pub phase: String,
    /// Old working sequence id.
    #[serde(default)]
    pub old_sequence_id: String,
    /// Whether the old working sequence is still present.
    #[serde(default)]
    pub old_sequence_present: bool,
    /// Name of the old working sequence, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_sequence_name: Option<String>,
    /// Host sequence id of the backup (the restored working sequence).
    #[serde(default)]
    pub backup_sequence_id: String,
    /// Whether the backup sequence is present.
    #[serde(default)]
    pub backup_present: bool,
    /// Name of the backup sequence.
    #[serde(default)]
    pub backup_name: String,
    /// Working sequence name.
    #[serde(default)]
    pub working_name: String,
    /// Project item node id of the restored working sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_item_node_id: Option<String>,
    /// Nested clips inspected across other sequences.
    #[serde(default)]
    pub references_checked: u64,
    /// Nested clips re-pointed to the backup project item.
    #[serde(default)]
    pub references_repointed: u64,
    /// Nested clips already pointing at the backup project item.
    #[serde(default)]
    pub references_already_pointing: u64,
    /// Nested clips that could not be re-pointed.
    #[serde(default)]
    pub unresolved_references: Vec<String>,
    /// True when the backup project item was moved to the working bin.
    #[serde(default)]
    pub moved_to_bin: bool,
    /// True when the old working sequence was deleted.
    #[serde(default)]
    pub old_deleted: bool,
    /// True when the backup is now the working sequence.
    #[serde(default)]
    pub swapped: bool,
    /// Empty backup-bin cleanup result.
    #[serde(default)]
    pub bin_cleanup: RestoreSwapBinCleanup,
    /// Active sequence id after activating the restored sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_sequence_id: Option<String>,
    /// Playhead position read back after the swap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_restored_seconds: Option<f64>,
    /// Playhead position captured from the old working sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_player_seconds: Option<f64>,
    /// True when the project was saved after the swap.
    #[serde(default)]
    pub project_saved: bool,
    /// True when the restored sequence is open in the Timeline panel.
    #[serde(default)]
    pub timeline_open: bool,
    /// Identity preservation checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<RestoreSwapIdentity>,
    /// Host step timings.
    #[serde(default)]
    pub timings: RestoreSwapTimings,
    /// Host-reported total duration in milliseconds.
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// A mapped transition to re-add with QE.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionReAdd {
    /// Track holding the transition.
    pub track: TrackRef,
    /// Transition name.
    pub name: String,
    /// Mapped start tick.
    pub start: Tick,
    /// Mapped end tick.
    pub end: Tick,
    /// Tick where the target clip starts (QE addTransition attaches at its head).
    pub target_start: Tick,
}

/// `sequence.usage` request (CEP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceUsageRequest {
    /// Request id.
    pub request_id: String,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
}

/// `sequence.usage` response (CEP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceUsageResponse {
    /// Request id answered.
    pub request_id: String,
    /// Other sequences that contain a nest of the target.
    pub containing_count: u32,
    /// Sequences scanned before stopping.
    pub scanned_count: u32,
    /// True when the 2 s scan cap stopped the scan; count is then a lower bound.
    pub capped: bool,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// `transitions.read` request (CEP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionsReadRequest {
    /// Request id.
    pub request_id: String,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
}

/// `transitions.read` response (CEP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionsReadResponse {
    /// Request id answered.
    pub request_id: String,
    /// Transitions on the target sequence.
    #[serde(default)]
    pub transitions: Vec<TransitionInfo>,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// `transitions.apply` request (CEP QE).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionsApplyRequest {
    /// Request id.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Misplaced or dropped transitions to remove.
    #[serde(default)]
    pub remove: Vec<TransitionInfo>,
    /// Mapped transitions to add.
    #[serde(default)]
    pub add: Vec<TransitionReAdd>,
}

/// A sequence marker move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerMove {
    /// Marker name.
    pub name: String,
    /// Marker comments.
    pub comments: String,
    /// Original start tick.
    pub from: Tick,
    /// Mapped start tick.
    pub to: Tick,
}

/// A sequence marker delete (its source time was removed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerDelete {
    /// Marker name.
    pub name: String,
    /// Marker comments.
    pub comments: String,
    /// Original start tick.
    pub from: Tick,
}

/// `markers.apply` request (UXP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkersApplyRequest {
    /// Request id.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Marker moves.
    #[serde(default)]
    pub moves: Vec<MarkerMove>,
    /// Marker deletes.
    #[serde(default)]
    pub deletes: Vec<MarkerDelete>,
    /// Markers to add (used when restoring a backup's marker set).
    #[serde(default)]
    pub adds: Vec<MarkerInfo>,
    /// True for the final marker batch.
    #[serde(default)]
    pub last_batch: bool,
}

/// `clips.read` request (UXP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipsReadRequest {
    /// Request id.
    pub request_id: String,
    /// Zero-based batch index: which group of tracks is read.
    pub batch_index: u32,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Tracks to read.
    pub tracks: Vec<TrackRef>,
}

/// `clips.read` response (UXP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipsReadResponse {
    /// Request id answered.
    pub request_id: String,
    /// Batch index answered.
    pub batch_index: u32,
    /// Clips read from the requested tracks.
    pub clips: Vec<ClipInfo>,
    /// Sequence markers read.
    #[serde(default)]
    pub markers: Vec<MarkerInfo>,
    /// Transitions read when the host exposes them.
    #[serde(default)]
    pub transitions: Vec<TransitionInfo>,
    /// Number of clips read.
    pub applied: u64,
    /// Detailed counters.
    #[serde(default)]
    pub counts: BatchCounts,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}

/// `audio.render` request (CEP host-render fallback).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRenderRequest {
    /// Request id.
    pub request_id: String,
    /// Zero-based batch index.
    pub batch_index: u32,
    /// Target sequence id.
    pub sequence_id: String,
    /// Target sequence name.
    pub sequence_name: String,
    /// Range start tick.
    pub start: Tick,
    /// Range end tick.
    pub end: Tick,
    /// Absolute path where the host writes the WAV file.
    pub output_path: String,
}

/// `audio.render` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRenderResponse {
    /// Request id answered.
    pub request_id: String,
    /// Batch index answered.
    pub batch_index: u32,
    /// Number of files written (1 on success).
    pub applied: u64,
    /// Detailed counters.
    #[serde(default)]
    pub counts: BatchCounts,
    /// Path of the rendered WAV file.
    pub path: String,
    /// Host-reported duration in milliseconds.
    pub elapsed_ms: u64,
}
