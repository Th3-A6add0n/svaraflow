//! Restore one sequence from its host backup through the CEP bridge.
//!
//! Route B (H-367): swap the working sequence for the backup sequence in
//! place, re-point every nested clip that referenced the old working project
//! item, preserve the working sequence's project-panel identity and sequence
//! properties, then delete the old sequence and save. The backup sequence is
//! never modified while the old sequence is being removed, so a kill at any
//! step leaves at least the original or the backup intact.

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::adapter::HostAdapter;
use crate::error::{Error, Result};
use crate::orchestrator::PhaseTiming;
use crate::planner::{track_order, verify_clips};
use crate::protocol::{
    BatchCounts, BatchReport, ClipInfo, ClipsReadRequest, MarkerInfo, RestoreBaseline,
    RestoreSwapBinCleanup, RestoreSwapIdentity, RestoreSwapRequest, RestoreSwapTimings,
    TransitionInfo,
};

/// Restore request from the app or the bench.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRequest {
    /// Old working sequence id.
    pub sequence_id: String,
    /// Working sequence name.
    pub sequence_name: String,
    /// Backup sequence name in `SvaraFlow/Backups`.
    pub backup_name: String,
    /// Host sequence id of the backup clone, when known. Recovery uses the id
    /// so a renamed backup can never be confused with another same-name
    /// sequence (P10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_id: Option<String>,
    /// Full bin path of the working sequence recorded before the cut
    /// (`root` or slash-separated bin names).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_bin_path: Option<String>,
    /// Pre-cut timeline baseline captured during the cut. When present the
    /// restore verifies against it instead of re-reading the backup sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_baseline: Option<RestoreBaseline>,
}

