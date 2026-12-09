//! Tests for the optional demo host.

use super::*;

use std::time::{SystemTime, UNIX_EPOCH};

use core_host::{CaptionChunk, CaptionPlan, ScopeMode};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-demo-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write_demo_wav(path: &std::path::Path, seconds: u32) {
    let samples: Vec<f32> = (0..16_000 * seconds)
        .map(|index| (index as f32 * 440.0 * 2.0 * std::f32::consts::PI / 16_000.0).sin() * 0.2)
        .collect();
    std::fs::write(path, crate::playback::wav_bytes(&samples, 16_000)).expect("wav");
}

fn demo(name: &str) -> (DemoHost, PathBuf) {
    let dir = temp_dir(name);
    let path = dir.join("demo.wav");
    write_demo_wav(&path, 2);
    (DemoHost::new(path), dir)
}

#[test]
fn demo_sequence_scope_and_audio_map_use_the_file() {
    let (host, dir) = demo("map");
    let sequence = host.sequence();
    assert_eq!(sequence.id, "demo-sequence");
    assert_eq!(sequence.tracks.len(), 2);
    assert_eq!(host.duration_ms(), 2000);

    let scope = host.scope(ScopeMode::Entire);
    assert_eq!(scope.ranges[0].start_ms, 0);
    assert_eq!(scope.ranges[0].end_ms, 2000);
    let selected = host.scope(ScopeMode::Selected);
    assert_eq!(selected.selected_clip_ids, vec!["demo-clip-1"]);
    let map = host.audio_map(&["A1".to_string()]);
    assert_eq!(map.duration_ms, 2000);
    assert_eq!(map.clips.len(), 1);
    assert_eq!(
        map.clips[0].path,
        dir.join("demo.wav").display().to_string()
    );
    assert_eq!(map.clips[0].src_out_ms, 2000);
    assert_eq!(map.clips[0].timeline_start_ms, 0);
    assert_eq!(map.clips[0].speed, 1.0);
    assert_eq!(host.connection().id, "demo");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn demo_backups_cuts_and_restores_are_recorded() {
    let (host, dir) = demo("runs");
    let backup = host.backup_create();
    assert!(backup.backup_id.starts_with("demo-backup-"));
    let report = host.cut_apply(
        &backup.backup_id,
        &[
            core_host::Range {
                start_ms: 100,
                end_ms: 400,
            },
            core_host::Range {
                start_ms: 900,
                end_ms: 1200,
            },
        ],
    );
    assert_eq!(report.applied, 2);
    let runs = host.run_history();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].kind, "silence");
    assert_eq!(runs[0].saved_ms, Some(600));
    assert!(runs[0].restore_available);
    assert!(runs[0].at.ends_with('Z'));

    let plan = CaptionPlan {
        sequence_id: "demo-sequence".to_string(),
        chunks: vec![CaptionChunk {
            id: "c1".to_string(),
            words: Vec::new(),
            lines: None,
            start_ms: None,
            end_ms: None,
            style: serde_json::Value::Null,
        }],
    };
    host.captions_apply(&plan);
    assert_eq!(host.run_history()[0].kind, "captions");
    assert_eq!(host.run_history()[0].backup_id, backup.backup_id);

    host.restore(&backup.backup_id);
    assert!(host
        .run_history()
        .iter()
        .filter(|run| run.backup_id == backup.backup_id)
        .all(|run| !run.restore_available));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_a2_only_selection_returns_no_audio() {
    let (host, dir) = demo("a2");
    let map = host.audio_map(&["A2".to_string()]);
    assert_eq!(map.duration_ms, 2000);
    assert!(map.clips.is_empty());
    let both = host.audio_map(&["A2".to_string(), "A1".to_string()]);
    assert_eq!(both.clips.len(), 1);
    assert_eq!(both.clips[0].id, "demo-A1-1");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn two_runs_after_one_backup_and_a_reversed_range_are_honest() {
    let (host, dir) = demo("runs2");
    let backup = host.backup_create();
    let first = host.cut_apply(
        &backup.backup_id,
        &[
            core_host::Range {
                start_ms: 100,
                end_ms: 400,
            },
            core_host::Range {
                start_ms: 900,
                end_ms: 800,
            },
        ],
    );
    assert_eq!(first.applied, 1);
    let second = host.cut_apply(
        &backup.backup_id,
        &[core_host::Range {
            start_ms: 1200,
            end_ms: 1500,
        }],
    );
    assert_eq!(second.applied, 1);
    let runs = host.run_history();
    assert_eq!(runs.len(), 2);
    assert_ne!(runs[0].id, runs[1].id);
    assert_eq!(runs[0].backup_id, backup.backup_id);
    assert_eq!(runs[1].backup_id, backup.backup_id);
    assert_eq!(runs[1].saved_ms, Some(300));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn civil_dates_are_correct() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(20_796), (2026, 12, 9));
    assert_eq!(civil_from_days(19_723), (2024, 1, 1));
}
