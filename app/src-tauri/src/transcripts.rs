//! Per-sequence transcript storage in the per-user data folder.
//!
//! One folder per sequence and one JSON document per transcript. Writes are
//! atomic (temporary file, then rename); a corrupt or unknown file is skipped
//! when listing so one bad document cannot hide the rest. Ids and sequence keys
//! are sanitised before they touch the filesystem.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use core_captions::Transcript;
use tauri::State;

use crate::commands::{AppError, AppState};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Folder layout and file operations for transcripts.
#[derive(Debug, Clone)]
pub struct TranscriptStore {
    root: PathBuf,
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
    pub fn list(&self, sequence_id: &str) -> Vec<Transcript> {
        let dir = self.sequence_dir(sequence_id);
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut transcripts = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(transcript) = serde_json::from_str::<Transcript>(&text) else {
                continue;
            };
            if transcript.validate().is_ok() {
                transcripts.push(transcript);
            }
        }
        transcripts.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        transcripts
    }

    /// Read one transcript by id.
    pub fn get(&self, sequence_id: &str, transcript_id: &str) -> Result<Transcript, AppError> {
        let path = self.transcript_path(sequence_id, transcript_id);
        let text = fs::read_to_string(&path).map_err(|error| {
            AppError::new(
                "transcript_missing",
                format!("cannot read {}: {error}", path.display()),
            )
        })?;
        serde_json::from_str(&text)
            .map_err(|error| AppError::new("transcript_invalid", error.to_string()))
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
        let temporary = temp_path(&path);
        let bytes = serde_json::to_vec_pretty(transcript)
            .map_err(|error| AppError::new("transcript_write", error.to_string()))?;
        {
            let mut file = fs::File::create(&temporary).map_err(|error| {
                AppError::new(
                    "transcript_write",
                    format!("cannot create {}: {error}", temporary.display()),
                )
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let permissions = fs::Permissions::from_mode(0o600);
                let _ = file.set_permissions(permissions);
            }
            file.write_all(&bytes).map_err(|error| {
                AppError::new(
                    "transcript_write",
                    format!("cannot write {}: {error}", temporary.display()),
                )
            })?;
            file.sync_all().ok();
        }
        fs::rename(&temporary, &path).map_err(|error| {
            AppError::new(
                "transcript_write",
                format!("cannot replace {}: {error}", path.display()),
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
}

/// Turn an arbitrary id into one safe path segment. Empty values become
/// `default`; a value that had to be changed or shortened keeps a stable hash
/// so two distinct ids cannot collide, and Windows device names are prefixed.
pub fn safe_key(value: &str) -> String {
    if value.is_empty() {
        return "default".to_string();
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
    key.truncate(80);
    if key != value {
        key.push('-');
        key.push_str(&format!("{:016x}", fnv1a(value.as_bytes())));
    }
    if is_reserved_windows_name(&key) {
        key.insert_str(0, "x-");
    }
    key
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

fn temp_path(path: &std::path::Path) -> PathBuf {
    let unique = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".tmp-{}-{unique}", std::process::id()));
    PathBuf::from(name)
}

fn store<'a>(state: &'a State<'_, AppState>) -> &'a TranscriptStore {
    &state.transcripts
}

/// List transcripts for one sequence.
#[tauri::command]
pub fn list_transcripts(state: State<'_, AppState>, sequence_id: String) -> Vec<Transcript> {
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
