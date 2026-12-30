//! The typed host adapter used by the app and implemented by T5.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;

use crate::error::{Error, Result};
use crate::protocol::{
    ApplyReport, AudioMap, AudioRenderRequest, AudioRenderResponse, BackupInfo, BatchReport,
    BridgeComponent, CaptionPlan, ClipsReadRequest, ClipsReadResponse, CutBatchRequest, HelloInfo,
    LocksRestoreRequest, LocksRestoreResponse, MarkersApplyRequest, OutputsRestoreRequest,
    OutputsRestoreResponse, Range, RestoreBatchRequest, RestorePrepareRequest,
    RestorePrepareResponse, RestoreSwapRequest, RestoreSwapResponse, ScopeMode, ScopeSelection,
    SequenceInfo, SequenceUsageRequest, SequenceUsageResponse, TransitionsApplyRequest,
    TransitionsReadRequest, TransitionsReadResponse, UxpCutBatchRequest, AUDIO_MAP, AUDIO_RENDER,
    BACKUP_CREATE, CAPTIONS_APPLY, CLIPS_READ, CUT_APPLY, CUT_BATCH, LOCKS_RESTORE, MARKERS_APPLY,
    OUTPUTS_RESTORE, RESTORE, RESTORE_BATCH, RESTORE_PREPARE, RESTORE_SWAP, SCOPE_GET,
    SEQUENCE_GET, SEQUENCE_USAGE, TRANSITIONS_APPLY, TRANSITIONS_READ, UXP_CUT_BATCH,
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

    /// Restore a backup by id (legacy v1.0 single message).
    async fn restore(&self, backup_id: &str) -> Result<()>;

    /// Build the nested caption sequence.
    async fn captions_apply(&self, plan: &CaptionPlan) -> Result<ApplyReport>;

    /// One bounded batch of cut operations (CEP).
    async fn cut_batch(&self, request: &CutBatchRequest) -> Result<BatchReport>;

    /// One bounded UXP clone/trim/move cut transaction (UXP).
    async fn uxp_cut_batch(&self, request: &UxpCutBatchRequest) -> Result<BatchReport>;

    /// Currently connected bridge components. Legacy adapters report one CEP
    /// component, selecting the sequence-razor fallback cut.
    async fn connected_components(&self) -> Vec<BridgeComponent> {
        vec![BridgeComponent::Cep]
    }

    /// Clear working tracks and read the backup state before a restore (CEP).
    async fn restore_prepare(
        &self,
        request: &RestorePrepareRequest,
    ) -> Result<RestorePrepareResponse>;

    /// Clone backup items back into the working sequence (UXP legacy path).
    async fn restore_batch(&self, request: &RestoreBatchRequest) -> Result<BatchReport>;

    /// One phase of the route B swap of the working sequence for its backup (CEP).
    async fn restore_swap(&self, request: &RestoreSwapRequest) -> Result<RestoreSwapResponse>;

    /// Remove misplaced transitions and re-add mapped ones with QE (CEP).
    async fn transitions_apply(&self, request: &TransitionsApplyRequest) -> Result<BatchReport>;

    /// Read the target sequence's transitions before planning (CEP).
    async fn transitions_read(
        &self,
        request: &TransitionsReadRequest,
    ) -> Result<TransitionsReadResponse>;

    /// Count other sequences that nest this sequence (CEP, capped scan).
    async fn sequence_usage(&self, request: &SequenceUsageRequest)
        -> Result<SequenceUsageResponse>;

    /// Move or delete sequence markers (UXP).
    async fn markers_apply(&self, request: &MarkersApplyRequest) -> Result<BatchReport>;

    /// Restore the original locked state of sequence tracks (CEP).
    async fn locks_restore(&self, request: &LocksRestoreRequest) -> Result<LocksRestoreResponse>;

    /// Restore the original output (mute) state of sequence tracks (CEP).
    async fn outputs_restore(
        &self,
        request: &OutputsRestoreRequest,
    ) -> Result<OutputsRestoreResponse>;

    /// Read clips, markers and transitions back from the sequence (UXP).
    async fn clips_read(&self, request: &ClipsReadRequest) -> Result<ClipsReadResponse>;

    /// Render a sequence range to WAV for the host-render fallback (CEP).
    async fn audio_render(&self, request: &AudioRenderRequest) -> Result<AudioRenderResponse>;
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

    async fn cut_batch(&self, request: &CutBatchRequest) -> Result<BatchReport> {
        self.server.call(CUT_BATCH, json!(request)).await
    }

    async fn uxp_cut_batch(&self, request: &UxpCutBatchRequest) -> Result<BatchReport> {
        self.server.call(UXP_CUT_BATCH, json!(request)).await
    }

    async fn connected_components(&self) -> Vec<BridgeComponent> {
        self.server.connected_components().await
    }

    async fn restore_prepare(
        &self,
        request: &RestorePrepareRequest,
    ) -> Result<RestorePrepareResponse> {
        self.server.call(RESTORE_PREPARE, json!(request)).await
    }

    async fn restore_batch(&self, request: &RestoreBatchRequest) -> Result<BatchReport> {
        self.server.call(RESTORE_BATCH, json!(request)).await
    }

    async fn restore_swap(&self, request: &RestoreSwapRequest) -> Result<RestoreSwapResponse> {
        self.server.call(RESTORE_SWAP, json!(request)).await
    }

    async fn transitions_apply(&self, request: &TransitionsApplyRequest) -> Result<BatchReport> {
        self.server.call(TRANSITIONS_APPLY, json!(request)).await
    }

    async fn transitions_read(
        &self,
        request: &TransitionsReadRequest,
    ) -> Result<TransitionsReadResponse> {
        self.server.call(TRANSITIONS_READ, json!(request)).await
    }

    async fn sequence_usage(
        &self,
        request: &SequenceUsageRequest,
    ) -> Result<SequenceUsageResponse> {
        self.server.call(SEQUENCE_USAGE, json!(request)).await
    }

    async fn markers_apply(&self, request: &MarkersApplyRequest) -> Result<BatchReport> {
        self.server.call(MARKERS_APPLY, json!(request)).await
    }

    async fn locks_restore(&self, request: &LocksRestoreRequest) -> Result<LocksRestoreResponse> {
        self.server.call(LOCKS_RESTORE, json!(request)).await
    }

    async fn outputs_restore(
        &self,
        request: &OutputsRestoreRequest,
    ) -> Result<OutputsRestoreResponse> {
        self.server.call(OUTPUTS_RESTORE, json!(request)).await
    }

    async fn clips_read(&self, request: &ClipsReadRequest) -> Result<ClipsReadResponse> {
        self.server.call(CLIPS_READ, json!(request)).await
    }

    async fn audio_render(&self, request: &AudioRenderRequest) -> Result<AudioRenderResponse> {
        self.server.call(AUDIO_RENDER, json!(request)).await
    }
}
