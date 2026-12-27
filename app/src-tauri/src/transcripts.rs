//! Per-sequence transcript storage in the per-user data folder.
//!
//! One folder per sequence and one JSON document per transcript. Writes are
//! atomic (temporary file, then rename); a corrupt or unknown file is skipped
//! when listing so one bad document cannot hide the rest. Ids and sequence keys
//! are sanitised before they touch the filesystem.

use std::fs;
use std::path::PathBuf;

use core_captions::Transcript;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::{AppError, AppState};

/// Folder layout and file operations for transcripts.
#[derive(Debug, Clone)]
pub struct TranscriptStore {
    root: PathBuf,
}

/// A listing with the skipped and unreadable counts the UI can explain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptList {
    /// Valid transcripts, newest first.
    pub transcripts: Vec<Transcript>,
    /// Files that were unreadable, invalid or stale.
    pub skipped: usize,
    /// True when the sequence folder itself could not be read.
    pub unreadable: bool,
}

impl TranscriptStore {
    /// Create a store rooted at the per-user data folder.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn sequence_dir(&self, sequence_id: &str) -> PathBuf {
        self.root.join(safe_key(sequence_id))
    }

    fn transcript_path(&self, sequence_id: &str, transcript_id: &str) -> PathBuf {
        self.sequence_dir(sequence_id)
            .join(format!("{}.json", safe_key(transcript_id)))
    }

    /// List every valid transcript for one sequence, newest first.
    pub fn list(&self, sequence_id: &str) -> TranscriptList {
        let dir = self.sequence_dir(sequence_id);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return TranscriptList {
                    transcripts: Vec::new(),
                    skipped: 0,
                    unreadable: false,
                };
            }
            Err(_) => {
                return TranscriptList {
                    transcripts: Vec::new(),
                    skipped: 0,
                    unreadable: true,
                };
            }
        };
        let mut transcripts = Vec::new();
        let mut skipped = 0_usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                skipped += 1;
                continue;
            };
            let Ok(transcript) = serde_json::from_str::<Transcript>(&text) else {
                skipped += 1;
                continue;
            };
            if transcript.validate().is_ok() {
                transcripts.push(transcript);
            } else {
                skipped += 1;
            }
        }
        transcripts.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        TranscriptList {
            transcripts,
            skipped,
            unreadable: false,
        }
    }

    /// Read one transcript by id.
    pub fn get(&self, sequence_id: &str, transcript_id: &str) -> Result<Transcript, AppError> {
        if transcript_id.trim().is_empty() {
            return Err(AppError::new(
                "transcript_invalid",
                "a transcript id must not be empty",
            ));
        }
        let path = self.transcript_path(sequence_id, transcript_id);
        let text = fs::read_to_string(&path).map_err(|error| {
            AppError::new(
                "transcript_missing",
                format!("cannot read {}: {error}", path.display()),
            )
        })?;
        let transcript: Transcript = serde_json::from_str(&text)
            .map_err(|error| AppError::new("transcript_invalid", error.to_string()))?;
        transcript
            .validate()
            .map_err(|error| AppError::new("transcript_invalid", error.to_string()))?;
        Ok(transcript)
    }

    /// Validate and save one transcript. Replaces an existing document.
    pub fn save(&self, sequence_id: &str, transcript: &Transcript) -> Result<(), AppError> {
        transcript
            .validate()
            .map_err(|error| AppError::new("transcript_invalid", error.to_string()))?;
        let dir = self.sequence_dir(sequence_id);
        fs::create_dir_all(&dir).map_err(|error| {
            AppError::new(
                "transcript_write",
                format!("cannot create {}: {error}", dir.display()),
            )
        })?;
        let path = self.transcript_path(sequence_id, &transcript.id);
        let bytes = serde_json::to_vec_pretty(transcript)
            .map_err(|error| AppError::new("transcript_write", error.to_string()))?;
        crate::fsutil::write_atomic(&path, &bytes).map_err(|error| {
            AppError::new(
                "transcript_write",
                format!("cannot write {}: {error}", path.display()),
            )
        })
    }

    /// Rename one stored transcript.
    pub fn rename(
        &self,
        sequence_id: &str,
        transcript_id: &str,
        name: &str,
    ) -> Result<Transcript, AppError> {
        if name.trim().is_empty() {
            return Err(AppError::new(
                "transcript_invalid",
                "a transcript name must not be empty",
            ));
        }
        let mut transcript = self.get(sequence_id, transcript_id)?;
        transcript.name = name.trim().to_string();
        self.save(sequence_id, &transcript)?;
        Ok(transcript)
    }

    /// Delete one stored transcript.
    pub fn delete(&self, sequence_id: &str, transcript_id: &str) -> Result<(), AppError> {
        let path = self.transcript_path(sequence_id, transcript_id);
        fs::remove_file(&path).map_err(|error| {
            AppError::new(
                "transcript_missing",
                format!("cannot delete {}: {error}", path.display()),
            )
        })
    }

    /// Move every stored transcript from one sequence id folder to another.
    ///
    /// Route B gives the restored working sequence the backup sequence id, so
    /// transcripts move with it. The folder is renamed in one step when the
    /// destination does not exist yet; an existing destination is merged file
    /// by file and a conflicting file stops the move without overwriting it.
    /// Missing source folders are treated as already migrated.
    pub fn migrate_sequence_id(&self, old_id: &str, new_id: &str) -> Result<bool, AppError> {
        if old_id.is_empty() || new_id.is_empty() || old_id == new_id {
            return Ok(false);
        }
        let source = self.sequence_dir(old_id);
        let destination = self.sequence_dir(new_id);
        if !source.exists() {
            return Ok(false);
        }
        if !destination.exists() {
            fs::create_dir_all(&self.root).map_err(|error| {
                AppError::new(
                    "transcript_write",
                    format!("cannot create {}: {error}", self.root.display()),
                )
            })?;
            fs::rename(&source, &destination).map_err(|error| {
                AppError::new(
                    "transcript_migrate_failed",
                    format!(
                        "cannot move {} to {}: {error}",
                        source.display(),
                        destination.display()
                    ),
                )
            })?;
            return Ok(true);
        }
        let entries = fs::read_dir(&source).map_err(|error| {
            AppError::new(
                "transcript_migrate_failed",
                format!("cannot read {}: {error}", source.display()),
            )
        })?;
        for entry in entries.flatten() {
            let from = entry.path();
            if !from.is_file() {
                continue;
            }
            let to = destination.join(entry.file_name());
            if to.exists() {
                return Err(AppError::new(
                    "transcript_migrate_conflict",
                    format!("a transcript file already exists at {}", to.display()),
                ));
            }
            fs::rename(&from, &to).map_err(|error| {
                AppError::new(
                    "transcript_migrate_failed",
                    format!(
                        "cannot move {} to {}: {error}",
                        from.display(),
                        to.display()
                    ),
                )
            })?;
        }
        let _ = fs::remove_dir(&source);
        Ok(true)
    }
}

