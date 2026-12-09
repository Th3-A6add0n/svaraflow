//! Transcript editor sessions backed by `core-captions`.
//!
//! The React editor keeps only view state. Every structural edit, find and
//! replace, punctuation pass, split, merge, hide, lock, delete, undo and redo
//! is sent here and applied by the pure core editor. A session holds the undo
//! and redo history for one open transcript.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use core_captions::{Editor, Transcript};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::{AppError, AppState};

/// One editor session: the core editor plus its id.
pub struct EditorStore {
    sessions: Mutex<HashMap<String, Editor>>,
    next: AtomicU64,
}

impl Default for EditorStore {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorStore {
    /// An empty store.
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        }
    }
}

/// A command sent by the transcript editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EditorCommand {
    /// Split a chunk before `word_index`.
    Split {
        /// Chunk id.
        chunk_id: String,
        /// Word index inside the chunk.
        word_index: usize,
    },
    /// Join two adjacent chunks.
    Join {
        /// Left chunk.
        left_id: String,
        /// Right chunk.
        right_id: String,
    },
    /// Insert an estimated word.
    AddWord {
        /// Chunk id.
        chunk_id: String,
        /// Insertion index.
        index: usize,
        /// Word text.
        text: String,
    },
    /// Remove one word.
    RemoveWord {
        /// Chunk id.
        chunk_id: String,
        /// Word index.
        index: usize,
    },
    /// Replace one word's text.
    EditWord {
        /// Chunk id.
        chunk_id: String,
        /// Word index.
        index: usize,
        /// New text.
        text: String,
    },
    /// Replace all matches.
    FindReplace {
        /// Search text.
        query: String,
        /// Replacement text.
        replacement: String,
        /// Case-sensitive matching.
        match_case: bool,
    },
    /// Remove punctuation from every word.
    RemovePunctuation,
    /// Split chunks after any of these characters.
    SplitByCharacters {
        /// Delimiter characters.
        characters: String,
    },
    /// Merge chunks separated by at most the gap.
    MergeNearby {
        /// Gap in milliseconds; the core default when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap_ms: Option<u64>,
    },
    /// Show or hide one chunk.
    SetHidden {
        /// Chunk id.
        chunk_id: String,
        /// Hidden flag.
        hidden: bool,
    },
    /// Lock or unlock one chunk so a re-flow keeps it.
    SetLocked {
        /// Chunk id.
        chunk_id: String,
        /// Locked flag.
        locked: bool,
    },
    /// Delete a whole chunk.
    DeleteChunk {
        /// Chunk id.
        chunk_id: String,
    },
    /// Change the transcript name.
    Rename {
        /// New name.
        name: String,
    },
    /// Undo the last edit.
    Undo,
    /// Redo the last undone edit.
    Redo,
}

/// Editor state returned after every command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorView {
    /// Session id used by the next command.
    pub session_id: String,
    /// Current transcript.
    pub transcript: Transcript,
    /// Whether undo is available.
    pub can_undo: bool,
    /// Whether redo is available.
    pub can_redo: bool,
    /// Number of stored undo steps.
    pub undo_len: usize,
    /// Number of items the last command changed (0 when not counted).
    pub changed: usize,
}

fn editor_error(error: core_captions::Error) -> AppError {
    AppError::new("transcript_invalid", error.to_string())
}

fn missing(session_id: &str) -> AppError {
    AppError::new(
        "editor_missing",
        format!("editor session {session_id} is not open"),
    )
}

