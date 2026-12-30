//! Tests for persisted run history and the crash-recovery journal.

use super::*;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-runs-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn record(id: &str, backup_id: &str) -> RunRecord {
    RunRecord {
        id: id.to_string(),
        kind: "silence".to_string(),
        sequence_name: "Podcast episode 12".to_string(),
        sequence_id: "seq-1".to_string(),
        backup_id: backup_id.to_string(),
        backup_sequence_id: format!("{backup_id}-sequence"),
        sequence_bin_path: Some("Outer/Inner".to_string()),
        restore_baseline: None,
        backup_name: backup_id.to_string(),
        at: "2026-12-20T00:00:00Z".to_string(),
        saved_ms: Some(1200),
        restore_available: true,
        original_locks: Vec::new(),
        original_muted: Vec::new(),
        restore_step: None,
    }
}

#[test]
fn history_and_journal_persist_bin_path_and_restore_baseline() {
    let dir = temp_dir("bin-baseline");
    let store = RunStore::open(&dir);
    let mut entry = record("run-bin", "backup-bin");
    let baseline = core_host::RestoreBaseline {
        clips: vec![core_host::ClipInfo {
            track: core_host::TrackRef {
                kind: core_host::TrackKind::Video,
                index: 0,
            },
            name: "take.mov".to_string(),
            start: core_host::Tick(0),
            end: core_host::Tick(1_000),
            in_point: core_host::Tick(0),
            out_point: core_host::Tick(1_000),
            speed: "1".to_string(),
            enabled: true,
            project_item: Some("take.mov".to_string()),
        }],
        markers: vec![core_host::MarkerInfo {
            name: "start".to_string(),
            comments: String::new(),
            start: core_host::Tick(10),
        }],
        transitions: Vec::new(),
    };
    entry.restore_baseline = Some(baseline.clone());
    store.record(entry.clone());
    store.write_journal(entry);
    let reopened = RunStore::open(&dir);
    let history = reopened.history();
    assert_eq!(history[0].sequence_bin_path.as_deref(), Some("Outer/Inner"));
    assert_eq!(history[0].restore_baseline, Some(baseline.clone()));
    let pending = reopened.pending().expect("pending journal");
    assert_eq!(pending.sequence_bin_path.as_deref(), Some("Outer/Inner"));
    assert_eq!(pending.restore_baseline, Some(baseline));
}

#[test]
fn history_and_journal_persist_original_track_output_states() {
    let dir = temp_dir("outputs");
    let store = RunStore::open(&dir);
    let mut entry = record("run-outputs", "backup-outputs");
    entry.original_muted = vec![
        core_host::TrackMuteState {
            track: core_host::TrackRef {
                kind: core_host::TrackKind::Video,
                index: 0,
            },
            muted: true,
        },
        core_host::TrackMuteState {
            track: core_host::TrackRef {
                kind: core_host::TrackKind::Audio,
                index: 0,
            },
            muted: false,
        },
    ];
    store.record(entry.clone());
    store.write_journal(entry.clone());
    let reopened = RunStore::open(&dir);
    assert_eq!(reopened.history()[0].original_muted, entry.original_muted);
    let pending = reopened.pending().expect("pending journal");
    assert_eq!(pending.original_muted, entry.original_muted);
    let legacy: RunRecord = serde_json::from_value(serde_json::json!({
        "id": "legacy",
        "kind": "silence",
        "sequenceName": "Episode",
        "sequenceId": "seq-1",
        "backupId": "backup-1",
        "backupName": "backup-1",
        "at": "2026-12-20T00:00:00Z",
        "restoreAvailable": true
    }))
    .expect("legacy record without originalMuted");
    assert!(legacy.original_muted.is_empty());
}

