//! Editor operation, undo/redo and property tests.

mod common;

use core_captions::{Chunk, Editor, Error, Transcript, HISTORY_LIMIT};
use proptest::prelude::*;

#[test]
fn splits_a_chunk_at_a_word() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    let new_id = editor.split_chunk("c1", 1).expect("split");
    assert_eq!(editor.transcript().chunks.len(), 4);
    assert_eq!(editor.transcript().chunks[0].words.len(), 1);
    assert_eq!(editor.transcript().chunks[1].id, new_id);
    assert_eq!(editor.transcript().chunks[1].words[0].text, "world");
    editor.transcript().validate().expect("valid");
}

#[test]
fn split_rejects_boundary_indices() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    assert!(matches!(
        editor.split_chunk("c1", 0),
        Err(Error::InvalidEdit(_))
    ));
    assert!(matches!(
        editor.split_chunk("c1", 2),
        Err(Error::InvalidEdit(_))
    ));
    assert!(matches!(
        editor.split_chunk("missing", 1),
        Err(Error::UnknownChunk(_))
    ));
}

#[test]
fn splits_chunks_by_characters() {
    let transcript = common::transcript(vec![common::chunk(
        "c1",
        &[
            ("hello,", 0, 200),
            ("world.", 220, 400),
            ("again?", 420, 600),
            ("end", 620, 800),
        ],
    )]);
    let original = transcript.clone();
    let mut editor = Editor::new(transcript).expect("editor");
    let created = editor
        .split_chunks_by_default_characters()
        .expect("split by characters");
    assert_eq!(created, 3);
    assert_eq!(editor.transcript().chunks.len(), 4);
    let texts: Vec<Vec<&str>> = editor
        .transcript()
        .chunks
        .iter()
        .map(|chunk| chunk.words.iter().map(|word| word.text.as_str()).collect())
        .collect();
    assert_eq!(
        texts,
        vec![vec!["hello,"], vec!["world."], vec!["again?"], vec!["end"]]
    );
    editor.transcript().validate().expect("valid");
    assert!(editor.undo());
    assert_eq!(editor.transcript(), &original);
}

#[test]
fn split_by_characters_requires_a_delimiter() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    assert!(editor.split_chunks_by_characters(" \t").is_err());
}

#[test]
fn joins_adjacent_chunks() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.join_chunks("c1", "c2").expect("join");
    assert_eq!(editor.transcript().chunks.len(), 2);
    assert_eq!(editor.transcript().chunks[0].words.len(), 3);
    assert_eq!(editor.transcript().chunks[0].id, "c1");
    editor.transcript().validate().expect("valid");
}

#[test]
fn join_rejects_non_adjacent_chunks() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    assert!(matches!(
        editor.join_chunks("c1", "c3"),
        Err(Error::InvalidEdit(_))
    ));
}

#[test]
fn adds_an_estimated_word_between_neighbours() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    let word = editor.add_word("c2", 0, "brand").expect("add");
    assert_eq!(word.start_ms, 600);
    assert_eq!(word.end_ms, 700);
    assert!(word.estimated);
    assert_eq!(editor.transcript().chunks[1].words[0].text, "brand");
    editor.transcript().validate().expect("valid");
}

#[test]
fn adds_a_word_at_the_end() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    let word = editor.add_word("c3", 1, "tail").expect("add");
    assert_eq!(word.start_ms, 1400);
    assert_eq!(word.end_ms, 1600);
    editor.transcript().validate().expect("valid");
}

#[test]
fn add_word_rejects_a_touching_gap() {
    let transcript =
        common::transcript(vec![common::chunk("c1", &[("a", 0, 100), ("b", 100, 200)])]);
    let mut editor = Editor::new(transcript).expect("editor");
    assert!(matches!(
        editor.add_word("c1", 1, "x"),
        Err(Error::InvalidEdit(_))
    ));
    assert!(matches!(
        editor.add_word("c1", 3, "x"),
        Err(Error::InvalidEdit(_))
    ));
}

#[test]
fn removes_a_word_and_can_undo_it() {
    let original = common::sample();
    let mut editor = Editor::new(original.clone()).expect("editor");
    let removed = editor.remove_word("c1", 1).expect("remove");
    assert_eq!(removed.text, "world");
    assert_eq!(editor.transcript().chunks[0].words.len(), 1);
    assert!(editor.undo());
    assert_eq!(editor.transcript(), &original);
    assert!(editor.redo());
    assert_eq!(editor.transcript().chunks[0].words.len(), 1);
    assert!(matches!(
        editor.remove_word("c1", 99),
        Err(Error::InvalidEdit(_))
    ));
}

