//! Host discovery and typed bridge commands.
//!
//! The app owns the bridge server. Host discovery is read-only and uses the
//! tested-version table embedded at build time. Typed host calls go through
//! [`core_host::RemoteHost`], the generic [`core_host::HostAdapter`].

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

use crate::commands::{AppError, AppState};
use crate::demo::{DemoHost, RunRecord};

/// Connection state shown in the title bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostConnection {
    /// True while an authenticated host bridge is connected.
    pub connected: bool,
    /// Detected host when connected.
    pub host: Option<core_host::DetectedHost>,
    /// Host capabilities reported at `hello` (QE and host render).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<core_host::HostCapabilities>,
    /// Connected bridge components (`cep`, `uxp`); empty for the demo host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<core_host::BridgeComponent>,
}

fn hosts_config() -> core_host::HostsConfig {
    core_host::HostsConfig::from_json(include_str!("../../../assets/hosts.json"))
        .expect("assets/hosts.json is validated by the contract tests")
}

fn host_id_for_name(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("premiere") {
        Some("premiere")
    } else if lower.contains("resolve") {
        Some("resolve")
    } else {
        None
    }
}

fn server(state: &State<'_, AppState>) -> Result<Arc<core_host::BridgeServer>, AppError> {
    state
        .bridge
        .clone()
        .ok_or_else(|| AppError::new("bridge_unavailable", "the bridge server did not start"))
}

/// How long a modal-dialog preflight may take before the app reports it.
///
/// A modal dialog blocks ExtendScript/QE calls in Premiere. Probing the host
/// briefly before any backup or cut keeps a blocked call from starting a run
/// or hanging the UI for the 60 s bridge request deadline.
const HOST_DIALOG_PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(4);

fn dialog_waiting_error() -> AppError {
    AppError::new(
        "host_timeout",
        "Premiere is showing a dialog - close it and try again",
    )
}

async fn preflight_host_dialog(server: &core_host::BridgeServer) -> Result<(), AppError> {
    match server
        .call_with_timeout::<serde_json::Value>(
            core_host::SEQUENCE_GET,
            serde_json::json!({}),
            HOST_DIALOG_PREFLIGHT_TIMEOUT,
        )
        .await
    {
        Ok(_) => Ok(()),
        Err(core_host::Error::Timeout) => Err(dialog_waiting_error()),
        Err(error) => Err(bridge_error(error)),
    }
}

/// The demo host answers only while no real bridge client is connected.
async fn demo_for(state: &State<'_, AppState>) -> Option<Arc<DemoHost>> {
    if let Some(server) = &state.bridge {
        if server.connected_host().await.is_some() {
            return None;
        }
    }
    state.demo.clone()
}

fn bridge_error(error: core_host::Error) -> AppError {
    let code = match &error {
        core_host::Error::NotConnected | core_host::Error::Closed => "host_disconnected",
        core_host::Error::Timeout => "host_timeout",
        core_host::Error::Unauthorized => "host_unauthorized",
        core_host::Error::Busy => "host_busy",
        core_host::Error::Host { code, .. } => code.as_str(),
        _ => "bridge_failed",
    };
    AppError::new(code, error.to_string())
}

/// Detect installed hosts and their readiness.
#[tauri::command]
pub fn detect_hosts(state: State<'_, AppState>) -> Result<Vec<core_host::DetectedHost>, AppError> {
    let mut hosts = core_host::detect_hosts(&hosts_config()).map_err(bridge_error)?;
    for host in &mut hosts {
        let Some(installer) = state.installer.as_ref() else {
            continue;
        };
        let setup_missing = if host.id == "premiere" {
            !installer.premiere_bridge_installed()
        } else {
            !installer.resolve_scripting_checked()
        };
        if setup_missing {
            host.status = core_host::HostStatus::NeedsSetup;
        }
    }
    Ok(hosts)
}

/// Setup instructions from the host table.
#[tauri::command]
pub fn host_setup_info() -> core_host::SetupInfo {
    hosts_config().setup_info()
}