#[test]
fn history_and_journal_persist_across_reopen() {
    let dir = temp_dir("persist");
    let store = RunStore::open(&dir);
    store.record(record("run-1", "backup-1"));
    store.record(record("run-2", "backup-2"));
    assert_eq!(store.history().len(), 2);
    assert_eq!(store.history()[0].id, "run-2");
    store.write_journal(record("journal-1", "backup-journal"));
    assert_eq!(
        store.pending().map(|entry| entry.backup_id),
        Some("backup-journal".to_string())
    );
    assert_eq!(
        store.find("backup-journal").map(|entry| entry.sequence_id),
        Some("seq-1".to_string())
    );

    let reopened = RunStore::open(&dir);
    assert_eq!(reopened.history().len(), 2);
    assert_eq!(reopened.history()[1].backup_id, "backup-1");
    assert_eq!(
        reopened.pending().map(|entry| entry.backup_id),
        Some("backup-journal".to_string())
    );
}

#[test]
fn restore_marks_history_and_clears_the_matching_journal() {
    let dir = temp_dir("restore");
    let store = RunStore::open(&dir);
    store.record(record("run-1", "backup-1"));
    store.record(record("run-2", "backup-2"));
    store.write_journal(record("journal-2", "backup-2"));
    store.mark_restored("backup-2");
    assert!(store.pending().is_none());
    let history = store.history();
    let first = history
        .iter()
        .find(|entry| entry.backup_id == "backup-1")
        .expect("backup-1");
    let second = history
        .iter()
        .find(|entry| entry.backup_id == "backup-2")
        .expect("backup-2");
    assert!(first.restore_available);
    assert!(!second.restore_available);
    let reopened = RunStore::open(&dir);
    assert!(reopened.pending().is_none());
    assert!(
        !reopened
            .history()
            .iter()
            .find(|entry| entry.backup_id == "backup-2")
            .expect("backup-2")
            .restore_available
    );
}

#[test]
fn clearing_and_dismissing_the_journal_removes_the_file() {
    let dir = temp_dir("journal");
    let store = RunStore::open(&dir);
    store.write_journal(record("journal-1", "backup-1"));
    assert!(dir.join("run-journal.json").exists());
    store.clear_journal();
    assert!(store.pending().is_none());
    assert!(!dir.join("run-journal.json").exists());
}

#[test]
fn journal_persists_original_track_lock_states() {
    let dir = temp_dir("journal-locks");
    let store = RunStore::open(&dir);
    let locks = vec![
        core_host::TrackLockState {
            track: core_host::TrackRef {
                kind: core_host::TrackKind::Video,
                index: 0,
            },
            locked: false,
        },
        core_host::TrackLockState {
            track: core_host::TrackRef {
                kind: core_host::TrackKind::Audio,
                index: 1,
            },
            locked: true,
        },
    ];
    let mut entry = record("journal-locks", "backup-locks");
    entry.original_locks = locks.clone();
    store.write_journal(entry);
    let reopened = RunStore::open(&dir);
    let pending = reopened.pending().expect("pending journal");
    assert_eq!(pending.original_locks, locks);
    assert!(core_host::lock_states_match(
        &locks,
        &pending.original_locks
    ));
}

#[test]
fn restore_step_is_journaled_and_cleared_after_restore() {
    let dir = temp_dir("restore-step");
    let store = RunStore::open(&dir);
    store.write_journal(record("journal-step", "backup-step"));
    store.mark_restore_step("backup-step", "restoreClips");
    let reopened = RunStore::open(&dir);
    let pending = reopened.pending().expect("pending journal");
    assert_eq!(pending.restore_step.as_deref(), Some("restoreClips"));
    assert_eq!(pending.backup_id, "backup-step");
    reopened.mark_restore_step("backup-step", "readBackVerify");
    let second = RunStore::open(&dir).pending().expect("pending journal");
    assert_eq!(second.restore_step.as_deref(), Some("readBackVerify"));
    reopened.mark_restored("backup-step");
    assert!(reopened.pending().is_none());
}