#[test]
fn edits_word_text() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.edit_word_text("c2", 0, "changed").expect("edit");
    assert_eq!(editor.transcript().chunks[1].words[0].text, "changed");
    assert!(editor.transcript().chunks[1].lines.is_none());
    editor.transcript().validate().expect("valid");
}

#[test]
fn find_and_replace_counts_and_respects_case() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    assert_eq!(editor.find_replace("l", "L", true).expect("replace"), 4);
    assert_eq!(
        common::texts(editor.transcript()),
        vec!["heLLo", "worLd", "again", "Last"]
    );

    let mut editor = Editor::new(common::sample()).expect("editor");
    assert_eq!(
        editor
            .find_replace("HELLO", "hi", false)
            .expect("case-insensitive"),
        1
    );
    assert_eq!(common::texts(editor.transcript())[0], "hi");
    assert_eq!(
        editor
            .find_replace("HELLO", "x", true)
            .expect("case-sensitive"),
        0
    );
    assert_eq!(editor.find_replace("", "x", true).expect("empty query"), 0);
}

#[test]
fn find_and_replace_handles_multiple_hits_in_one_word() {
    let transcript = common::transcript(vec![common::chunk("c1", &[("aaa", 0, 100)])]);
    let mut editor = Editor::new(transcript).expect("editor");
    assert_eq!(editor.find_replace("a", "bb", true).expect("replace"), 3);
    assert_eq!(editor.transcript().chunks[0].words[0].text, "bbbbbb");
}

#[test]
fn removes_punctuation() {
    let transcript = common::transcript(vec![common::chunk(
        "c1",
        &[
            ("Hello,", 0, 100),
            ("world!", 120, 220),
            ("it's", 240, 340),
            ("fine", 360, 460),
        ],
    )]);
    let mut editor = Editor::new(transcript).expect("editor");
    assert_eq!(editor.remove_punctuation().expect("strip"), 3);
    assert_eq!(
        common::texts(editor.transcript()),
        vec!["Hello", "world", "its", "fine"]
    );
}

#[test]
fn hides_shows_locks_and_unlocks() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.hide_chunk("c1").expect("hide");
    assert!(editor.transcript().chunks[0].hidden);
    editor.show_chunk("c1").expect("show");
    assert!(!editor.transcript().chunks[0].hidden);
    editor.lock_chunk("c2").expect("lock");
    assert!(editor.transcript().chunks[1].locked);
    editor.unlock_chunk("c2").expect("unlock");
    assert!(!editor.transcript().chunks[1].locked);
    assert!(matches!(
        editor.hide_chunk("missing"),
        Err(Error::UnknownChunk(_))
    ));
}

#[test]
fn merges_nearby_captions() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    let merged = editor.merge_nearby(None).expect("merge");
    assert_eq!(merged, 2);
    assert_eq!(editor.transcript().chunks.len(), 1);
    assert_eq!(editor.transcript().chunks[0].words.len(), 4);
    editor.transcript().validate().expect("valid");
}

#[test]
fn merge_nearby_respects_the_gap() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    assert_eq!(editor.merge_nearby(Some(50)).expect("merge"), 0);
    assert_eq!(editor.transcript().chunks.len(), 3);
}

#[test]
fn merge_nearby_skips_locked_chunks() {
    let mut transcript = common::sample();
    transcript.chunks[2].locked = true;
    let mut editor = Editor::new(transcript).expect("editor");
    assert_eq!(editor.merge_nearby(None).expect("merge"), 1);
    assert_eq!(editor.transcript().chunks.len(), 2);
    assert!(editor.transcript().chunks[1].locked);
}

#[test]
fn hand_edits_are_locked() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    let split_id = editor.split_chunk("c1", 1).expect("split");
    assert!(editor.transcript().chunks[0].locked);
    assert!(editor.transcript().chunks[1].locked);
    assert_eq!(editor.transcript().chunks[1].id, split_id);
    editor.join_chunks(&split_id, "c2").expect("join");
    assert!(editor.transcript().chunks[1].locked);

    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.edit_word_text("c3", 0, "changed").expect("edit");
    assert!(editor.transcript().chunks[2].locked);

    let mut editor = Editor::new(common::sample()).expect("editor");
    editor
        .find_replace("again", "again", true)
        .expect("replace");
    assert!(editor.transcript().chunks[1].locked);

    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.add_word("c3", 1, "tail").expect("add");
    assert!(editor.transcript().chunks[2].locked);

    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.merge_nearby(None).expect("merge");
    assert!(editor.transcript().chunks[0].locked);

    let punctuated = common::transcript(vec![common::chunk(
        "c1",
        &[("hello,", 0, 100), ("world!", 120, 220)],
    )]);
    let mut editor = Editor::new(punctuated).expect("editor");
    editor.remove_punctuation().expect("punctuation");
    assert!(editor.transcript().chunks[0].locked);
}

