//! Optional demo host for running the desktop app without Premiere or Resolve.
//!
//! When `SVARAFLOW_DEMO_AUDIO` points at a local media file and no real bridge
//! client is connected, host commands answer from this module: one demo
//! sequence, one audio track pair, an audio map that points at the demo file,
//! and in-memory backups/runs. The real host always wins when it is connected.
//! This is a development and acceptance aid, not a shipping host adapter.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use core_host::{
    ApplyReport, AudioMap, AudioTrack, BackupInfo, CaptionPlan, DetectedHost, HostStatus, Range,
    ScopeMode, ScopeSelection, SequenceInfo,
};

/// One run shown in the history list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    /// Run id.
    pub id: String,
    /// `silence` or `captions`.
    pub kind: String,
    /// Sequence name at run time.
    pub sequence_name: String,
    /// Sequence id at run time (restore target).
    #[serde(default)]
    pub sequence_id: String,
    /// Backup id used by the run (backup sequence name).
    pub backup_id: String,
    /// Host sequence id of the backup clone (the restored sequence id after route B).
    #[serde(default)]
    pub backup_sequence_id: String,
    /// Full bin path of the working sequence recorded before the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_bin_path: Option<String>,
    /// Pre-cut timeline baseline captured for route B restore verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_baseline: Option<core_host::RestoreBaseline>,
    /// Backup sequence name in the host bin.
    #[serde(default)]
    pub backup_name: String,
    /// ISO-8601 time.
    pub at: String,
    /// Milliseconds saved, for silence runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_ms: Option<u64>,
    /// Whether Restore is still available.
    pub restore_available: bool,
    /// Original lock state of every track before any temporary cut lock.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_locks: Vec<core_host::TrackLockState>,
    /// Original output (mute) state of every track before the cut disabled outputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_muted: Vec<core_host::TrackMuteState>,
    /// Last restore step recorded in the crash journal (for resume after a
    /// bridge loss or host crash mid-restore).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_step: Option<String>,
}

/// Demo host state.
pub struct DemoHost {
    audio_path: PathBuf,
    duration_ms: Mutex<Option<u64>>,
    next_backup: AtomicU64,
    next_run: AtomicU64,
    last_backup: Mutex<Option<String>>,
    runs: Mutex<Vec<RunRecord>>,
}

impl DemoHost {
    /// Build a demo host for one media file.
    pub fn new(audio_path: PathBuf) -> Self {
        Self {
            audio_path,
            duration_ms: Mutex::new(None),
            next_backup: AtomicU64::new(1),
            next_run: AtomicU64::new(1),
            last_backup: Mutex::new(None),
            runs: Mutex::new(Vec::new()),
        }
    }

    /// Build from `SVARAFLOW_DEMO_AUDIO` when it points at a readable file.
    pub fn from_env() -> Option<Arc<Self>> {
        let value = std::env::var_os("SVARAFLOW_DEMO_AUDIO")?;
        let path = PathBuf::from(value);
        path.is_file().then(|| Arc::new(Self::new(path)))
    }

    /// Duration of the demo media, decoded once.
    pub fn duration_ms(&self) -> u64 {
        if let Ok(cache) = self.duration_ms.lock() {
            if let Some(duration) = *cache {
                return duration;
            }
        }
        let duration = core_audio::decode_mono_16k(&self.audio_path)
            .map(|pcm| (pcm.len() as u64 * 1000) / u64::from(core_audio::TARGET_SAMPLE_RATE))
            .unwrap_or(0);
        if let Ok(mut cache) = self.duration_ms.lock() {
            *cache = Some(duration);
        }
        duration
    }

    /// Demo sequence metadata.
    pub fn sequence(&self) -> SequenceInfo {
        SequenceInfo {
            id: "demo-sequence".to_string(),
            name: "Demo sequence".to_string(),
            fps: 25.0,
            width: 1920,
            height: 1080,
            tracks: vec![
                AudioTrack {
                    id: "A1".to_string(),
                    name: "A1 · Demo dialogue".to_string(),
                    locked: false,
                    muted: false,
                    kind: None,
                },
                AudioTrack {
                    id: "A2".to_string(),
                    name: "A2 · Demo music".to_string(),
                    locked: false,
                    muted: false,
                    kind: None,
                },
            ],
            video_tracks: Vec::new(),
            ticks_per_frame: Some(core_host::Tick(core_host::TICKS_PER_SECOND / 25)),
        }
    }

    /// Demo scope; every mode covers the demo file.
    pub fn scope(&self, mode: ScopeMode) -> ScopeSelection {
        let duration = self.duration_ms();
        ScopeSelection {
            mode,
            ranges: vec![Range {
                start_ms: 0,
                end_ms: duration,
            }],
            tick_ranges: Vec::new(),
            track_ids: vec!["A1".to_string(), "A2".to_string()],
            selected_clip_ids: if mode == ScopeMode::Selected {
                vec!["demo-clip-1".to_string()]
            } else {
                Vec::new()
            },
        }
    }