/// Install the Premiere bridge for the current user (mock in development).
#[tauri::command]
pub fn install_premiere_bridge(state: State<'_, AppState>) -> Result<(), AppError> {
    let installer = state.installer.as_ref().ok_or_else(|| {
        AppError::new(
            "host_setup_unavailable",
            "the host installer is not available in this build",
        )
    })?;
    installer.install_premiere_bridge().map_err(bridge_error)
}

/// Remove the Premiere bridge extension for the current user without touching
/// registry flags.
#[tauri::command]
pub fn uninstall_premiere_bridge(state: State<'_, AppState>) -> Result<(), AppError> {
    let installer = state.installer.as_ref().ok_or_else(|| {
        AppError::new(
            "host_setup_unavailable",
            "the host installer is not available in this build",
        )
    })?;
    installer.uninstall_premiere_bridge().map_err(bridge_error)
}

/// Check Resolve external scripting (mock in development).
#[tauri::command]
pub fn check_resolve_scripting(state: State<'_, AppState>) -> Result<bool, AppError> {
    let installer = state.installer.as_ref().ok_or_else(|| {
        AppError::new(
            "host_setup_unavailable",
            "the host installer is not available in this build",
        )
    })?;
    installer.check_resolve_scripting().map_err(bridge_error)
}

/// Current bridge connection state.
#[tauri::command]
pub async fn host_connection(state: State<'_, AppState>) -> Result<HostConnection, AppError> {
    let identity = match &state.bridge {
        Some(server) => server.connected_host().await,
        None => None,
    };
    let Some(identity) = identity else {
        if let Some(demo) = state.demo.clone() {
            return Ok(HostConnection {
                connected: true,
                host: Some(demo.connection()),
                capabilities: None,
                components: Vec::new(),
            });
        }
        return Ok(HostConnection {
            connected: false,
            host: None,
            capabilities: None,
            components: Vec::new(),
        });
    };
    let (capabilities, components) = match &state.bridge {
        Some(server) => (
            server.connected_capabilities().await,
            server.connected_components().await,
        ),
        None => (None, Vec::new()),
    };
    let config = hosts_config();
    let id = host_id_for_name(&identity.host).unwrap_or("premiere");
    let rule = config.rule(id);
    let status = config
        .status_for(id, &identity.host_version)
        .unwrap_or(core_host::HostStatus::Unsupported);
    Ok(HostConnection {
        connected: true,
        host: Some(core_host::DetectedHost {
            id: id.to_string(),
            name: rule
                .map(|rule| rule.name.clone())
                .unwrap_or_else(|| identity.host.clone()),
            version: identity.host_version,
            status,
            note: rule.map(|rule| rule.note.clone()).unwrap_or_default(),
        }),
        capabilities,
        components,
    })
}

/// Metadata of the active sequence.
#[tauri::command]
pub async fn sequence_get(state: State<'_, AppState>) -> Result<core_host::SequenceInfo, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.sequence());
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::sequence_get(&host)
        .await
        .map_err(bridge_error)
}

/// Ranges and tracks for the chosen scope.
#[tauri::command]
pub async fn scope_get(
    state: State<'_, AppState>,
    mode: core_host::ScopeMode,
) -> Result<core_host::ScopeSelection, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.scope(mode));
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::scope_get(&host, mode)
        .await
        .map_err(bridge_error)
}

/// Source clips for the selected tracks.
#[tauri::command]
pub async fn audio_map(
    state: State<'_, AppState>,
    track_ids: Vec<String>,
) -> Result<core_host::AudioMap, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.audio_map(&track_ids));
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::audio_map(&host, &track_ids)
        .await
        .map_err(bridge_error)
}

/// Create a backup of the active sequence.
#[tauri::command]
pub async fn backup_create(state: State<'_, AppState>) -> Result<core_host::BackupInfo, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.backup_create());
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::backup_create(&host)
        .await
        .map_err(bridge_error)
}

/// Remove ranges in place.
#[tauri::command]
pub async fn cut_apply(
    state: State<'_, AppState>,
    backup_id: String,
    ranges: Vec<core_host::Range>,
) -> Result<core_host::ApplyReport, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.cut_apply(&backup_id, &ranges));
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::cut_apply(&host, &backup_id, &ranges)
        .await
        .map_err(bridge_error)
}

