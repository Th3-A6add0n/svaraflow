//! Word grouping, timeline mapping and timing smoothing.

use core_stt::{timing_invariants, words_from_result, Segment, Token, WindowResult};

fn token(text: &str, start_ms: u64, end_ms: u64) -> Token {
    Token {
        text: text.to_string(),
        start_ms,
        end_ms,
        probability: 0.9,
        id: 1,
    }
}

fn result(tokens: Vec<Token>) -> WindowResult {
    WindowResult {
        segments: vec![Segment {
            start_ms: 0,
            end_ms: 3000,
            text: "hello".to_string(),
            no_speech_probability: None,
            tokens,
        }],
        language: None,
        duration_ms: 3000,
    }
}

#[test]
fn tokens_group_into_words_and_keep_punctuation() {
    let words = words_from_result(
        &result(vec![
            token(" Hello", 0, 400),
            token(" world", 400, 800),
            token(".", 800, 800),
            token(" again", 1000, 1500),
        ]),
        0,
        3000,
    );
    assert_eq!(words.len(), 3);
    assert_eq!(words[0].text, "Hello");
    assert_eq!(words[0].start_ms, 0);
    assert_eq!(words[0].end_ms, 400);
    assert_eq!(words[1].text, "world.");
    assert_eq!(words[1].start_ms, 400);
    assert_eq!(words[2].text, "again");
    assert_eq!(words[2].start_ms, 1000);
    assert_eq!(words[2].end_ms, 1500);
    assert!(!words[0].estimated);
}

#[test]
fn punctuation_with_a_leading_space_joins_the_previous_word() {
    let words = words_from_result(
        &result(vec![token(" Hello", 0, 400), token(" !", 400, 400)]),
        0,
        1000,
    );
    assert_eq!(words.len(), 1);
    assert_eq!(words[0].text, "Hello!");
}

#[test]
fn words_do_not_merge_across_segment_boundaries() {
    let result = WindowResult {
        segments: vec![
            Segment {
                start_ms: 0,
                end_ms: 500,
                text: "Hello".to_string(),
                no_speech_probability: None,
                tokens: vec![token("Hello", 0, 500)],
            },
            Segment {
                start_ms: 600,
                end_ms: 1000,
                text: "world".to_string(),
                no_speech_probability: None,
                tokens: vec![token("world", 600, 1000)],
            },
        ],
        language: None,
        duration_ms: 1000,
    };
    let words = words_from_result(&result, 0, 1000);
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].text, "Hello");
    assert_eq!(words[1].text, "world");
}

#[test]
fn word_times_map_to_the_global_timeline() {
    let words = words_from_result(
        &result(vec![token(" Hello", 100, 500), token(" world", 600, 900)]),
        10_000,
        3000,
    );
    assert_eq!(words[0].start_ms, 10_100);
    assert_eq!(words[0].end_ms, 10_500);
    assert_eq!(words[1].start_ms, 10_600);
    assert_eq!(words[1].end_ms, 10_900);
}

#[test]
fn smoothing_removes_zero_lengths_overlaps_and_backwards_starts() {
    let words = words_from_result(
        &result(vec![
            token(" one", 800, 800),
            token(" two", 700, 900),
            token(" three", 400, 450),
            token(" four", 2000, 1900),
        ]),
        0,
        3000,
    );
    let report = timing_invariants(&words);
    assert_eq!(report.zero_length, 0, "{report:?}");
    assert_eq!(report.overlaps, 0, "{report:?}");
    assert_eq!(report.backwards, 0, "{report:?}");
    assert!(words
        .windows(2)
        .all(|pair| pair[0].end_ms <= pair[1].start_ms));
    assert!(words
        .windows(2)
        .all(|pair| pair[0].start_ms <= pair[1].start_ms));
}

#[test]
fn an_empty_result_has_no_words() {
    assert!(words_from_result(&WindowResult::default(), 0, 0).is_empty());
    let report = timing_invariants(&[]);
    assert!(report.is_clean());
}

#[test]
fn words_are_clamped_to_the_window() {
    let words = words_from_result(&result(vec![token(" Hello", 2900, 5000)]), 0, 3000);
    assert_eq!(words[0].start_ms, 2900);
    assert_eq!(words[0].end_ms, 3000);
}