#[test]
fn edit_word_text_undo_restores_lines() {
    let mut chunk = common::chunk("c1", &[("a", 0, 100), ("b", 120, 220)]);
    chunk.lines = Some(vec![vec!["a".to_string()], vec!["b".to_string()]]);
    let original = common::transcript(vec![chunk]);
    let mut editor = Editor::new(original.clone()).expect("editor");
    editor.edit_word_text("c1", 0, "changed").expect("edit");
    assert!(editor.transcript().chunks[0].lines.is_none());
    assert!(editor.undo());
    assert_eq!(editor.transcript(), &original);
    assert_eq!(
        editor.transcript().chunks[0].lines,
        original.chunks[0].lines
    );
}

#[test]
fn structural_edits_undo_and_redo_exactly() {
    let original = common::sample();
    let mut editor = Editor::new(original.clone()).expect("editor");
    let split_id = editor.split_chunk("c1", 1).expect("split");
    editor.join_chunks(&split_id, "c2").expect("join");
    // Hand edits are locked, so the merge must not touch them.
    assert_eq!(editor.merge_nearby(Some(500)).expect("merge"), 0);
    let final_state = editor.transcript().clone();
    assert!(editor.undo());
    assert!(editor.undo());
    assert!(!editor.undo());
    assert_eq!(editor.transcript(), &original);
    while editor.redo() {}
    assert_eq!(editor.transcript(), &final_state);
    editor.transcript().validate().expect("valid");
}

#[test]
fn undo_and_redo_report_availability() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    assert!(!editor.can_undo());
    assert!(!editor.can_redo());
    editor.edit_word_text("c1", 0, "x").expect("edit");
    assert!(editor.can_undo());
    assert!(!editor.can_redo());
    assert!(editor.undo());
    assert!(!editor.can_undo());
    assert!(editor.can_redo());
    assert!(editor.redo());
    assert!(editor.can_undo());
    assert!(!editor.redo());
}

#[test]
fn keeps_at_least_two_hundred_undo_steps() {
    let original = common::sample();
    let mut editor = Editor::new(original.clone()).expect("editor");
    for step in 0..HISTORY_LIMIT + 10 {
        editor
            .edit_word_text("c1", 0, format!("word{step}"))
            .expect("edit");
    }
    let mut undone = 0;
    while editor.undo() {
        undone += 1;
    }
    assert_eq!(undone, HISTORY_LIMIT);
    // The oldest ten edits were evicted, so the state is the one after the
    // first ten edits, not the original.
    assert_ne!(editor.transcript(), &original);
    assert_eq!(editor.transcript().chunks[0].words[0].text, "word9");
}

#[test]
fn redo_is_cleared_by_a_new_edit() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.edit_word_text("c1", 0, "one").expect("edit");
    assert!(editor.undo());
    assert!(editor.can_redo());
    editor.edit_word_text("c1", 0, "two").expect("edit");
    assert!(!editor.can_redo());
    assert_eq!(editor.transcript().chunks[0].words[0].text, "two");
}

#[derive(Debug, Clone)]
enum Op {
    Edit(usize, usize, usize),
    Split(usize, usize),
    Join(usize),
    Add(usize, usize),
    Remove(usize, usize),
    Replace(usize, bool),
    Punctuate,
    Hide(usize),
    Lock(usize),
    Merge(u64),
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..8, 0usize..8, 0usize..4).prop_map(|(a, b, c)| Op::Edit(a, b, c)),
        (0usize..8, 0usize..8).prop_map(|(a, b)| Op::Split(a, b)),
        (0usize..8,).prop_map(|(a,)| Op::Join(a)),
        (0usize..8, 0usize..8).prop_map(|(a, b)| Op::Add(a, b)),
        (0usize..8, 0usize..8).prop_map(|(a, b)| Op::Remove(a, b)),
        (0usize..3, any::<bool>()).prop_map(|(a, b)| Op::Replace(a, b)),
        Just(Op::Punctuate),
        (0usize..8,).prop_map(|(a,)| Op::Hide(a)),
        (0usize..8,).prop_map(|(a,)| Op::Lock(a)),
        (0u64..600).prop_map(Op::Merge),
    ]
}

