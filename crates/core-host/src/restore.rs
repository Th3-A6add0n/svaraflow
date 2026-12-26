//! Restore one sequence from its host backup through the CEP and UXP bridges.
//!
//! B2 route: CEP clears the unlocked working tracks and reads the backup
//! clips/transitions/markers; markers are replaced with the backup markers
//! first (UXP marker action handles become invalid after UXP clip edits on
//! 26.5.2); UXP clones the backup clips back with fresh handles per track
//! transaction; CEP re-adds transitions with QE; then the clip list, markers
//! and transitions are read back and verified.

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::adapter::HostAdapter;
use crate::error::Result;
use crate::orchestrator::PhaseTiming;
use crate::planner::{track_order, verify_clips};
use crate::protocol::{
    BatchReport, BridgeComponent, ClipsReadRequest, MarkerDelete, MarkerInfo, MarkersApplyRequest,
    RestoreBatchRequest, RestorePrepareRequest, TransitionInfo, TransitionReAdd,
    TransitionsApplyRequest,
};

/// Restore request from the app or the bench.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRequest {
    /// Working sequence id (must stay unchanged).
    pub sequence_id: String,
    /// Working sequence name.
    pub sequence_name: String,
    /// Backup sequence name in `SvaraFlow/Backups`.
    pub backup_name: String,
}

/// Result of a restore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    /// `completed` or `failed`.
    pub status: String,
    /// Stable error code on failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Human-readable failure detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    /// Working sequence id (unchanged).
    pub sequence_id: String,
    /// Working sequence name.
    pub sequence_name: String,
    /// Backup sequence name.
    pub backup_name: String,
    /// Clips cleared from the unlocked working tracks.
    pub cleared: u64,
    /// Backup clips cloned back.
    pub cloned: u64,
    /// Number of backup clips expected after restore.
    pub expected_clips: usize,
    /// Clip verification.
    pub verification: crate::planner::ClipVerification,
    /// Whether the read-back markers equal the backup markers.
    pub markers_match: bool,
    /// Whether the read-back transitions equal the backup transitions.
    pub transitions_match: bool,
    /// Expected transition count.
    pub transitions_expected: usize,
    /// Observed transition count.
    pub transitions_observed: usize,
    /// Restore batch report.
    pub batch_report: BatchReport,
    /// Transition step report when transitions were restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions_report: Option<BatchReport>,
    /// Marker step report when markers were replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers_report: Option<BatchReport>,
    /// Timed phases.
    pub phases: Vec<PhaseTiming>,
    /// Wall time in milliseconds.
    pub elapsed_ms: u64,
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn restore_compare_clips(clips: &[crate::protocol::ClipInfo]) -> Vec<crate::protocol::ClipInfo> {
    clips
        .iter()
        .cloned()
        .map(|mut clip| {
            // Native generator items (for example Graphic) can report no
            // project item after a UXP clone while the backup reports the
            // item's display name; the name is the clip's own display name.
            if clip.project_item.is_none() {
                clip.project_item = Some(clip.name.clone());
            }
            clip
        })
        .collect()
}

fn canonical_markers(mut markers: Vec<MarkerInfo>) -> Vec<MarkerInfo> {
    markers.sort_by(|left, right| {
        (left.start.0, &left.name, &left.comments).cmp(&(
            right.start.0,
            &right.name,
            &right.comments,
        ))
    });
    markers
}

fn canonical_transitions(mut transitions: Vec<TransitionInfo>) -> Vec<TransitionInfo> {
    transitions.sort_by(|left, right| {
        (
            track_order(left.track),
            left.start.0,
            left.end.0,
            &left.name,
        )
            .cmp(&(
                track_order(right.track),
                right.start.0,
                right.end.0,
                &right.name,
            ))
    });
    transitions
}

/// Restore one sequence from its backup through the connected bridge.
pub async fn execute_restore<H: HostAdapter + ?Sized>(
    host: &H,
    request: &RestoreRequest,
) -> Result<RestoreReport> {
    execute_restore_with_progress(host, request, |_| {}).await
}

