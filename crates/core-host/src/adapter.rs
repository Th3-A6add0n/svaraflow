//! The typed host adapter used by the app and implemented by T5.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;

use crate::error::{Error, Result};
use crate::protocol::{
    ApplyReport, AudioMap, BackupInfo, CaptionPlan, HelloInfo, Range, ScopeMode, ScopeSelection,
    SequenceInfo, AUDIO_MAP, BACKUP_CREATE, CAPTIONS_APPLY, CUT_APPLY, RESTORE, SCOPE_GET,
    SEQUENCE_GET,
};
use crate::server::BridgeServer;

/// Operations the app needs from a host.
///
/// The bridge server only moves JSON. T5 implements this trait for Premiere
/// and Resolve; [`RemoteHost`] is the generic implementation that speaks the
/// protocol to whichever bridge is connected.
#[async_trait]
pub trait HostAdapter: Send + Sync {
    /// Identity of the connected host.
    async fn hello(&self) -> Result<HelloInfo>;

    /// Metadata of the active sequence.
    async fn sequence_get(&self) -> Result<SequenceInfo>;

    /// Ranges and tracks for the chosen scope.
    async fn scope_get(&self, mode: ScopeMode) -> Result<ScopeSelection>;

    /// Source clips for the selected tracks.
    async fn audio_map(&self, track_ids: &[String]) -> Result<AudioMap>;

    /// Create a backup of the active sequence.
    async fn backup_create(&self) -> Result<BackupInfo>;

    /// Remove ranges in place.
    async fn cut_apply(&self, backup_id: &str, ranges: &[Range]) -> Result<ApplyReport>;

    /// Restore a backup by id.
    async fn restore(&self, backup_id: &str) -> Result<()>;

    /// Build the nested caption sequence.
    async fn captions_apply(&self, plan: &CaptionPlan) -> Result<ApplyReport>;
}

/// A [`HostAdapter`] backed by the live bridge connection.
pub struct RemoteHost {
    server: Arc<BridgeServer>,
}

impl RemoteHost {
    /// Wrap a running server.
    pub fn new(server: Arc<BridgeServer>) -> Self {
        Self { server }
    }
}

#[async_trait]
impl HostAdapter for RemoteHost {
    async fn hello(&self) -> Result<HelloInfo> {
        self.server
            .connected_host()
            .await
            .ok_or(Error::NotConnected)
    }

    async fn sequence_get(&self) -> Result<SequenceInfo> {
        self.server.call(SEQUENCE_GET, json!({})).await
    }

    async fn scope_get(&self, mode: ScopeMode) -> Result<ScopeSelection> {
        self.server.call(SCOPE_GET, json!({ "mode": mode })).await
    }

    async fn audio_map(&self, track_ids: &[String]) -> Result<AudioMap> {
        self.server
            .call(AUDIO_MAP, json!({ "trackIds": track_ids }))
            .await
    }

    async fn backup_create(&self) -> Result<BackupInfo> {
        self.server.call(BACKUP_CREATE, json!({})).await
    }

    async fn cut_apply(&self, backup_id: &str, ranges: &[Range]) -> Result<ApplyReport> {
        self.server
            .call(
                CUT_APPLY,
                json!({ "backupId": backup_id, "ranges": ranges }),
            )
            .await
    }

    async fn restore(&self, backup_id: &str) -> Result<()> {
        let _: serde_json::Value = self
            .server
            .call(RESTORE, json!({ "backupId": backup_id }))
            .await?;
        Ok(())
    }

    async fn captions_apply(&self, plan: &CaptionPlan) -> Result<ApplyReport> {
        self.server
            .call(CAPTIONS_APPLY, json!({ "plan": plan }))
            .await
    }
}
