//! Transcript type and validation tests.

mod common;

use core_captions::{Chunk, Transcript, TranscriptSource, Word};

#[test]
fn sample_transcript_is_valid() {
    common::sample().validate().expect("valid");
}

#[test]
fn rejects_zero_length_words() {
    let transcript = common::transcript(vec![common::chunk("c1", &[("a", 100, 100)])]);
    assert!(transcript.validate().is_err());
}

#[test]
fn rejects_overlapping_words_in_a_chunk() {
    let transcript =
        common::transcript(vec![common::chunk("c1", &[("a", 0, 200), ("b", 150, 300)])]);
    assert!(transcript.validate().is_err());
}

#[test]
fn rejects_overlap_across_chunks() {
    let transcript = common::transcript(vec![
        common::chunk("c1", &[("a", 0, 300)]),
        common::chunk("c2", &[("b", 250, 500)]),
    ]);
    assert!(transcript.validate().is_err());
}

#[test]
fn allows_adjacent_words() {
    let transcript =
        common::transcript(vec![common::chunk("c1", &[("a", 0, 200), ("b", 200, 400)])]);
    transcript.validate().expect("adjacent words are fine");
}

#[test]
fn rejects_duplicate_chunk_ids() {
    let transcript = common::transcript(vec![
        common::chunk("same", &[("a", 0, 100)]),
        common::chunk("same", &[("b", 200, 300)]),
    ]);
    assert!(transcript.validate().is_err());
}

#[test]
fn rejects_empty_chunk_ids() {
    let transcript = common::transcript(vec![common::chunk("", &[("a", 0, 100)])]);
    assert!(transcript.validate().is_err());
}

#[test]
fn allows_empty_chunks() {
    let transcript = common::transcript(vec![
        Chunk::new("empty", Vec::new()),
        common::chunk("c1", &[("a", 0, 100)]),
    ]);
    transcript.validate().expect("empty chunks are allowed");
}

#[test]
fn guard_events_serialise_in_camel_case() {
    let event = core_captions::GuardEvent {
        window_start_ms: 1_234,
        action: "re-decode".to_string(),
    };
    let value = serde_json::to_value(&event).expect("serialize");
    assert_eq!(value["windowStartMs"], 1_234);
    assert_eq!(value["action"], "re-decode");
    let parsed: core_captions::GuardEvent = serde_json::from_value(value).expect("parse");
    assert_eq!(parsed, event);

    let mut transcript = common::sample();
    transcript.guard_events.push(event);
    let text = serde_json::to_string(&transcript).expect("serialize transcript");
    let parsed: Transcript = serde_json::from_str(&text).expect("parse transcript");
    assert_eq!(transcript, parsed);
}

#[test]
fn display_times_must_be_complete_and_ordered() {
    let mut transcript = common::transcript(vec![common::chunk("c1", &[("a", 0, 100)])]);
    transcript.chunks[0].display_start_ms = Some(0);
    transcript.chunks[0].display_end_ms = Some(90);
    transcript.validate().expect("ordered display times");

    transcript.chunks[0].display_end_ms = Some(0);
    assert!(transcript.validate().is_err());

    transcript.chunks[0].display_end_ms = None;
    assert!(transcript.validate().is_err());
}

#[test]
fn serialises_with_camel_case() {
    let transcript = common::sample();
    let value = serde_json::to_value(&transcript).expect("serialize");
    assert_eq!(value["source"], "generated");
    assert_eq!(value["createdAt"], "2026-12-08T00:00:00Z");
    assert_eq!(value["guardEvents"], serde_json::json!([]));
    assert_eq!(value["chunks"][0]["words"][0]["startMs"], 0);
    // `lines` and `confidence` are omitted when absent.
    assert!(value["chunks"][0].get("lines").is_none());
    assert!(value["chunks"][0]["words"][0].get("confidence").is_none());
}

#[test]
fn round_trips_json() {
    let transcript = common::sample();
    let text = serde_json::to_string(&transcript).expect("serialize");
    let parsed: Transcript = serde_json::from_str(&text).expect("parse");
    assert_eq!(transcript, parsed);
}

#[test]
fn word_and_chunk_accessors() {
    let word = Word::new("x", 10, 20, true);
    assert_eq!(word.start_ms, 10);
    assert!(word.estimated);
    let chunk = Chunk::new("c", vec![word]);
    assert_eq!(chunk.start_ms(), Some(10));
    assert_eq!(chunk.end_ms(), Some(20));
    assert!(!chunk.hidden);
    assert!(!chunk.locked);
    let empty = Chunk::new("e", Vec::new());
    assert_eq!(empty.start_ms(), None);
    assert_eq!(empty.end_ms(), None);
}

#[test]
fn source_variants_serialise_as_expected() {
    assert_eq!(
        serde_json::to_string(&TranscriptSource::Srt).expect("serialize"),
        "\"srt\""
    );
    assert_eq!(
        serde_json::to_string(&TranscriptSource::Generated).expect("serialize"),
        "\"generated\""
    );
}