/// Restore the original host track locks recorded before a run's temporary locks.
async fn restore_record_locks(state: &AppState, record: &RunRecord) -> Result<(), AppError> {
    if record.original_locks.is_empty() {
        return Ok(());
    }
    let bridge = state
        .bridge
        .clone()
        .ok_or_else(|| AppError::new("host_disconnected", "the bridge server did not start"))?;
    if bridge.connected_host().await.is_none() {
        return Err(AppError::new(
            "host_disconnected",
            "the host bridge is not connected",
        ));
    }
    let host = core_host::RemoteHost::new(bridge);
    let request_for = |sequence_id: &str| core_host::LocksRestoreRequest {
        request_id: format!("restore-locks-{}", record.backup_id),
        sequence_id: sequence_id.to_string(),
        sequence_name: record.sequence_name.clone(),
        tracks: record.original_locks.clone(),
    };
    let response =
        match core_host::HostAdapter::locks_restore(&host, &request_for(&record.sequence_id)).await
        {
            Ok(response) => response,
            Err(core_host::Error::Host { code, .. })
                if code == "sequence_missing"
                    && !record.backup_sequence_id.is_empty()
                    && record.backup_sequence_id != record.sequence_id =>
            {
                // A crash after the route B swap moved the sequence to the backup
                // id; the journal still carries the old id and the backup id.
                core_host::HostAdapter::locks_restore(
                    &host,
                    &request_for(&record.backup_sequence_id),
                )
                .await
                .map_err(bridge_error)?
            }
            Err(error) => return Err(bridge_error(error)),
        };
    if !core_host::lock_states_match(&record.original_locks, &response.tracks) {
        return Err(AppError::new(
            "lock_restore_failed",
            "host track lock state did not match the original state",
        ));
    }
    Ok(())
}

/// Restore the original host track output (mute) states recorded before the
/// stable cut disabled all outputs.
async fn restore_record_outputs(state: &AppState, record: &RunRecord) -> Result<(), AppError> {
    if record.original_muted.is_empty() {
        return Ok(());
    }
    let bridge = state
        .bridge
        .clone()
        .ok_or_else(|| AppError::new("host_disconnected", "the bridge server did not start"))?;
    if bridge.connected_host().await.is_none() {
        return Err(AppError::new(
            "host_disconnected",
            "the host bridge is not connected",
        ));
    }
    let host = core_host::RemoteHost::new(bridge);
    let request_for = |sequence_id: &str| core_host::OutputsRestoreRequest {
        request_id: format!("restore-outputs-{}", record.backup_id),
        sequence_id: sequence_id.to_string(),
        sequence_name: record.sequence_name.clone(),
        tracks: record.original_muted.clone(),
    };
    let response =
        match core_host::HostAdapter::outputs_restore(&host, &request_for(&record.sequence_id))
            .await
        {
            Ok(response) => response,
            Err(core_host::Error::Host { code, .. })
                if code == "sequence_missing"
                    && !record.backup_sequence_id.is_empty()
                    && record.backup_sequence_id != record.sequence_id =>
            {
                core_host::HostAdapter::outputs_restore(
                    &host,
                    &request_for(&record.backup_sequence_id),
                )
                .await
                .map_err(bridge_error)?
            }
            Err(error) => return Err(bridge_error(error)),
        };
    if !core_host::mute_states_match(&record.original_muted, &response.tracks) {
        return Err(AppError::new(
            "output_restore_failed",
            "host track output state did not match the original state",
        ));
    }
    Ok(())
}

/// Restore both the journaled original track locks and output states.
async fn restore_record_host_state(state: &AppState, record: &RunRecord) -> Result<(), AppError> {
    restore_record_locks(state, record).await?;
    restore_record_outputs(state, record).await
}

/// What a successful restore changed or rebuilt; returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    /// Native graphics that could not be kept and were rebuilt from a template.
    pub rebuilt_graphics: u64,
    /// Old working sequence id before the swap.
    #[serde(default)]
    pub previous_sequence_id: String,
    /// Restored working sequence id (the backup sequence id).
    #[serde(default)]
    pub sequence_id: String,
    /// Restored sequence name.
    #[serde(default)]
    pub sequence_name: String,
}