fn apply(editor: &mut Editor, command: EditorCommand) -> Result<usize, AppError> {
    match command {
        EditorCommand::Split {
            chunk_id,
            word_index,
        } => {
            editor
                .split_chunk(&chunk_id, word_index)
                .map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::Join { left_id, right_id } => {
            editor
                .join_chunks(&left_id, &right_id)
                .map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::AddWord {
            chunk_id,
            index,
            text,
        } => {
            editor
                .add_word(&chunk_id, index, text)
                .map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::RemoveWord { chunk_id, index } => {
            editor.remove_word(&chunk_id, index).map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::EditWord {
            chunk_id,
            index,
            text,
        } => {
            editor
                .edit_word_text(&chunk_id, index, text)
                .map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::FindReplace {
            query,
            replacement,
            match_case,
        } => editor
            .find_replace(&query, &replacement, match_case)
            .map_err(editor_error),
        EditorCommand::RemovePunctuation => editor.remove_punctuation().map_err(editor_error),
        EditorCommand::SplitByCharacters { characters } => editor
            .split_chunks_by_characters(&characters)
            .map_err(editor_error),
        EditorCommand::MergeNearby { gap_ms } => editor.merge_nearby(gap_ms).map_err(editor_error),
        EditorCommand::SetHidden { chunk_id, hidden } => {
            editor.set_hidden(&chunk_id, hidden).map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::SetLocked { chunk_id, locked } => {
            editor.set_locked(&chunk_id, locked).map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::DeleteChunk { chunk_id } => {
            editor.delete_chunk(&chunk_id).map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::Rename { name } => {
            editor.rename(name).map_err(editor_error)?;
            Ok(1)
        }
        EditorCommand::Undo => Ok(usize::from(editor.undo())),
        EditorCommand::Redo => Ok(usize::from(editor.redo())),
    }
}

fn view(session_id: &str, editor: &Editor, changed: usize) -> EditorView {
    EditorView {
        session_id: session_id.to_string(),
        transcript: editor.transcript().clone(),
        can_undo: editor.can_undo(),
        can_redo: editor.can_redo(),
        undo_len: editor.undo_len(),
        changed,
    }
}

/// Open an editor session for one transcript.
pub(crate) fn open_session(
    store: &EditorStore,
    transcript: Transcript,
) -> Result<EditorView, AppError> {
    let editor = Editor::new(transcript).map_err(editor_error)?;
    let id = format!("editor-{}", store.next.fetch_add(1, Ordering::Relaxed));
    let mut sessions = store
        .sessions
        .lock()
        .map_err(|_| AppError::new("worker_failed", "the editor table is poisoned"))?;
    sessions.insert(id.clone(), editor);
    let editor = sessions.get(&id).ok_or_else(|| missing(&id))?;
    Ok(view(&id, editor, 0))
}

/// Open an editor session for one transcript.
#[tauri::command]
pub fn editor_open(
    state: State<'_, AppState>,
    transcript: Transcript,
) -> Result<EditorView, AppError> {
    open_session(&state.editor_store, transcript)
}

/// Apply one command to an open session.
pub(crate) fn apply_session(
    store: &EditorStore,
    session_id: &str,
    command: EditorCommand,
) -> Result<EditorView, AppError> {
    let mut sessions = store
        .sessions
        .lock()
        .map_err(|_| AppError::new("worker_failed", "the editor table is poisoned"))?;
    let editor = sessions
        .get_mut(session_id)
        .ok_or_else(|| missing(session_id))?;
    let changed = apply(editor, command)?;
    Ok(view(session_id, editor, changed))
}

/// Apply one command to an open session.
#[tauri::command]
pub fn editor_apply(
    state: State<'_, AppState>,
    session_id: String,
    command: EditorCommand,
) -> Result<EditorView, AppError> {
    apply_session(&state.editor_store, &session_id, command)
}

/// Close an editor session and drop its history.
pub(crate) fn close_session(store: &EditorStore, session_id: &str) -> Result<(), AppError> {
    let mut sessions = store
        .sessions
        .lock()
        .map_err(|_| AppError::new("worker_failed", "the editor table is poisoned"))?;
    sessions.remove(session_id);
    Ok(())
}

/// Close an editor session and drop its history.
#[tauri::command]
pub fn editor_close(state: State<'_, AppState>, session_id: String) -> Result<(), AppError> {
    close_session(&state.editor_store, &session_id)
}

#[cfg(test)]
#[path = "../../../tests/app/editor_tests.rs"]
mod tests;
