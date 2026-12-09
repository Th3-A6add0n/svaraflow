//! Shared editor parity fixture: the Rust core and the test double apply the
//! same transcript and command sequence and must report identical state.

use std::path::PathBuf;

use core_captions::{Editor, Transcript};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Command {
    SetHidden {
        chunk_id: String,
        hidden: bool,
    },
    EditWord {
        chunk_id: String,
        index: usize,
        text: String,
    },
    DeleteChunk {
        chunk_id: String,
    },
    Undo,
    Redo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    transcript: Transcript,
    commands: Vec<Command>,
    expected: Expected,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Expected {
    chunk_ids: Vec<String>,
    hidden: Vec<bool>,
    locked: Vec<bool>,
    changed: Vec<usize>,
    undo_len: usize,
    can_undo: bool,
    can_redo: bool,
    edited_text: String,
}

fn fixture() -> Fixture {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/editor/parity.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).expect("parity fixture")
}

#[test]
fn rust_core_matches_the_shared_editor_fixture() {
    let fixture = fixture();
    let mut editor = Editor::new(fixture.transcript).expect("editor");
    let mut changed = Vec::new();
    for command in fixture.commands {
        let count = match command {
            Command::SetHidden { chunk_id, hidden } => {
                editor.set_hidden(&chunk_id, hidden).expect("hide");
                1
            }
            Command::EditWord {
                chunk_id,
                index,
                text,
            } => {
                editor
                    .edit_word_text(&chunk_id, index, text)
                    .expect("edit word");
                1
            }
            Command::DeleteChunk { chunk_id } => {
                editor.delete_chunk(&chunk_id).expect("delete");
                1
            }
            Command::Undo => usize::from(editor.undo()),
            Command::Redo => usize::from(editor.redo()),
        };
        changed.push(count);
    }
    assert_eq!(changed, fixture.expected.changed);
    let transcript = editor.transcript();
    let ids: Vec<String> = transcript
        .chunks
        .iter()
        .map(|chunk| chunk.id.clone())
        .collect();
    assert_eq!(ids, fixture.expected.chunk_ids);
    assert_eq!(
        transcript
            .chunks
            .iter()
            .map(|chunk| chunk.hidden)
            .collect::<Vec<_>>(),
        fixture.expected.hidden
    );
    assert_eq!(
        transcript
            .chunks
            .iter()
            .map(|chunk| chunk.locked)
            .collect::<Vec<_>>(),
        fixture.expected.locked
    );
    assert_eq!(editor.undo_len(), fixture.expected.undo_len);
    assert_eq!(editor.can_undo(), fixture.expected.can_undo);
    assert_eq!(editor.can_redo(), fixture.expected.can_redo);
    assert_eq!(
        transcript.chunks[1].words[0].text,
        fixture.expected.edited_text
    );
}