/// Restore a backup by id through the product restore path.
#[tauri::command]
pub async fn restore_backup(
    state: State<'_, AppState>,
    backup_id: String,
) -> Result<RestoreOutcome, AppError> {
    if let Some(demo) = demo_for(&state).await {
        demo.restore(&backup_id);
        return Ok(RestoreOutcome {
            rebuilt_graphics: 0,
            previous_sequence_id: "demo-sequence".to_string(),
            sequence_id: "demo-sequence".to_string(),
            sequence_name: "Demo sequence".to_string(),
        });
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    let record = state.runs.find(&backup_id);
    if let Some(record) = record.as_ref() {
        restore_record_host_state(&state, record).await?;
    }
    let (sequence_id, sequence_name, backup_sequence_id, sequence_bin_path, restore_baseline) =
        match record {
            Some(record) => {
                let backup_sequence_id = if record.backup_sequence_id.is_empty() {
                    None
                } else {
                    Some(record.backup_sequence_id.clone())
                };
                (
                    record.sequence_id,
                    record.sequence_name,
                    backup_sequence_id,
                    record.sequence_bin_path,
                    record.restore_baseline,
                )
            }
            None => {
                let sequence = core_host::HostAdapter::sequence_get(&host)
                    .await
                    .map_err(bridge_error)?;
                (sequence.id, sequence.name, None, None, None)
            }
        };
    let report = core_host::execute_restore_with_progress(
        &host,
        &core_host::RestoreRequest {
            sequence_id,
            sequence_name,
            backup_name: backup_id.clone(),
            backup_sequence_id,
            sequence_bin_path,
            restore_baseline,
        },
        |step| state.runs.mark_restore_step(&backup_id, step),
    )
    .await
    .map_err(bridge_error)?;
    if report.status != "completed" {
        return Err(AppError::new(
            report
                .error_code
                .clone()
                .unwrap_or_else(|| "restore_failed".to_string()),
            report
                .error_message
                .clone()
                .unwrap_or_else(|| "restore did not verify".to_string()),
        ));
    }
    let previous_sequence_id = report.previous_sequence_id.clone();
    let new_sequence_id = report.sequence_id.clone();
    state
        .runs
        .migrate_sequence_id(&previous_sequence_id, &new_sequence_id)?;
    state
        .transcripts
        .migrate_sequence_id(&previous_sequence_id, &new_sequence_id)?;
    let outcome = RestoreOutcome {
        rebuilt_graphics: report.batch_report.counts.rebuilt_graphics,
        previous_sequence_id,
        sequence_id: new_sequence_id,
        sequence_name: report.sequence_name.clone(),
    };
    state.runs.mark_restored(&backup_id);
    Ok(outcome)
}

/// Build the nested caption sequence.
#[tauri::command]
pub async fn captions_apply(
    state: State<'_, AppState>,
    plan: core_host::CaptionPlan,
) -> Result<core_host::ApplyReport, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.captions_apply(&plan));
    }
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::captions_apply(&host, &plan)
        .await
        .map_err(bridge_error)
}

/// Silence run request from the UI (work folder and job id are added by the shell).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceRunRequest {
    /// Scope to analyse and cut.
    pub scope: core_host::ScopeMode,
    /// Per-track mode choices.
    #[serde(default)]
    pub track_modes: Vec<core_host::TrackModeChoice>,
    /// Silence analysis settings.
    pub settings: core_audio::SilenceSettings,
    /// Maximum removal ranges per batch (0 uses the default).
    #[serde(default)]
    pub batch_range_limit: u32,
}

/// Pre-cut memory projection for the warning dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCheck {
    /// True when projected Premiere RSS passes 60% of PC RAM.
    pub warning_needed: bool,
    /// Premiere RSS in MB, when Premiere is running.
    pub premiere_rss_mb: Option<f64>,
    /// Projected growth from this run in MB.
    pub projected_growth_mb: f64,
    /// Machine RAM in MB.
    pub total_mb: f64,
    /// Available machine RAM in MB.
    pub available_mb: f64,
}

#[derive(Clone, Default)]
struct RunSequenceState {
    id: String,
    name: String,
    original_locks: Vec<core_host::TrackLockState>,
    original_muted: Vec<core_host::TrackMuteState>,
    sequence_bin_path: Option<String>,
    restore_baseline: Option<core_host::RestoreBaseline>,
}