fn apply(editor: &mut Editor, op: Op) {
    let chunk_count = editor.transcript().chunks.len();
    let result = match op {
        Op::Edit(chunk, word, text) => {
            if chunk_count == 0 {
                return;
            }
            let chunk_index = chunk % chunk_count;
            let id = editor.transcript().chunks[chunk_index].id.clone();
            let len = editor.transcript().chunks[chunk_index].words.len();
            if len == 0 {
                return;
            }
            let texts = ["a", "hello", "x y", ""];
            editor
                .edit_word_text(&id, word % len, texts[text % texts.len()])
                .map(|_| ())
        }
        Op::Split(chunk, word) => {
            if chunk_count == 0 {
                return;
            }
            let chunk_index = chunk % chunk_count;
            let id = editor.transcript().chunks[chunk_index].id.clone();
            let len = editor.transcript().chunks[chunk_index].words.len();
            if len < 2 {
                return;
            }
            editor.split_chunk(&id, 1 + word % (len - 1)).map(|_| ())
        }
        Op::Join(left) => {
            if chunk_count < 2 {
                return;
            }
            let left = left % (chunk_count - 1);
            let left_id = editor.transcript().chunks[left].id.clone();
            let right_id = editor.transcript().chunks[left + 1].id.clone();
            editor.join_chunks(&left_id, &right_id)
        }
        Op::Add(chunk, index) => {
            if chunk_count == 0 {
                return;
            }
            let chunk_index = chunk % chunk_count;
            let id = editor.transcript().chunks[chunk_index].id.clone();
            let len = editor.transcript().chunks[chunk_index].words.len();
            editor.add_word(&id, index % (len + 1), "new").map(|_| ())
        }
        Op::Remove(chunk, word) => {
            if chunk_count == 0 {
                return;
            }
            let chunk_index = chunk % chunk_count;
            let id = editor.transcript().chunks[chunk_index].id.clone();
            let len = editor.transcript().chunks[chunk_index].words.len();
            if len == 0 {
                return;
            }
            editor.remove_word(&id, word % len).map(|_| ())
        }
        Op::Replace(which, match_case) => {
            let queries = ["a", "e", "l"];
            editor
                .find_replace(queries[which % queries.len()], "X", match_case)
                .map(|_| ())
        }
        Op::Punctuate => editor.remove_punctuation().map(|_| ()),
        Op::Hide(chunk) => {
            if chunk_count == 0 {
                return;
            }
            let id = editor.transcript().chunks[chunk % chunk_count].id.clone();
            editor.set_hidden(&id, true)
        }
        Op::Lock(chunk) => {
            if chunk_count == 0 {
                return;
            }
            let id = editor.transcript().chunks[chunk % chunk_count].id.clone();
            editor.set_locked(&id, true)
        }
        Op::Merge(gap) => editor.merge_nearby(Some(gap)).map(|_| ()),
    };
    let _ = result;
}

proptest! {
    #[test]
    fn random_edits_stay_valid_and_undo_and_redo_exactly(
        ops in prop::collection::vec(op_strategy(), 1..40)
    ) {
        let original = common::sample();
        let mut editor = Editor::new(original.clone()).expect("editor");
        for op in ops {
            apply(&mut editor, op);
            prop_assert!(editor.transcript().validate().is_ok());
            prop_assert!(editor.undo_len() <= HISTORY_LIMIT);
        }
        let final_state = editor.transcript().clone();
        let mut undone = 0;
        while editor.undo() {
            undone += 1;
            prop_assert!(editor.transcript().validate().is_ok());
        }
        prop_assert_eq!(editor.transcript(), &original);
        prop_assert!(undone <= HISTORY_LIMIT);
        while editor.redo() {
            prop_assert!(editor.transcript().validate().is_ok());
        }
        prop_assert_eq!(editor.transcript(), &final_state);
    }

    #[test]
    fn srt_round_trips_even_word_timings(
        chunk_count in 1usize..5,
        word_counts in prop::collection::vec(1usize..6, 1..5),
        durations in prop::collection::vec(100u64..1200, 1..5),
    ) {
        let mut chunks = Vec::new();
        let mut start = 0u64;
        for index in 0..chunk_count {
            let count = word_counts[index % word_counts.len()] as u64;
            let duration = durations[index % durations.len()];
            let words: Vec<core_captions::Word> = (0..count)
                .map(|word| {
                    let offset = duration * word / count;
                    let next = duration * (word + 1) / count;
                    core_captions::Word::new(
                        format!("w{word}"),
                        start + offset,
                        start + next,
                        true,
                    )
                })
                .collect();
            chunks.push(Chunk::new(format!("srt-{}", index + 1), words));
            start += duration + 50;
        }
        let transcript: Transcript = common::transcript(chunks);
        let srt = core_captions::write_srt(&transcript).expect("write");
        let parsed = common::transcript(core_captions::parse_srt(srt.as_bytes()).expect("parse"));
        prop_assert_eq!(parsed.chunks, transcript.chunks);
    }
}