/// Turn an arbitrary id into one safe path segment. Empty values become
/// `default`; a value that had to be changed or shortened keeps a stable hash
/// so two distinct ids cannot collide, and Windows device names are prefixed.
/// An already-safe key is returned unchanged, so the function is idempotent.
pub fn safe_key(value: &str) -> String {
    if value.is_empty() {
        return "default".to_string();
    }
    if is_safe_key(value) {
        return value.to_string();
    }
    let mut key: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if key.is_empty() {
        key.push_str("default");
    }
    key.truncate(63);
    let mut result = format!("{key}-{:016x}", fnv1a(value.as_bytes()));
    result.truncate(80);
    if is_reserved_windows_name(value) {
        result.insert_str(0, "x-");
    }
    result
}

fn is_safe_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && !is_reserved_windows_name(value)
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn is_reserved_windows_name(key: &str) -> bool {
    let stem = key
        .split('.')
        .next()
        .unwrap_or(key)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0')
}

fn store<'a>(state: &'a State<'_, AppState>) -> &'a TranscriptStore {
    &state.transcripts
}

/// List transcripts for one sequence.
#[tauri::command]
pub fn list_transcripts(state: State<'_, AppState>, sequence_id: String) -> TranscriptList {
    store(&state).list(&sequence_id)
}

/// Read one transcript for the editor or an export.
#[tauri::command]
pub fn open_transcript(
    state: State<'_, AppState>,
    sequence_id: String,
    transcript_id: String,
) -> Result<Transcript, AppError> {
    store(&state).get(&sequence_id, &transcript_id)
}

/// Validate and save a transcript after an edit.
#[tauri::command]
pub fn save_transcript(
    state: State<'_, AppState>,
    sequence_id: String,
    transcript: Transcript,
) -> Result<(), AppError> {
    store(&state).save(&sequence_id, &transcript)
}

/// Rename a stored transcript.
#[tauri::command]
pub fn rename_transcript(
    state: State<'_, AppState>,
    sequence_id: String,
    transcript_id: String,
    name: String,
) -> Result<Transcript, AppError> {
    store(&state).rename(&sequence_id, &transcript_id, &name)
}

/// Delete a stored transcript.
#[tauri::command]
pub fn delete_transcript(
    state: State<'_, AppState>,
    sequence_id: String,
    transcript_id: String,
) -> Result<(), AppError> {
    store(&state).delete(&sequence_id, &transcript_id)
}

#[cfg(test)]
#[path = "../../../tests/app/transcripts_tests.rs"]
mod tests;