struct AppRunCallbacks {
    app: tauri::AppHandle,
    job_id: String,
    sequence: Arc<std::sync::Mutex<RunSequenceState>>,
}

#[async_trait]
impl core_host::RunCallbacks for AppRunCallbacks {
    async fn on_sequence(&self, sequence: &core_host::SequenceInfo) {
        if let Ok(mut guard) = self.sequence.lock() {
            *guard = RunSequenceState {
                id: sequence.id.clone(),
                name: sequence.name.clone(),
                original_locks: sequence.lock_states(),
                original_muted: sequence.mute_states(),
                sequence_bin_path: None,
                restore_baseline: None,
            };
        }
    }

    async fn on_progress(&self, progress: core_host::RunProgress) {
        if let Some(backup_id) = progress.backup_id.as_ref() {
            let snapshot = {
                let mut guard = match self.sequence.lock() {
                    Ok(guard) => guard,
                    Err(_) => return,
                };
                if progress.sequence_bin_path.is_some() {
                    guard.sequence_bin_path = progress.sequence_bin_path.clone();
                }
                if progress.restore_baseline.is_some() {
                    guard.restore_baseline = progress.restore_baseline.clone();
                }
                guard.clone()
            };
            let state = self.app.state::<AppState>();
            state.runs.write_journal(RunRecord {
                id: format!("journal-{}", self.job_id),
                kind: "silence".to_string(),
                sequence_name: snapshot.name,
                sequence_id: snapshot.id,
                backup_id: backup_id.clone(),
                backup_sequence_id: progress.backup_sequence_id.clone().unwrap_or_default(),
                sequence_bin_path: snapshot.sequence_bin_path,
                restore_baseline: snapshot.restore_baseline,
                backup_name: backup_id.clone(),
                at: crate::demo::iso8601_now(),
                saved_ms: None,
                restore_available: true,
                original_locks: snapshot.original_locks,
                original_muted: snapshot.original_muted,
                restore_step: None,
            });
        }
        let _ = self.app.emit(
            "silence-progress",
            serde_json::json!({
                "jobId": self.job_id,
                "stage": progress.stage,
                "percent": progress.percent,
                "message": progress.message,
                "batchIndex": progress.batch_index,
                "backupId": progress.backup_id,
            }),
        );
    }

    async fn on_low_memory(&self, prompt: core_host::MemoryPrompt) -> core_host::MemoryChoice {
        let (sender, receiver) = std::sync::mpsc::channel();
        {
            let state = self.app.state::<AppState>();
            if let Ok(mut prompts) = state.run_prompts.lock() {
                prompts.insert(self.job_id.clone(), sender);
            };
        }
        let _ = self.app.emit(
            "silence-prompt",
            serde_json::json!({
                "jobId": self.job_id,
                "prompt": prompt,
            }),
        );
        let choice = tauri::async_runtime::spawn_blocking(move || {
            receiver
                .recv_timeout(std::time::Duration::from_secs(600))
                .unwrap_or(core_host::MemoryChoice::StopAndRestore)
        })
        .await
        .unwrap_or(core_host::MemoryChoice::StopAndRestore);
        {
            let state = self.app.state::<AppState>();
            if let Ok(mut prompts) = state.run_prompts.lock() {
                prompts.remove(&self.job_id);
            };
        }
        choice
    }
}

/// Count other sequences that nest the active sequence (2 s capped scan).
#[tauri::command]
pub async fn sequence_usage(
    state: State<'_, AppState>,
    sequence_id: String,
    sequence_name: String,
) -> Result<core_host::SequenceUsageResponse, AppError> {
    if demo_for(&state).await.is_some() {
        return Ok(core_host::SequenceUsageResponse {
            request_id: "usage".to_string(),
            containing_count: 0,
            scanned_count: 0,
            capped: false,
            elapsed_ms: 0,
        });
    }
    let bridge_server = server(&state)?;
    preflight_host_dialog(&bridge_server).await?;
    let host = core_host::RemoteHost::new(bridge_server);
    core_host::HostAdapter::sequence_usage(
        &host,
        &core_host::SequenceUsageRequest {
            request_id: "usage".to_string(),
            sequence_id,
            sequence_name,
        },
    )
    .await
    .map_err(bridge_error)
}

