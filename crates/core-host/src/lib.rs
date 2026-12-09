//! Host integration for SvaraFlow: the bridge protocol, host adapters, host
//! discovery, and backup and restore orchestration.
//!
//! The app runs a loopback WebSocket server ([`BridgeServer`]); the host-side
//! bridge authenticates with a per-session token and answers typed requests
//! ([`HostAdapter`]). Host discovery is read-only and uses the tested-version
//! table in `assets/hosts.json`.

#![deny(missing_docs)]

mod adapter;
mod error;
mod hosts;
mod installer;
mod protocol;
mod security;
mod server;

pub use adapter::{HostAdapter, RemoteHost};
pub use error::{Error, Result};
pub use hosts::{
    detect_hosts, detect_installed, DetectedHost, HostRule, HostStatus, HostsConfig, InstalledApp,
    SetupInfo, HOSTS_SCHEMA_VERSION,
};
pub use installer::{HostInstaller, MockInstaller};
pub use protocol::{
    version_major, ApplyReport, AudioMap, AudioTrack, BackupInfo, CaptionChunk, CaptionPlan,
    CaptionWord, ClipSpec, Envelope, ErrorPayload, Hello, HelloInfo, HostError, ProgressEvent,
    Range, ScopeMode, ScopeSelection, SequenceInfo, AUDIO_MAP, BACKUP_CREATE, CAPTIONS_APPLY,
    CUT_APPLY, ERROR, HELLO, MESSAGE_TYPES, PROGRESS, PROTOCOL_MAJOR, PROTOCOL_VERSION, RESTORE,
    SCOPE_GET, SEQUENCE_GET,
};
pub use security::{constant_time_eq, generate_token};
pub use server::{protocol_major, protocol_version, BridgeServer, REQUEST_TIMEOUT};
