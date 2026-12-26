//! Run history and the crash-recovery run journal.
//!
//! History is persisted in the app data folder. The journal records a run once
//! its backup exists and until the run completes or is restored, so the next
//! app start can offer Restore after a crash (R10).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::demo::RunRecord;

/// Persistent run history and single pending journal entry.
pub struct RunStore {
    runs_path: PathBuf,
    journal_path: PathBuf,
    runs: Mutex<Vec<RunRecord>>,
    journal: Mutex<Option<RunRecord>>,
}

impl RunStore {
    /// Open (or create) the history and journal under `data_dir`.
    pub fn open(data_dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(data_dir);
        let runs_path = data_dir.join("runs.json");
        let journal_path = data_dir.join("run-journal.json");
        let runs = std::fs::read_to_string(&runs_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<RunRecord>>(&text).ok())
            .unwrap_or_default();
        let journal = std::fs::read_to_string(&journal_path)
            .ok()
            .and_then(|text| serde_json::from_str::<RunRecord>(&text).ok());
        Self {
            runs_path,
            journal_path,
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
