//! Tests for the pre-cut memory projection helper.

use super::*;

#[test]
fn memory_warning_uses_sixty_percent_of_host_ram() {
    let sample = core_host::MemorySample {
        total_mb: 16_384.0,
        available_mb: 8_192.0,
        premiere_rss_mb: Some(8_192.0),
    };
    let below = memory_check_for(3_200, &sample);
    assert!(!below.warning_needed);
    assert_eq!(
        below.projected_growth_mb,
        3_200.0 * core_host::MB_PER_CUT_MEASURED
    );
    assert_eq!(below.total_mb, 16_384.0);
    assert_eq!(below.premiere_rss_mb, Some(8_192.0));

    let above = memory_check_for(3_300, &sample);
    assert!(above.warning_needed);
    assert_eq!(
        above.projected_growth_mb,
        3_300.0 * core_host::MB_PER_CUT_MEASURED
    );
}

#[test]
fn memory_warning_without_premiere_rss_projects_from_zero() {
    let sample = core_host::MemorySample {
        total_mb: 16_384.0,
        available_mb: 8_000.0,
        premiere_rss_mb: None,
    };
    assert!(!memory_check_for(100, &sample).warning_needed);
    assert!(memory_check_for(20_000, &sample).warning_needed);
}

#[test]
fn pending_journal_blocks_only_its_own_sequence() {
    let mut record = RunRecord {
        id: "journal-1".to_string(),
        kind: "silence".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        sequence_id: "seq-1".to_string(),
        backup_id: "backup-1".to_string(),
        backup_sequence_id: "backup-seq-1".to_string(),
        sequence_bin_path: Some("root".to_string()),
        restore_baseline: None,
        backup_name: "backup-1".to_string(),
        at: "2026-12-20T00:00:00Z".to_string(),
        saved_ms: None,
        restore_available: true,
        original_locks: Vec::new(),
        original_muted: Vec::new(),
        restore_step: None,
    };
    assert!(pending_blocks_sequence(Some(&record), "seq-1"));
    assert!(!pending_blocks_sequence(Some(&record), "seq-2"));
    assert!(!pending_blocks_sequence(None, "seq-1"));
    record.sequence_id.clear();
    assert!(!pending_blocks_sequence(Some(&record), "seq-1"));
}

#[test]
fn dialog_waiting_error_names_the_modal_dialog_condition() {
    let error = dialog_waiting_error();
    assert_eq!(error.code, "host_timeout");
    assert_eq!(
        error.message,
        "Premiere is showing a dialog - close it and try again"
    );
}

#[test]
fn restore_outcome_carries_old_and_new_sequence_ids() {
    let outcome = RestoreOutcome {
        rebuilt_graphics: 0,
        previous_sequence_id: "seq-old".to_string(),
        sequence_id: "seq-backup".to_string(),
        sequence_name: "Episode".to_string(),
    };
    let value = serde_json::to_value(&outcome).expect("outcome json");
    assert_eq!(value["previousSequenceId"], "seq-old");
    assert_eq!(value["sequenceId"], "seq-backup");
    assert_eq!(value["sequenceName"], "Episode");
}

#[test]
fn host_connection_serializes_connected_bridge_components() {
    let connection = HostConnection {
        connected: true,
        host: Some(core_host::DetectedHost {
            id: "premiere".to_string(),
            name: "Adobe Premiere Pro".to_string(),
            version: "26.5.2".to_string(),
            status: core_host::HostStatus::Ready,
            note: String::new(),
        }),
        capabilities: None,
        components: vec![
            core_host::BridgeComponent::Cep,
            core_host::BridgeComponent::Uxp,
        ],
    };
    let value = serde_json::to_value(&connection).expect("host connection json");
    assert_eq!(value["connected"], true);
    assert_eq!(value["components"][0], "cep");
    assert_eq!(value["components"][1], "uxp");
    let decoded: HostConnection = serde_json::from_value(value).expect("round trip");
    assert_eq!(decoded, connection);
}