#[test]
fn deletes_a_chunk_and_undoes_exactly() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    let original = editor.transcript().clone();
    let removed = editor.delete_chunk("c1").expect("delete");
    assert_eq!(removed.id, "c1");
    assert!(editor
        .transcript()
        .chunks
        .iter()
        .all(|chunk| chunk.id != "c1"));
    assert!(editor.undo());
    assert_eq!(editor.transcript(), &original);
    assert!(matches!(
        editor.delete_chunk("missing"),
        Err(Error::UnknownChunk(_))
    ));
}

#[test]
fn rename_is_metadata_and_not_an_undo_step() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.rename("  New name  ").expect("rename");
    assert_eq!(editor.transcript().name, "New name");
    assert!(!editor.can_undo());
    assert!(editor.rename("  ").is_err());
}

#[test]
fn hidden_chunks_are_barriers_for_merge_and_join() {
    let mut hidden = common::chunk("c2", &[("secret", 100, 200)]);
    hidden.hidden = true;
    let transcript = common::transcript(vec![
        common::chunk("c1", &[("a", 0, 100)]),
        hidden,
        common::chunk("c3", &[("b", 200, 300)]),
    ]);
    let mut editor = Editor::new(transcript).expect("editor");
    assert_eq!(editor.merge_nearby(Some(500)).expect("merge"), 0);
    assert_eq!(editor.transcript().chunks.len(), 3);
    assert!(editor.transcript().chunks[1].hidden);
    assert!(matches!(
        editor.join_chunks("c1", "c2"),
        Err(Error::InvalidEdit(_))
    ));
}

#[test]
fn add_and_remove_word_clear_display_times() {
    let mut chunk = common::chunk("c1", &[("a", 0, 200), ("b", 220, 400)]);
    chunk.display_start_ms = Some(0);
    chunk.display_end_ms = Some(400);
    let mut editor = Editor::new(common::transcript(vec![chunk])).expect("editor");
    editor.add_word("c1", 1, "new").expect("add");
    let chunk = &editor.transcript().chunks[0];
    assert!(chunk.display_start_ms.is_none());
    assert!(chunk.display_end_ms.is_none());
    editor.edit_word_text("c1", 0, "changed").expect("edit");
    assert!(editor.transcript().chunks[0].display_start_ms.is_none());
    editor.remove_word("c1", 0).expect("remove");
    assert!(editor.transcript().chunks[0].display_start_ms.is_none());
}

#[test]
fn srt_export_follows_added_and_removed_words() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.add_word("c1", 1, "inserted").expect("add");
    let with_word = core_captions::write_srt(editor.transcript()).expect("write");
    assert!(with_word.contains("inserted"));
    assert!(with_word.contains("hello inserted world"));
    editor.remove_word("c1", 1).expect("remove");
    let without_word = core_captions::write_srt(editor.transcript()).expect("write");
    assert!(!without_word.contains("inserted"));
    assert!(without_word.contains("hello world"));
}

#[test]
fn removing_the_last_word_deletes_the_chunk_and_undo_restores_it() {
    let mut editor = Editor::new(common::transcript(vec![
        common::chunk("c1", &[("only", 0, 200)]),
        common::chunk("c2", &[("keep", 300, 500)]),
    ]))
    .expect("editor");
    editor.remove_word("c1", 0).expect("remove");
    assert_eq!(editor.transcript().chunks.len(), 1);
    assert_eq!(editor.transcript().chunks[0].id, "c2");
    assert!(editor.undo());
    assert_eq!(editor.transcript().chunks.len(), 2);
    assert_eq!(editor.transcript().chunks[0].id, "c1");
    editor.transcript().validate().expect("valid");
}

#[test]
fn editing_a_word_with_its_own_text_is_not_an_undo_step() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.edit_word_text("c1", 0, "hello").expect("no-op");
    assert!(!editor.can_undo());
}
