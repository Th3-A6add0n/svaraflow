//! Host discovery and typed bridge commands.
//!
//! The app owns the bridge server. Host discovery is read-only and uses the
//! tested-version table embedded at build time. Typed host calls go through
//! [`core_host::RemoteHost`], the generic [`core_host::HostAdapter`].

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;

use core_host::HostInstaller;

use crate::commands::{AppError, AppState};

/// Connection state shown in the title bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostConnection {
    /// True while an authenticated host bridge is connected.
    pub connected: bool,
    /// Detected host when connected.
    pub host: Option<core_host::DetectedHost>,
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

fn bridge_error(error: core_host::Error) -> AppError {
    let code = match &error {
        core_host::Error::NotConnected => "host_disconnected",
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
        let setup_missing = if host.id == "premiere" {
            !state.installer.premiere_installed()
        } else {
            !state.installer.resolve_scripting_checked()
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

/// Install the Premiere bridge for the current user (mock until T7).
#[tauri::command]
pub fn install_premiere_bridge(state: State<'_, AppState>) -> Result<(), AppError> {
    state
        .installer
        .install_premiere_bridge()
        .map_err(bridge_error)
}

/// Check Resolve external scripting (mock until T7).
#[tauri::command]
pub fn check_resolve_scripting(state: State<'_, AppState>) -> Result<bool, AppError> {
    state
        .installer
        .check_resolve_scripting()
        .map_err(bridge_error)
}

/// Current bridge connection state.
#[tauri::command]
pub async fn host_connection(state: State<'_, AppState>) -> Result<HostConnection, AppError> {
    let Some(server) = state.bridge.clone() else {
        return Ok(HostConnection {
            connected: false,
            host: None,
        });
    };
    let identity = server.connected_host().await;
    let Some(identity) = identity else {
        return Ok(HostConnection {
            connected: false,
            host: None,
        });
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
    })
}

/// Metadata of the active sequence.
#[tauri::command]
pub async fn sequence_get(state: State<'_, AppState>) -> Result<core_host::SequenceInfo, AppError> {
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
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::audio_map(&host, &track_ids)
        .await
        .map_err(bridge_error)
}

/// Create a backup of the active sequence.
#[tauri::command]
pub async fn backup_create(state: State<'_, AppState>) -> Result<core_host::BackupInfo, AppError> {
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
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::cut_apply(&host, &backup_id, &ranges)
        .await
        .map_err(bridge_error)
}

/// Restore a backup by id.
#[tauri::command]
pub async fn restore_backup(state: State<'_, AppState>, backup_id: String) -> Result<(), AppError> {
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::restore(&host, &backup_id)
        .await
        .map_err(bridge_error)
}

/// Build the nested caption sequence.
#[tauri::command]
pub async fn captions_apply(
    state: State<'_, AppState>,
    plan: core_host::CaptionPlan,
) -> Result<core_host::ApplyReport, AppError> {
    let host = core_host::RemoteHost::new(server(&state)?);
    core_host::HostAdapter::captions_apply(&host, &plan)
        .await
        .map_err(bridge_error)
}