fn pending_blocks_sequence(pending: Option<&RunRecord>, sequence_id: &str) -> bool {
    pending
        .is_some_and(|record| !record.sequence_id.is_empty() && record.sequence_id == sequence_id)
}

fn memory_check_for(cuts: usize, sample: &core_host::MemorySample) -> MemoryCheck {
    let projected = core_host::projected_growth_mb(cuts, core_host::MB_PER_CUT_MEASURED);
    MemoryCheck {
        warning_needed: core_host::warning_needed(sample, projected),
        premiere_rss_mb: sample.premiere_rss_mb,
        projected_growth_mb: projected,
        total_mb: sample.total_mb,
        available_mb: sample.available_mb,
    }
}

/// Projected RSS warning check before Cut.
#[tauri::command]
pub fn silence_memory_check(cuts: usize) -> MemoryCheck {
    use core_host::MemorySampler;
    let sampler = core_host::SysInfoSampler::new();
    let sample = sampler.sample();
    memory_check_for(cuts, &sample)
}

/// Run the Silences flow on the connected host through `core-host` orchestration.
#[tauri::command]
pub async fn silence_run(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    job_id: String,
    request: SilenceRunRequest,
) -> Result<core_host::RunReport, AppError> {
    if let Some(demo) = demo_for(&state).await {
        let sequence = demo.sequence();
        let backup = demo.backup_create();
        demo.cut_apply(&backup.backup_id, &[]);
        return Ok(core_host::RunReport {
            run_id: format!("demo-run-{job_id}"),
            status: core_host::RunStatus::Completed,
            error_code: None,
            error_message: None,
            sequence_id: sequence.id,
            sequence_name: sequence.name,
            backup_id: Some(backup.backup_id.clone()),
            backup_sequence_name: Some(backup.sequence_name),
            backup_sequence_id: backup.backup_sequence_id.clone(),
            sequence_bin_path: backup.sequence_bin_path.clone(),
            restore_baseline: None,
            restore_offered: false,
            ranges: Vec::new(),
            saved_ms: 0,
            detected_db: 0.0,
            threshold_fallback: false,
            decode_source: "decode".to_string(),
            cut_path: core_host::CutPath::Fallback,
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
            phases: vec![core_host::PhaseTiming {
                phase: "report".to_string(),
                elapsed_ms: 0,
            }],
            memory_samples: Vec::new(),
            memory_prompts: 0,
            mb_per_cut: core_host::MB_PER_CUT_MEASURED,
            mb_per_cut_source: "measured-m5".to_string(),
            wall_ms: 0,
        });
    }
    let bridge_server = server(&state)?;
    preflight_host_dialog(&bridge_server).await?;
    let host = core_host::RemoteHost::new(bridge_server);
    if let Some(pending) = state.runs.pending() {
        let active = core_host::HostAdapter::sequence_get(&host)
            .await
            .map_err(bridge_error)?;
        if pending_blocks_sequence(Some(&pending), &active.id) {
            return Err(AppError::new(
                "restore_required",
                "an unfinished cut was recorded for this sequence; restore its backup before starting another run",
            ));
        }
    }
    let cancel = core_host::CancelToken::new();
    if let Ok(mut jobs) = state.run_jobs.lock() {
        jobs.insert(job_id.clone(), cancel.clone());
    }
    let sequence_state = Arc::new(std::sync::Mutex::new(RunSequenceState::default()));
    let callbacks = Arc::new(AppRunCallbacks {
        app,
        job_id: job_id.clone(),
        sequence: sequence_state.clone(),
    });
    let runtime = core_host::RunRuntime {
        cancel,
        callbacks,
        sampler: Arc::new(core_host::SysInfoSampler::new()),
        mb_per_cut: core_host::MB_PER_CUT_MEASURED,
        mb_per_cut_source: "measured-m5".to_string(),
        uxp_retry_delay_ms: 5_000,
        uxp_dev: false,
    };
    let vad_model_path = crate::models::vad_model_path(&state.models.models_dir);
    let run_request = core_host::RunRequest {
        scope: request.scope,
        track_modes: request.track_modes,
        settings: request.settings,
        batch_range_limit: request.batch_range_limit,
        work_dir: state.run_work_dir.clone(),
        vad_model_path,
        disable_output_tracks: None,
    };
    let outcome = core_host::execute_silence_run(&host, &run_request, &runtime).await;
    if let Ok(mut jobs) = state.run_jobs.lock() {
        jobs.remove(&job_id);
    }
    let sequence_snapshot = sequence_state
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let report = outcome.map_err(bridge_error)?;
    if let Some(backup_id) = &report.backup_id {
        let has_effect = report.batches_applied > 0
            || matches!(report.status, core_host::RunStatus::Completed)
            || report.restore_offered;
        if has_effect {
            state.runs.record(RunRecord {
                id: report.run_id.clone(),
                kind: "silence".to_string(),
                sequence_name: report.sequence_name.clone(),
                sequence_id: report.sequence_id.clone(),
                backup_id: backup_id.clone(),
                backup_sequence_id: report.backup_sequence_id.clone().unwrap_or_default(),
                sequence_bin_path: report.sequence_bin_path.clone(),
                restore_baseline: report.restore_baseline.clone(),
                backup_name: backup_id.clone(),
                at: crate::demo::iso8601_now(),
                saved_ms: Some(report.saved_ms),
                restore_available: matches!(
                    report.status,
                    core_host::RunStatus::Completed
                        | core_host::RunStatus::Cancelled
                        | core_host::RunStatus::Failed
                        | core_host::RunStatus::TimedOut
                        | core_host::RunStatus::MemoryStopped
                ) && (report.batches_applied > 0 || report.restore_offered),
                original_locks: sequence_snapshot.original_locks.clone(),
                original_muted: sequence_snapshot.original_muted.clone(),
                restore_step: None,
            });
        }
    }
    if matches!(report.status, core_host::RunStatus::Completed)
        || (report.batches_applied == 0 && !report.restore_offered)
    {
        state.runs.clear_journal();
    }
    Ok(report)
}