/// Restore one sequence and report each step as it starts, so a crash journal
/// can record how far a restore got and the next session can resume it.
pub async fn execute_restore_with_progress<H: HostAdapter + ?Sized, F>(
    host: &H,
    request: &RestoreRequest,
    on_step: F,
) -> Result<RestoreReport>
where
    F: Fn(&str) + Send + Sync,
{
    let started = Instant::now();
    let mut phases = Vec::new();
    let components = host.connected_components().await;
    let use_uxp_restore = cfg!(feature = "uxp-dev")
        && crate::dev_switch::uxp_dev_enabled()
        && components.contains(&BridgeComponent::Uxp);

    on_step("prepare");
    let prepare_started = Instant::now();
    let prepare = host
        .restore_prepare(&RestorePrepareRequest {
            request_id: "restore".to_string(),
            batch_index: 0,
            sequence_id: request.sequence_id.clone(),
            sequence_name: request.sequence_name.clone(),
            backup_name: request.backup_name.clone(),
            tracks: Vec::new(),
            last_batch: true,
            preserve_unsupported: !use_uxp_restore,
        })
        .await?;
    phases.push(PhaseTiming {
        phase: "prepare".to_string(),
        elapsed_ms: elapsed_ms(prepare_started),
    });
    let tracks = if prepare.tracks.is_empty() {
        Vec::new()
    } else {
        prepare.tracks.clone()
    };
    let locked = prepare.locked.clone();

    // Replace markers before restoring clips: on Premiere 26.5.2 UXP marker
    // action constructors reject marker handles after UXP clip edits, while
    // they work immediately after the CEP prepare edit.
    on_step("restoreMarkers");
    let markers_started = Instant::now();
    let current_markers = host
        .clips_read(&ClipsReadRequest {
            request_id: "restore-markers-read".to_string(),
            batch_index: 0,
            sequence_id: request.sequence_id.clone(),
            sequence_name: request.sequence_name.clone(),
            tracks: Vec::new(),
        })
        .await?;
    let mut markers_report: Option<BatchReport> = None;
    if canonical_markers(current_markers.markers.clone())
        != canonical_markers(prepare.markers.clone())
    {
        let deletes = current_markers
            .markers
            .iter()
            .map(|marker| MarkerDelete {
                name: marker.name.clone(),
                comments: marker.comments.clone(),
                from: marker.start,
            })
            .collect();
        markers_report = Some(
            host.markers_apply(&MarkersApplyRequest {
                request_id: "restore-markers".to_string(),
                batch_index: 0,
                sequence_id: request.sequence_id.clone(),
                sequence_name: request.sequence_name.clone(),
                moves: Vec::new(),
                deletes,
                adds: prepare.markers.clone(),
                last_batch: true,
            })
            .await?,
        );
    }
    phases.push(PhaseTiming {
        phase: "restoreMarkers".to_string(),
        elapsed_ms: elapsed_ms(markers_started),
    });

    on_step("restoreClips");
    let batch_started = Instant::now();
    let batch_report = host
        .restore_batch(&RestoreBatchRequest {
            request_id: "restore".to_string(),
            batch_index: 0,
            batch_count: 1,
            sequence_id: request.sequence_id.clone(),
            working_name: request.sequence_name.clone(),
            backup_name: request.backup_name.clone(),
            tracks: tracks.clone(),
            locked: locked.clone(),
            last_batch: true,
        })
        .await?;
    phases.push(PhaseTiming {
        phase: "restoreClips".to_string(),
        elapsed_ms: elapsed_ms(batch_started),
    });

    on_step("restoreTransitions");
    let transitions_started = Instant::now();
    let mut transitions_report: Option<BatchReport> = None;
    if !prepare.transitions.is_empty() {
        let add: Vec<TransitionReAdd> = prepare
            .transitions
            .iter()
            .map(|transition| TransitionReAdd {
                track: transition.track,
                name: transition.name.clone(),
                start: transition.start,
                end: transition.end,
                target_start: transition.end,
            })
            .collect();
        transitions_report = Some(
            host.transitions_apply(&TransitionsApplyRequest {
                request_id: "restore-transitions".to_string(),
                batch_index: 0,
                sequence_id: request.sequence_id.clone(),
                sequence_name: request.sequence_name.clone(),
                remove: Vec::new(),
                add,
            })
            .await?,
        );
    }
    phases.push(PhaseTiming {
        phase: "restoreTransitions".to_string(),
        elapsed_ms: elapsed_ms(transitions_started),
    });

    on_step("readBackVerify");
    let verify_started = Instant::now();
    let readback = host
        .clips_read(&ClipsReadRequest {
            request_id: "restore-verify".to_string(),
            batch_index: 0,
            sequence_id: request.sequence_id.clone(),
            sequence_name: request.sequence_name.clone(),
            tracks,
        })
        .await?;
    phases.push(PhaseTiming {
        phase: "readBackVerify".to_string(),
        elapsed_ms: elapsed_ms(verify_started),
    });

    let verification = verify_clips(
        &restore_compare_clips(&prepare.clips),
        &restore_compare_clips(&readback.clips),
    );
    let markers_match =
        canonical_markers(prepare.markers.clone()) == canonical_markers(readback.markers.clone());
    let actual_transitions = if !readback.transitions.is_empty() {
        readback.transitions.clone()
    } else {
        transitions_report
            .as_ref()
            .map(|report| report.transitions.clone())
            .unwrap_or_default()
    };
    let transitions_match = canonical_transitions(prepare.transitions.clone())
        == canonical_transitions(actual_transitions.clone());
    let passed = verification.passed && markers_match && transitions_match;
    phases.push(PhaseTiming {
        phase: "report".to_string(),
        elapsed_ms: elapsed_ms(started),
    });

    Ok(RestoreReport {
        status: if passed {
            "completed".to_string()
        } else {
            "failed".to_string()
        },
        error_code: if passed {
            None
        } else {
            Some("restore_verification_failed".to_string())
        },
        error_message: if passed {
            None
        } else {
            Some(format!(
                "restore read-back did not match the backup ({} clip differences; markers {}; transitions {})",
                verification.difference_count,
                if markers_match { "match" } else { "differ" },
                if transitions_match { "match" } else { "differ" }
            ))
        },
        sequence_id: request.sequence_id.clone(),
        sequence_name: request.sequence_name.clone(),
        backup_name: request.backup_name.clone(),
        cleared: prepare.counts.cleared,
        cloned: batch_report.counts.cloned,
        expected_clips: prepare.clips.len(),
        verification,
        markers_match,
        transitions_match,
        transitions_expected: prepare.transitions.len(),
        transitions_observed: actual_transitions.len(),
        batch_report,
        transitions_report,
        markers_report,
        phases,
        elapsed_ms: elapsed_ms(started),
    })
}
