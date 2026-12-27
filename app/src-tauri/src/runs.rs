//! Run history and the crash-recovery run journal.
//!
//! History is persisted in the app data folder. The journal records a run once
//! its backup exists and until the run completes or is restored, so the next
//! app start can offer Restore after a crash (R10). A restored backup sequence
//! gets a new host sequence id in route B, so history and the journal move to
//! that id through an atomic, resumable migration marker.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::commands::AppError;
use crate::demo::RunRecord;

const MIGRATION_FILE: &str = "sequence-migration.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SequenceMigration {
    old_sequence_id: String,
    new_sequence_id: String,
}

/// Persistent run history and single pending journal entry.
pub struct RunStore {
    runs_path: PathBuf,
    journal_path: PathBuf,
    migration_path: PathBuf,
    runs: Mutex<Vec<RunRecord>>,
    journal: Mutex<Option<RunRecord>>,
}

fn rewrite_records(records: &mut [RunRecord], old_id: &str, new_id: &str) {
    for record in records.iter_mut() {
        if record.sequence_id == old_id {
            record.sequence_id = new_id.to_string();
        }
    }
}

fn rewrite_record(record: &mut Option<RunRecord>, old_id: &str, new_id: &str) {
    if let Some(entry) = record.as_mut() {
        if entry.sequence_id == old_id {
            entry.sequence_id = new_id.to_string();
        }
    }
}

fn write_records(
    runs_path: &Path,
    runs: &[RunRecord],
    journal_path: &Path,
    journal: &Option<RunRecord>,
) -> std::io::Result<()> {
    let runs_text = serde_json::to_string_pretty(runs).map_err(std::io::Error::other)?;
    crate::fsutil::write_atomic(runs_path, runs_text.as_bytes())?;
    match journal {
        Some(item) => {
            let journal_text = serde_json::to_string_pretty(item).map_err(std::io::Error::other)?;
            crate::fsutil::write_atomic(journal_path, journal_text.as_bytes())?;
        }
        None => {
            if journal_path.exists() {
                std::fs::remove_file(journal_path)?;
            }
        }
    }
    Ok(())
}

impl RunStore {
    /// Open (or create) the history and journal under `data_dir`. If a
    /// sequence-id migration marker survived a crash, finish it first.
    pub fn open(data_dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(data_dir);
        let runs_path = data_dir.join("runs.json");
        let journal_path = data_dir.join("run-journal.json");
        let migration_path = data_dir.join(MIGRATION_FILE);
        let mut runs = std::fs::read_to_string(&runs_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<RunRecord>>(&text).ok())
            .unwrap_or_default();
        let mut journal = std::fs::read_to_string(&journal_path)
            .ok()
            .and_then(|text| serde_json::from_str::<RunRecord>(&text).ok());
        if let Ok(text) = std::fs::read_to_string(&migration_path) {
            if let Ok(migration) = serde_json::from_str::<SequenceMigration>(&text) {
                if !migration.old_sequence_id.is_empty()
                    && migration.old_sequence_id != migration.new_sequence_id
                {
                    rewrite_records(
                        &mut runs,
                        &migration.old_sequence_id,
                        &migration.new_sequence_id,
                    );
                    rewrite_record(
                        &mut journal,
                        &migration.old_sequence_id,
                        &migration.new_sequence_id,
                    );
                    if write_records(&runs_path, &runs, &journal_path, &journal).is_ok() {
                        let _ = std::fs::remove_file(&migration_path);
                    }
                }
            }
        }
        Self {
            runs_path,
            journal_path,
            migration_path,
            runs: Mutex::new(runs),
            journal: Mutex::new(journal),
        }
    }

    fn save_runs(&self, runs: &[RunRecord]) {
        if let Ok(text) = serde_json::to_string_pretty(runs) {
            let _ = crate::fsutil::write_atomic(&self.runs_path, text.as_bytes());
        }
    }

    fn save_journal(&self, record: &Option<RunRecord>) {
        match record {
            Some(item) => {
                if let Ok(text) = serde_json::to_string_pretty(item) {
                    let _ = crate::fsutil::write_atomic(&self.journal_path, text.as_bytes());
                }
            }
            None => {
                let _ = std::fs::remove_file(&self.journal_path);
            }
        }
    }

    /// Runs, newest first.
    pub fn history(&self) -> Vec<RunRecord> {
        self.runs
            .lock()
            .map(|runs| runs.clone())
            .unwrap_or_default()
    }

    /// Insert a run and persist history.
    pub fn record(&self, record: RunRecord) {
        if let Ok(mut runs) = self.runs.lock() {
            runs.retain(|item| item.id != record.id);
            runs.insert(0, record);
            runs.truncate(100);
            self.save_runs(&runs);
        }
    }