/// Request cancellation of an active silence run at the next batch boundary.
#[tauri::command]
pub fn cancel_silence_run(state: State<'_, AppState>, job_id: String) -> Result<(), AppError> {
    let jobs = state
        .run_jobs
        .lock()
        .map_err(|_| AppError::new("run_state", "run state is unavailable"))?;
    if let Some(token) = jobs.get(&job_id) {
        token.cancel();
    }
    Ok(())
}

/// Answer a low-memory prompt raised between cut batches.
#[tauri::command]
pub fn silence_memory_choice(
    state: State<'_, AppState>,
    job_id: String,
    choice: core_host::MemoryChoice,
) -> Result<(), AppError> {
    let prompts = state
        .run_prompts
        .lock()
        .map_err(|_| AppError::new("run_state", "run state is unavailable"))?;
    if let Some(sender) = prompts.get(&job_id) {
        let _ = sender.send(choice);
    }
    Ok(())
}

/// Pending crash-recovery journal entry, if a previous run did not finish.
#[tauri::command]
pub async fn pending_restore(state: State<'_, AppState>) -> Result<Option<RunRecord>, AppError> {
    if demo_for(&state).await.is_some() {
        return Ok(None);
    }
    let pending = state.runs.pending();
    if let Some(record) = pending.as_ref() {
        // Crash recovery: put the journaled original lock and output states
        // back as soon as the app asks for the journal. Restore/Dismiss also
        // retry it.
        let _ = restore_record_host_state(&state, record).await;
    }
    Ok(pending)
}

/// Dismiss the pending crash-recovery entry without restoring.
#[tauri::command]
pub async fn dismiss_pending_restore(state: State<'_, AppState>) -> Result<(), AppError> {
    if let Some(record) = state.runs.pending() {
        restore_record_host_state(&state, &record).await?;
    }
    state.runs.clear_journal();
    Ok(())
}

/// Run history: demo history while the demo host answers, persisted else.
#[tauri::command]
pub async fn run_history(state: State<'_, AppState>) -> Result<Vec<RunRecord>, AppError> {
    if let Some(demo) = demo_for(&state).await {
        return Ok(demo.run_history());
    }
    Ok(state.runs.history())
}

#[cfg(test)]
#[path = "../../../tests/app/host_tests.rs"]
mod tests;
