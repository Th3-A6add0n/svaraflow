//! Tests for the core-backed transcript editor commands.

use super::*;

use core_captions::{Chunk, TranscriptSource, Word};
use std::time::Instant;

fn sample() -> Transcript {
    Transcript::new(
        "t1",
        "Episode",
        TranscriptSource::Generated,
        "hinglish",
        "hinglish",
        "2026-12-09T00:00:00Z",
        vec![
            Chunk::new(
                "c1",
                vec![
                    Word::new("aaj", 0, 300, false),
                    Word::new("hum", 350, 600, false),
                    Word::new("baat", 650, 900, false),
                ],
            ),
            Chunk::new(
                "c2",
                vec![
                    Word::new("karenge", 1200, 1500, false),
                    Word::new("is", 1550, 1700, false),
                ],
            ),
        ],
    )
}

fn command(value: &str) -> EditorCommand {
    serde_json::from_str(value).expect("command")
}

#[test]
fn commands_use_camel_case_tags_and_fields() {
    let split = command(r#"{"kind":"split","chunkId":"c1","wordIndex":1}"#);
    assert_eq!(
        split,
        EditorCommand::Split {
            chunk_id: "c1".to_string(),
            word_index: 1
        }
    );
    let find =
        command(r#"{"kind":"findReplace","query":"aaj","replacement":"aj","matchCase":true}"#);
    assert_eq!(
        find,
        EditorCommand::FindReplace {
            query: "aaj".to_string(),
            replacement: "aj".to_string(),
            match_case: true
        }
    );
    let merge = command(r#"{"kind":"mergeNearby"}"#);
    assert_eq!(merge, EditorCommand::MergeNearby { gap_ms: None });
}

#[test]
fn split_join_delete_and_undo_are_reversible() {
    let mut editor = Editor::new(sample()).expect("editor");
    let original = editor.transcript().clone();
    assert_eq!(
        apply(
            &mut editor,
            EditorCommand::Split {
                chunk_id: "c1".to_string(),
                word_index: 1
            }
        )
        .expect("split"),
        1
    );
    assert_eq!(editor.transcript().chunks.len(), 3);
    let new_id = editor.transcript().chunks[1].id.clone();
    apply(
        &mut editor,
        EditorCommand::Join {
            left_id: "c1".to_string(),
            right_id: new_id,
        },
    )
    .expect("join");
    assert_eq!(editor.transcript().chunks.len(), 2);
    apply(
        &mut editor,
        EditorCommand::DeleteChunk {
            chunk_id: "c2".to_string(),
        },
    )
    .expect("delete");
    assert_eq!(editor.transcript().chunks.len(), 1);
    while apply(&mut editor, EditorCommand::Undo).expect("undo") > 0 {}
    assert_eq!(editor.transcript(), &original);
    assert!(!editor.can_undo());
    assert!(editor.can_redo());
}

#[test]
fn word_edits_are_estimated_and_locked() {
    let mut editor = Editor::new(sample()).expect("editor");
    apply(
        &mut editor,
        EditorCommand::RemoveWord {
            chunk_id: "c1".to_string(),
            index: 0,
        },
    )
    .expect("remove");
    assert_eq!(editor.transcript().chunks[0].words[0].text, "hum");
    assert!(editor.transcript().chunks[0].locked);
    apply(
        &mut editor,
        EditorCommand::AddWord {
            chunk_id: "c1".to_string(),
            index: 0,
            text: "new".to_string(),
        },
    )
    .expect("add");
    assert_eq!(editor.transcript().chunks[0].words[0].text, "new");
    assert!(editor.transcript().chunks[0].words[0].estimated);
    apply(
        &mut editor,
        EditorCommand::EditWord {
            chunk_id: "c1".to_string(),
            index: 0,
            text: "edited".to_string(),
        },
    )
    .expect("edit");
    assert_eq!(editor.transcript().chunks[0].words[0].text, "edited");
}

#[test]
fn find_and_replace_counts_matches_and_respects_case() {
    let mut editor = Editor::new(sample()).expect("editor");
    let changed = apply(
        &mut editor,
        EditorCommand::FindReplace {
            query: "aaj".to_string(),
            replacement: "aj".to_string(),
            match_case: true,
        },
    )
    .expect("find");
    assert_eq!(changed, 1);
    assert_eq!(editor.transcript().chunks[0].words[0].text, "aj");
    let none = apply(
        &mut editor,
        EditorCommand::FindReplace {
            query: "AAJ".to_string(),
            replacement: "x".to_string(),
            match_case: true,
        },
    )
    .expect("case");
    assert_eq!(none, 0);
}

#[test]
fn text_tools_report_their_changed_count() {
    let mut editor = Editor::new(sample()).expect("editor");
    let changed = apply(
        &mut editor,
        EditorCommand::EditWord {
            chunk_id: "c1".to_string(),
            index: 2,
            text: "baat.".to_string(),
        },
    )
    .expect("punctuate");
    assert_eq!(changed, 1);
    let punctuation = apply(&mut editor, EditorCommand::RemovePunctuation).expect("punctuation");
    assert_eq!(punctuation, 1);
    assert_eq!(editor.transcript().chunks[0].words[2].text, "baat");
    let split = apply(
        &mut editor,
        EditorCommand::SplitByCharacters {
            characters: ". , ?".to_string(),
        },
    )
    .expect("split");
    assert_eq!(split, 0);
}

#[test]
fn merge_hide_lock_and_rename_work() {
    let mut editor = Editor::new(sample()).expect("editor");
    let merged = apply(
        &mut editor,
        EditorCommand::MergeNearby { gap_ms: Some(500) },
    )
    .expect("merge");
    assert_eq!(merged, 1);
    assert_eq!(editor.transcript().chunks.len(), 1);
    apply(&mut editor, EditorCommand::Undo).expect("undo");
    apply(
        &mut editor,
        EditorCommand::SetHidden {
            chunk_id: "c1".to_string(),
            hidden: true,
        },
    )
    .expect("hide");
    assert!(editor.transcript().chunks[0].hidden);
    apply(
        &mut editor,
        EditorCommand::SetLocked {
            chunk_id: "c1".to_string(),
            locked: true,
        },
    )
    .expect("lock");
    assert!(editor.transcript().chunks[0].locked);
    assert_eq!(
        apply(
            &mut editor,
            EditorCommand::MergeNearby { gap_ms: Some(500) }
        )
        .expect("locked merge"),
        0
    );
    apply(
        &mut editor,
        EditorCommand::SetLocked {
            chunk_id: "c1".to_string(),
            locked: false,
        },
    )
    .expect("unlock");
    assert!(!editor.transcript().chunks[0].locked);
    apply(
        &mut editor,
        EditorCommand::Rename {
            name: "Renamed".to_string(),
        },
    )
    .expect("rename");
    assert_eq!(editor.transcript().name, "Renamed");
    assert_eq!(
        apply(
            &mut editor,
            EditorCommand::Rename {
                name: "  ".to_string()
            }
        )
        .expect_err("empty name")
        .code,
        "transcript_invalid"
    );
}

#[test]
fn a_missing_session_is_a_typed_error() {
    assert_eq!(missing("editor-99").code, "editor_missing");
}

#[test]
#[ignore = "performance budget; run with --release"]
fn an_edit_on_7500_words_returns_in_fifty_ms() {
    let words: Vec<Word> = (0..7_500_u64)
        .map(|index| Word::new("word", index * 100, index * 100 + 80, false))
        .collect();
    let chunks: Vec<Chunk> = words
        .chunks(5)
        .enumerate()
        .map(|(index, slice)| Chunk::new(format!("c{index}"), slice.to_vec()))
        .collect();
    let transcript = Transcript::new(
        "big",
        "Big",
        TranscriptSource::Generated,
        "en",
        "global",
        "2026-12-09T00:00:00Z",
        chunks,
    );
    let mut editor = Editor::new(transcript).expect("editor");
    let started = Instant::now();
    apply(
        &mut editor,
        EditorCommand::EditWord {
            chunk_id: "c750".to_string(),
            index: 2,
            text: "edited".to_string(),
        },
    )
    .expect("edit");
    let _ = view("editor-1", &editor, 1);
    let elapsed = started.elapsed();
    eprintln!(
        "editor: 7,500-word edit and view in {:.3} ms",
        elapsed.as_secs_f64() * 1000.0
    );
    assert!(
        elapsed.as_millis() < 50,
        "edit took {} ms",
        elapsed.as_millis()
    );
}