    /// Write the pending journal entry before any cut batch can run.
    pub fn write_journal(&self, record: RunRecord) {
        if let Ok(mut journal) = self.journal.lock() {
            *journal = Some(record);
            self.save_journal(&journal);
        }
    }

    /// Clear the journal after a completed run or a successful restore.
    pub fn clear_journal(&self) {
        if let Ok(mut journal) = self.journal.lock() {
            *journal = None;
            self.save_journal(&journal);
        }
    }

    /// Pending crash-recovery entry, if any.
    pub fn pending(&self) -> Option<RunRecord> {
        self.journal.lock().ok().and_then(|journal| journal.clone())
    }

    /// Record the restore step in the pending journal so the next session
    /// can resume restore after a bridge loss or host crash mid-restore.
    /// A restore started from history (no cut journal) creates a journal
    /// entry, so a crash mid-restore is still offered on the next start.
    pub fn mark_restore_step(&self, backup_id: &str, step: &str) {
        if let Ok(mut runs) = self.runs.lock() {
            let mut changed = false;
            for run in runs.iter_mut() {
                if run.backup_id == backup_id && run.restore_available {
                    run.restore_step = Some(step.to_string());
                    changed = true;
                }
            }
            if changed {
                self.save_runs(&runs);
            }
        }
        let updated = {
            let mut journal = match self.journal.lock() {
                Ok(journal) => journal,
                Err(_) => return,
            };
            if let Some(entry) = journal.as_mut() {
                if entry.backup_id == backup_id {
                    entry.restore_step = Some(step.to_string());
                    self.save_journal(&journal);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if updated {
            return;
        }
        let source = self
            .runs
            .lock()
            .ok()
            .and_then(|runs| runs.iter().find(|run| run.backup_id == backup_id).cloned());
        if let Some(mut entry) = source {
            entry.restore_step = Some(step.to_string());
            if let Ok(mut journal) = self.journal.lock() {
                *journal = Some(entry);
                self.save_journal(&journal);
            }
        }
    }

    /// Move history, the pending journal and their recorded lock state from
    /// `old_id` to `new_id` (route B changes the working sequence id).
    ///
    /// A marker file is written first so a crash between rewriting the two
    /// JSON documents is completed by the next [`RunStore::open`]. Calling it
    /// again with the same ids is a no-op.
    pub fn migrate_sequence_id(&self, old_id: &str, new_id: &str) -> Result<(), AppError> {
        if old_id.is_empty() || new_id.is_empty() || old_id == new_id {
            return Ok(());
        }
        let mut runs = self
            .runs
            .lock()
            .map_err(|_| AppError::new("run_state", "run history is unavailable"))?;
        let mut journal = self
            .journal
            .lock()
            .map_err(|_| AppError::new("run_state", "run journal is unavailable"))?;
        let marker = SequenceMigration {
            old_sequence_id: old_id.to_string(),
            new_sequence_id: new_id.to_string(),
        };
        let marker_text = serde_json::to_string_pretty(&marker)
            .map_err(|error| AppError::new("run_state", error.to_string()))?;
        crate::fsutil::write_atomic(&self.migration_path, marker_text.as_bytes())
            .map_err(|error| AppError::new("run_state", error.to_string()))?;
        rewrite_records(&mut runs, old_id, new_id);
        rewrite_record(&mut journal, old_id, new_id);
        write_records(&self.runs_path, &runs, &self.journal_path, &journal)
            .map_err(|error| AppError::new("run_state", error.to_string()))?;
        let _ = std::fs::remove_file(&self.migration_path);
        Ok(())
    }

    /// Mark matching runs restored and clear a matching journal.
    pub fn mark_restored(&self, backup_id: &str) {
        if let Ok(mut runs) = self.runs.lock() {
            for run in runs.iter_mut() {
                if run.backup_id == backup_id {
                    run.restore_available = false;
                }
            }
            self.save_runs(&runs);
        }
        if let Ok(mut journal) = self.journal.lock() {
            if journal
                .as_ref()
                .is_some_and(|entry| entry.backup_id == backup_id)
            {
                *journal = None;
                self.save_journal(&journal);
            }
        }
    }

    /// Find a recorded or journaled run by backup id.
    pub fn find(&self, backup_id: &str) -> Option<RunRecord> {
        if let Some(entry) = self.pending() {
            if entry.backup_id == backup_id {
                return Some(entry);
            }
        }
        self.runs
            .lock()
            .ok()
            .and_then(|runs| runs.iter().find(|run| run.backup_id == backup_id).cloned())
    }
}

#[cfg(test)]
#[path = "../../../tests/app/runs_tests.rs"]
mod tests;