    /// Demo audio map: only A1 carries the demo file. A2 is silent, so an
    /// A2-only selection returns no clips instead of playing dialogue on the
    /// music track.
    pub fn audio_map(&self, track_ids: &[String]) -> AudioMap {
        let duration = self.duration_ms();
        let carries_audio = track_ids.iter().any(|track| track == "A1");
        let clips = if carries_audio {
            vec![core_host::ClipSpec {
                id: "demo-A1-1".to_string(),
                path: self.audio_path.display().to_string(),
                src_in_ms: 0,
                src_out_ms: duration,
                timeline_start_ms: 0,
                speed: 1.0,
                enabled: true,
                gain_db: 0.0,
                host_render: false,
            }]
        } else {
            Vec::new()
        };
        AudioMap {
            duration_ms: duration,
            clips,
        }
    }

    /// Connection shown in the title bar while the demo host is in use.
    pub fn connection(&self) -> DetectedHost {
        DetectedHost {
            id: "demo".to_string(),
            name: "Demo host".to_string(),
            version: "1".to_string(),
            status: HostStatus::Ready,
            note: "Local demo audio; no Premiere or Resolve bridge is connected.".to_string(),
        }
    }

    /// Create an in-memory backup.
    pub fn backup_create(&self) -> BackupInfo {
        let id = format!(
            "demo-backup-{}",
            self.next_backup.fetch_add(1, Ordering::Relaxed)
        );
        if let Ok(mut last) = self.last_backup.lock() {
            *last = Some(id.clone());
        }
        BackupInfo {
            backup_id: id.clone(),
            backup_sequence_id: Some(format!("{id}-sequence")),
            sequence_name: self.sequence().name,
            sequence_bin_path: Some("root".to_string()),
            clone_ms: None,
            move_ms: None,
            save_ms: None,
            elapsed_ms: None,
        }
    }

    /// Record a silence cut and return the applied count.
    pub fn cut_apply(&self, backup_id: &str, ranges: &[Range]) -> ApplyReport {
        let valid: Vec<&Range> = ranges
            .iter()
            .filter(|range| range.end_ms >= range.start_ms)
            .collect();
        self.push_run(RunRecord {
            id: format!("run-{}", self.next_run.fetch_add(1, Ordering::Relaxed)),
            kind: "silence".to_string(),
            sequence_name: self.sequence().name,
            sequence_id: self.sequence().id,
            backup_id: backup_id.to_string(),
            backup_sequence_id: format!("{backup_id}-sequence"),
            sequence_bin_path: Some("root".to_string()),
            restore_baseline: None,
            backup_name: backup_id.to_string(),
            at: iso8601_now(),
            saved_ms: Some(
                valid
                    .iter()
                    .map(|range| range.end_ms - range.start_ms)
                    .sum(),
            ),
            restore_available: true,
            original_locks: Vec::new(),
            original_muted: Vec::new(),
            restore_step: None,
        });
        ApplyReport {
            applied: valid.len() as u64,
            elapsed_ms: 0,
        }
    }

    /// Record a caption apply against the most recent backup.
    pub fn captions_apply(&self, plan: &CaptionPlan) -> ApplyReport {
        let backup_id = self
            .last_backup
            .lock()
            .ok()
            .and_then(|value| value.clone())
            .unwrap_or_else(|| "demo-backup-none".to_string());
        self.push_run(RunRecord {
            id: format!("run-{}", self.next_run.fetch_add(1, Ordering::Relaxed)),
            kind: "captions".to_string(),
            sequence_name: self.sequence().name,
            sequence_id: self.sequence().id,
            backup_id: backup_id.clone(),
            backup_sequence_id: format!("{backup_id}-sequence"),
            sequence_bin_path: Some("root".to_string()),
            restore_baseline: None,
            backup_name: backup_id,
            at: iso8601_now(),
            saved_ms: None,
            restore_available: true,
            original_locks: Vec::new(),
            original_muted: Vec::new(),
            restore_step: None,
        });
        ApplyReport {
            applied: plan.chunks.len() as u64,
            elapsed_ms: 0,
        }
    }

    /// Mark a run restored.
    pub fn restore(&self, backup_id: &str) {
        if let Ok(mut runs) = self.runs.lock() {
            for run in runs.iter_mut() {
                if run.backup_id == backup_id {
                    run.restore_available = false;
                }
            }
        }
    }

    /// Runs, newest first.
    pub fn run_history(&self) -> Vec<RunRecord> {
        self.runs
            .lock()
            .map(|runs| runs.clone())
            .unwrap_or_default()
    }

    fn push_run(&self, run: RunRecord) {
        if let Ok(mut runs) = self.runs.lock() {
            runs.insert(0, run);
            runs.truncate(20);
        }
    }
}

pub(crate) fn iso8601_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let remainder = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        remainder / 3600,
        (remainder % 3600) / 60,
        remainder % 60
    )
}

/// Convert days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

#[cfg(test)]
#[path = "../../../tests/app/demo_tests.rs"]
mod tests;