/// Host timings collected for one swap phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSwapPhaseTiming {
    /// Swap phase name.
    pub phase: String,
    /// Total host call time in milliseconds.
    pub elapsed_ms: u64,
    /// Per-step host timings reported by the host.
    pub timings: RestoreSwapTimings,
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
    /// Restored working sequence id (the backup sequence id).
    pub sequence_id: String,
    /// Old working sequence id before the swap.
    pub previous_sequence_id: String,
    /// Working sequence name.
    pub sequence_name: String,
    /// Backup sequence name.
    pub backup_name: String,
    /// Restored backup sequence id, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sequence_id: Option<String>,
    /// Working clips cleared (route B swaps the sequence; always 0).
    pub cleared: u64,
    /// Clips present after the swap.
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
    /// Restore batch report (counts keep the shared report shape).
    pub batch_report: BatchReport,
    /// Transition step report when the legacy path ran it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions_report: Option<BatchReport>,
    /// Marker step report when the legacy path ran it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers_report: Option<BatchReport>,
    /// Nested clips inspected across other sequences.
    #[serde(default)]
    pub references_checked: u64,
    /// Nested clips re-pointed to the restored sequence item.
    #[serde(default)]
    pub references_repointed: u64,
    /// Nested clips already pointing at the restored sequence item.
    #[serde(default)]
    pub references_already_pointing: u64,
    /// Nested clips that could not be re-pointed.
    #[serde(default)]
    pub unresolved_references: Vec<String>,
    /// True when the old working sequence was deleted in this run.
    #[serde(default)]
    pub old_deleted: bool,
    /// True when the project was saved after the swap.
    #[serde(default)]
    pub project_saved: bool,
    /// True when the restored sequence is open in the Timeline panel.
    #[serde(default)]
    pub timeline_open: bool,
    /// Active sequence id after the swap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_sequence_id: Option<String>,
    /// Playhead position restored on the new working sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_restored_seconds: Option<f64>,
    /// Identity preservation checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<RestoreSwapIdentity>,
    /// Empty backup-bin cleanup result.
    #[serde(default)]
    pub bin_cleanup: RestoreSwapBinCleanup,
    /// Per-phase host timing breakdown.
    #[serde(default)]
    pub swap_timings: Vec<RestoreSwapPhaseTiming>,
    /// Where the verification baseline came from: `cutTime` (captured before
    /// the cut) or `backupRead` (read from the backup during restore).
    #[serde(default)]
    pub baseline_source: String,
    /// Timed phases.
    pub phases: Vec<PhaseTiming>,
    /// Wall time in milliseconds.
    pub elapsed_ms: u64,
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn restore_compare_clips(clips: &[ClipInfo]) -> Vec<ClipInfo> {
    clips
        .iter()
        .cloned()
        .map(|mut clip| {
            // Native generator items (for example Graphic) can report no
            // project item from one read path while the backup read reports
            // the item's display name; the name is the clip's own display name.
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

fn swap_request(
    phase: &str,
    request: &RestoreRequest,
    backup_sequence_id: Option<String>,
    player_seconds: Option<f64>,
) -> RestoreSwapRequest {
    RestoreSwapRequest {
        request_id: "restore-swap".to_string(),
        phase: phase.to_string(),
        sequence_id: request.sequence_id.clone(),
        sequence_name: request.sequence_name.clone(),
        backup_name: request.backup_name.clone(),
        backup_sequence_id,
        sequence_bin_path: request.sequence_bin_path.clone(),
        player_seconds,
    }
}

fn record_swap_phase(
    phases: &mut Vec<PhaseTiming>,
    swap_timings: &mut Vec<RestoreSwapPhaseTiming>,
    phase: &str,
    elapsed_ms: u64,
    timings: RestoreSwapTimings,
) {
    phases.push(PhaseTiming {
        phase: phase.to_string(),
        elapsed_ms,
    });
    swap_timings.push(RestoreSwapPhaseTiming {
        phase: phase.to_string(),
        elapsed_ms,
        timings,
    });
}

fn identity_matches(identity: Option<&RestoreSwapIdentity>) -> bool {
    match identity {
        None => true,
        Some(row) if !row.compared => true,
        Some(row) => {
            row.bin_same
                && row.label_same
                && row.metadata_same
                && row.xmp_same
                && row.settings_same
                && row.in_out_same
                && row.work_area_same
                && row.caption_tracks_same
                && row.track_flags_same
                && row.player_same
        }
    }
}

async fn read_all_clips<H: HostAdapter + ?Sized>(
    host: &H,
    request_id: &str,
    sequence_id: &str,
    sequence_name: &str,
) -> Result<crate::protocol::ClipsReadResponse> {
    host.clips_read(&ClipsReadRequest {
        request_id: request_id.to_string(),
        batch_index: 0,
        sequence_id: sequence_id.to_string(),
        sequence_name: sequence_name.to_string(),
        tracks: Vec::new(),
    })
    .await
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
    let mut swap_timings = Vec::new();
    let old_sequence_id = request.sequence_id.clone();
    let mut backup_sequence_id = request
        .backup_sequence_id
        .clone()
        .filter(|value| !value.is_empty());

    // 1. Prepare: locate the old working and backup sequences by id, copy the
    //    working sequence's project-panel identity onto the backup, and check
    //    what was preserved. Nothing is renamed or deleted yet.
    on_step("restoreSwapPrepare");
    let phase_started = Instant::now();
    let prepare = host
        .restore_swap(&swap_request(
            "prepare",
            request,
            backup_sequence_id.clone(),
            None,
        ))
        .await?;
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapPrepare",
        elapsed_ms(phase_started),
        prepare.timings,
    );
    if !prepare.backup_sequence_id.is_empty() {
        backup_sequence_id = Some(prepare.backup_sequence_id.clone());
    }
    let resolved_backup_id = backup_sequence_id
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::Host {
            code: "backup_missing".to_string(),
            message: format!(
                "backup sequence {} has no host sequence id",
                request.backup_name
            ),
        })?;
    let old_player_seconds = prepare.old_player_seconds;

    // 2. Use the timeline baseline captured at cut time when the app carried
    //    it over; otherwise read the backup timeline before the swap. The
    //    backup is never edited, so either baseline is the expected state.
    on_step("restoreSwapBaselineRead");
    let phase_started = Instant::now();
    let (baseline, baseline_source) = match request.restore_baseline.clone() {
        Some(saved) => (saved, "cutTime".to_string()),
        None => {
            let read = read_all_clips(
                host,
                "restore-swap-baseline",
                &resolved_backup_id,
                &request.backup_name,
            )
            .await?;
            (
                RestoreBaseline {
                    clips: read.clips,
                    markers: read.markers,
                    transitions: read.transitions,
                },
                "backupRead".to_string(),
            )
        }
    };
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapBaselineRead",
        elapsed_ms(phase_started),
        RestoreSwapTimings::default(),
    );

    // 3. Rename the old working sequence out of the way, move the backup item
    //    into the working bin, and give the backup the working name.
    on_step("restoreSwapRename");
    let phase_started = Instant::now();
    let rename = host
        .restore_swap(&swap_request(
            "rename",
            request,
            Some(resolved_backup_id.clone()),
            None,
        ))
        .await?;
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapRename",
        elapsed_ms(phase_started),
        rename.timings,
    );
    let identity = rename.identity.clone();

    // 4. Re-point every nested clip in every other sequence that used the old
    //    working sequence project item.
    on_step("restoreSwapRepoint");
    let phase_started = Instant::now();
    let repoint = host
        .restore_swap(&swap_request(
            "repoint",
            request,
            Some(resolved_backup_id.clone()),
            None,
        ))
        .await?;
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapRepoint",
        elapsed_ms(phase_started),
        repoint.timings,
    );
    if !repoint.unresolved_references.is_empty() {
        return Err(Error::Host {
            code: "restore_reference_repoint_failed".to_string(),
            message: format!(
                "could not re-point all nested clips: {}",
                repoint.unresolved_references.join("; ")
            ),
        });
    }

    // 5. Activate the backup, delete the old working sequence and remove empty
    //    backup bins. From here on the backup alone is the intact timeline.
    on_step("restoreSwapDelete");
    let phase_started = Instant::now();
    let delete = host
        .restore_swap(&swap_request(
            "delete",
            request,
            Some(resolved_backup_id.clone()),
            None,
        ))
        .await?;
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapDelete",
        elapsed_ms(phase_started),
        delete.timings,
    );
    if !delete.unresolved_references.is_empty() {
        return Err(Error::Host {
            code: "restore_reference_repoint_failed".to_string(),
            message: format!(
                "could not re-point all nested clips before delete: {}",
                delete.unresolved_references.join("; ")
            ),
        });
    }

    // 6. Finalize: reopen the restored timeline, restore the playhead, verify
    //    nested references and save the project.
    on_step("restoreSwapFinalize");
    let phase_started = Instant::now();
    let finalize = host
        .restore_swap(&swap_request(
            "finalize",
            request,
            Some(resolved_backup_id.clone()),
            old_player_seconds,
        ))
        .await?;
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapFinalize",
        elapsed_ms(phase_started),
        finalize.timings,
    );
    let new_sequence_id = if finalize.backup_sequence_id.is_empty() {
        resolved_backup_id.clone()
    } else {
        finalize.backup_sequence_id.clone()
    };

    // 7. Read the restored timeline back and verify it against the backup.
    on_step("restoreSwapReadBack");
    let phase_started = Instant::now();
    let readback = read_all_clips(
        host,
        "restore-swap-readback",
        &new_sequence_id,
        &request.sequence_name,
    )
    .await?;
    record_swap_phase(
        &mut phases,
        &mut swap_timings,
        "restoreSwapReadBack",
        elapsed_ms(phase_started),
        RestoreSwapTimings::default(),
    );

    let verification = verify_clips(
        &restore_compare_clips(&baseline.clips),
        &restore_compare_clips(&readback.clips),
    );
    let markers_match =
        canonical_markers(baseline.markers.clone()) == canonical_markers(readback.markers.clone());
    let transitions_match = canonical_transitions(baseline.transitions.clone())
        == canonical_transitions(readback.transitions.clone());
    let unresolved: Vec<String> = if finalize.unresolved_references.is_empty() {
        delete.unresolved_references.clone()
    } else {
        finalize.unresolved_references.clone()
    };
    let identity_ok = identity_matches(identity.as_ref());
    let timeline_open = finalize.timeline_open
        && finalize
            .active_sequence_id
            .as_deref()
            .is_some_and(|active| active == new_sequence_id);
    phases.push(PhaseTiming {
        phase: "report".to_string(),
        elapsed_ms: elapsed_ms(started),
    });

    let cloned = readback.clips.len() as u64;
    let batch_report = BatchReport {
        request_id: "restore-swap".to_string(),
        batch_index: 0,
        applied: cloned,
        counts: BatchCounts {
            cloned,
            ..BatchCounts::default()
        },
        elapsed_ms: elapsed_ms(started),
        transitions: readback.transitions.clone(),
    };
    let mut bin_cleanup = delete.bin_cleanup.clone();
    bin_cleanup.backups_deleted |= finalize.bin_cleanup.backups_deleted;
    bin_cleanup.svara_deleted |= finalize.bin_cleanup.svara_deleted;
    bin_cleanup
        .errors
        .extend(finalize.bin_cleanup.errors.iter().cloned());
    let passed = verification.passed
        && markers_match
        && transitions_match
        && identity_ok
        && unresolved.is_empty()
        && timeline_open
        && finalize.project_saved
        && bin_cleanup.errors.is_empty();

    let failure_detail = if !passed {
        let mut parts = Vec::new();
        if !verification.passed {
            parts.push(format!(
                "{} clip differences",
                verification.difference_count
            ));
        }
        if !markers_match {
            parts.push("markers differ".to_string());
        }
        if !transitions_match {
            parts.push("transitions differ".to_string());
        }
        if !identity_ok {
            parts.push("sequence identity changed".to_string());
        }
        if !unresolved.is_empty() {
            parts.push(format!(
                "unresolved nested references: {}",
                unresolved.join("; ")
            ));
        }
        if !timeline_open {
            parts.push("restored timeline is not active".to_string());
        }
        if !finalize.project_saved {
            parts.push("project was not saved".to_string());
        }
        Some(format!(
            "restore read-back did not match the backup ({})",
            parts.join("; ")
        ))
    } else {
        None
    };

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
        error_message: failure_detail,
        sequence_id: new_sequence_id,
        previous_sequence_id: old_sequence_id,
        sequence_name: request.sequence_name.clone(),
        backup_name: request.backup_name.clone(),
        backup_sequence_id: Some(resolved_backup_id),
        cleared: 0,
        cloned,
        expected_clips: baseline.clips.len(),
        verification,
        markers_match,
        transitions_match,
        transitions_expected: baseline.transitions.len(),
        transitions_observed: readback.transitions.len(),
        batch_report,
        transitions_report: None,
        markers_report: None,
        references_checked: repoint.references_checked,
        references_repointed: repoint.references_repointed,
        references_already_pointing: repoint.references_already_pointing,
        unresolved_references: unresolved,
        old_deleted: delete.old_deleted || finalize.old_deleted,
        project_saved: finalize.project_saved,
        timeline_open,
        active_sequence_id: finalize.active_sequence_id.clone(),
        player_restored_seconds: finalize.player_restored_seconds,
        identity,
        bin_cleanup,
        swap_timings,
        baseline_source,
        phases,
        elapsed_ms: elapsed_ms(started),
    })
}
