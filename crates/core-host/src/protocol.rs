//! The bridge protocol: envelope, message names and typed payloads.
//!
//! Every message is JSON in one envelope:
//! `{ protocolVersion, id?, type, payload }`. Requests and responses carry an
//! id; `progress` and `error` events do not. The major version is checked
//! before any payload is trusted.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Protocol version implemented by this crate.
pub const PROTOCOL_VERSION: &str = "1.0";
/// Major version accepted by this build.
pub const PROTOCOL_MAJOR: u32 = 1;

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
/// `app -> bridge`: remove ranges in place, in batches.
pub const CUT_APPLY: &str = "cut.apply";
/// `app -> bridge`: restore a backup.
pub const RESTORE: &str = "restore";
/// `app -> bridge`: build the caption sequence.
pub const CAPTIONS_APPLY: &str = "captions.apply";
/// `bridge -> app`: one-way progress.
pub const PROGRESS: &str = "progress";
/// `bridge -> app`: a structured failure.
pub const ERROR: &str = "error";

/// Every message type in protocol v1.
pub const MESSAGE_TYPES: &[&str] = &[
    HELLO,
    SEQUENCE_GET,
    SCOPE_GET,
    AUDIO_MAP,
    BACKUP_CREATE,
    CUT_APPLY,
    RESTORE,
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
}

impl From<&Hello> for HelloInfo {
    fn from(hello: &Hello) -> Self {
        Self {
            host: hello.host.clone(),
            host_version: hello.host_version.clone(),
            bridge_version: hello.bridge_version.clone(),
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
    /// Optional host-specific kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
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
    /// Sequence name at backup time.
    pub sequence_name: String,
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