#[test]
fn restore_from_history_creates_a_resumable_journal() {
    let dir = temp_dir("restore-history-step");
    let store = RunStore::open(&dir);
    store.record(record("run-1", "backup-1"));
    assert!(store.pending().is_none());
    store.mark_restore_step("backup-1", "restoreClips");
    let reopened = RunStore::open(&dir);
    let pending = reopened.pending().expect("pending journal from history");
    assert_eq!(pending.backup_id, "backup-1");
    assert_eq!(pending.sequence_id, "seq-1");
    assert_eq!(pending.restore_step.as_deref(), Some("restoreClips"));
    assert!(pending.restore_available);
    reopened.mark_restored("backup-1");
    assert!(reopened.pending().is_none());
    assert!(!reopened.history()[0].restore_available);
}

#[test]
fn sequence_migration_moves_history_journal_and_locks_together() {
    let dir = temp_dir("sequence-migration");
    let store = RunStore::open(&dir);
    let locks = vec![core_host::TrackLockState {
        track: core_host::TrackRef {
            kind: core_host::TrackKind::Audio,
            index: 0,
        },
        locked: true,
    }];
    let mut first = record("run-1", "backup-1");
    first.original_locks = locks.clone();
    let mut second = record("run-2", "backup-2");
    second.sequence_id = "seq-2".to_string();
    store.record(first);
    store.record(second);
    let mut pending = record("journal-1", "backup-3");
    pending.original_locks = locks.clone();
    store.write_journal(pending);

    store
        .migrate_sequence_id("seq-1", "backup-seq-1")
        .expect("migrate");
    assert!(!dir.join("sequence-migration.json").exists());
    let history = store.history();
    let migrated = history
        .iter()
        .find(|entry| entry.id == "run-1")
        .expect("run-1");
    assert_eq!(migrated.sequence_id, "backup-seq-1");
    assert_eq!(migrated.original_locks, locks);
    assert_eq!(
        history
            .iter()
            .find(|entry| entry.id == "run-2")
            .expect("run-2")
            .sequence_id,
        "seq-2"
    );
    let pending = store.pending().expect("journal");
    assert_eq!(pending.sequence_id, "backup-seq-1");
    assert_eq!(pending.original_locks, locks);

    let reopened = RunStore::open(&dir);
    assert_eq!(
        reopened
            .history()
            .iter()
            .find(|entry| entry.id == "run-1")
            .expect("run-1")
            .sequence_id,
        "backup-seq-1"
    );
    assert_eq!(
        reopened.pending().expect("journal").sequence_id,
        "backup-seq-1"
    );
    // Repeating the migration is a no-op.
    reopened
        .migrate_sequence_id("seq-1", "backup-seq-1")
        .expect("repeat");
    assert_eq!(
        reopened.pending().expect("journal").sequence_id,
        "backup-seq-1"
    );
}

#[test]
fn open_finishes_a_migration_marker_left_by_a_crash() {
    let dir = temp_dir("migration-marker");
    let store = RunStore::open(&dir);
    store.record(record("run-1", "backup-1"));
    let mut pending = record("journal-1", "backup-2");
    pending.original_locks = vec![core_host::TrackLockState {
        track: core_host::TrackRef {
            kind: core_host::TrackKind::Video,
            index: 0,
        },
        locked: false,
    }];
    store.write_journal(pending);
    // Simulate a crash after the marker but before the JSON rewrites.
    std::fs::write(
        dir.join("sequence-migration.json"),
        r#"{"oldSequenceId":"seq-1","newSequenceId":"backup-seq-1"}"#,
    )
    .expect("marker");
    let reopened = RunStore::open(&dir);
    assert_eq!(reopened.history()[0].sequence_id, "backup-seq-1");
    assert_eq!(
        reopened.pending().expect("journal").sequence_id,
        "backup-seq-1"
    );
    assert!(!dir.join("sequence-migration.json").exists());
}
