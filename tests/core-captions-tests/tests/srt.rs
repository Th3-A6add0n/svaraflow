//! SRT import and export tests.

mod common;

use core_captions::{
    parse_srt, transcript_from_srt, write_srt, Transcript, TranscriptSource, Word,
};

const SIMPLE: &str =
    "1\n00:00:01,000 --> 00:00:02,000\nhello world\n\n2\n00:00:03,500 --> 00:00:04,250\nagain\n";

#[test]
fn parses_a_simple_file() {
    let chunks = parse_srt(SIMPLE.as_bytes()).expect("parse");
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].id, "srt-1");
    assert_eq!(chunks[0].words[0].text, "hello");
    assert_eq!(chunks[0].words[0].start_ms, 1000);
    assert_eq!(chunks[0].words[0].end_ms, 1500);
    assert!(chunks[0].words[0].estimated);
    assert_eq!(chunks[0].words[1].start_ms, 1500);
    assert_eq!(chunks[0].words[1].end_ms, 2000);
    assert_eq!(chunks[1].words[0].text, "again");
    assert_eq!(chunks[1].words[0].start_ms, 3500);
    assert_eq!(chunks[1].words[0].end_ms, 4250);
}

#[test]
fn accepts_bom_and_crlf() {
    let text = SIMPLE.replace('\n', "\r\n");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(text.as_bytes());
    let chunks = parse_srt(&bytes).expect("parse BOM and CRLF");
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].words.len(), 2);
}

#[test]
fn accepts_multiline_cue_text() {
    let text = "1\n00:00:00,000 --> 00:00:02,000\nfirst line\nsecond line\nthird\n";
    let chunks = parse_srt(text.as_bytes()).expect("parse");
    assert_eq!(chunks.len(), 1);
    let words: Vec<&str> = chunks[0]
        .words
        .iter()
        .map(|word| word.text.as_str())
        .collect();
    assert_eq!(words, vec!["first", "line", "second", "line", "third"]);
    assert_eq!(chunks[0].start_ms(), Some(0));
    assert_eq!(chunks[0].end_ms(), Some(2000));
}

#[test]
fn accepts_a_dot_millisecond_separator() {
    let text = "1\n00:00:00.500 --> 00:00:01.000\nx\n";
    let chunks = parse_srt(text.as_bytes()).expect("parse");
    assert_eq!(chunks[0].words[0].start_ms, 500);
}

#[test]
fn accepts_missing_cue_numbers() {
    let text = "00:00:00,000 --> 00:00:01,000\nx\n";
    let chunks = parse_srt(text.as_bytes()).expect("parse");
    assert_eq!(chunks.len(), 1);
}

#[test]
fn skips_empty_cues() {
    let text = "1\n00:00:00,000 --> 00:00:01,000\n\n2\n00:00:02,000 --> 00:00:03,000\nx\n";
    let chunks = parse_srt(text.as_bytes()).expect("parse");
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].words[0].text, "x");
}

#[test]
fn reports_a_malformed_timestamp_with_its_line() {
    let text = "1\n00:00:01,00 --> 00:00:02,000\nx\n";
    match parse_srt(text.as_bytes()) {
        Err(core_captions::Error::Srt { line, .. }) => assert_eq!(line, 2),
        other => panic!("expected SRT line error, got {other:?}"),
    }
}

#[test]
fn reports_an_end_before_its_start() {
    let text = "1\n00:00:03,000 --> 00:00:02,000\nx\n";
    match parse_srt(text.as_bytes()) {
        Err(core_captions::Error::Srt { line, .. }) => assert_eq!(line, 2),
        other => panic!("expected SRT line error, got {other:?}"),
    }
    let text = "1\n00:00:02,000 --> 00:00:02,000\nx\n";
    assert!(matches!(
        parse_srt(text.as_bytes()),
        Err(core_captions::Error::Srt { .. })
    ));
}

#[test]
fn reports_a_malformed_end_timestamp_with_its_line() {
    let text = "1\n00:00:01,000 --> 00:00:02,00\nx\n";
    match parse_srt(text.as_bytes()) {
        Err(core_captions::Error::Srt { line, .. }) => assert_eq!(line, 2),
        other => panic!("expected SRT line error, got {other:?}"),
    }
}

#[test]
fn a_huge_timestamp_is_an_error_not_a_panic() {
    let text = "1\n999999999999999999:00:00,000 --> 999999999999999999:00:01,000\nx\n";
    match parse_srt(text.as_bytes()) {
        Err(core_captions::Error::Srt { line, .. }) => assert_eq!(line, 2),
        other => panic!("expected an overflow error, got {other:?}"),
    }
}

#[test]
fn a_large_but_representable_cue_does_not_overflow_during_spreading() {
    let text = "1\n5000000000:00:00,000 --> 5000000000:00:01,000\na b c\n";
    let chunks = parse_srt(text.as_bytes()).expect("parse large cue");
    assert_eq!(chunks[0].words.len(), 3);
    for pair in chunks[0].words.windows(2) {
        assert!(pair[0].end_ms <= pair[1].start_ms);
    }
}

#[test]
fn uneven_word_timings_keep_cue_boundaries_and_text() {
    let transcript = common::transcript(vec![common::chunk(
        "c1",
        &[("hello", 0, 100), ("world", 500, 900)],
    )]);
    let srt = write_srt(&transcript).expect("write");
    let parsed = common::transcript(parse_srt(srt.as_bytes()).expect("parse"));
    assert_eq!(parsed.chunks.len(), 1);
    assert_eq!(parsed.chunks[0].start_ms(), Some(0));
    assert_eq!(parsed.chunks[0].end_ms(), Some(900));
    let texts: Vec<&str> = parsed.chunks[0]
        .words
        .iter()
        .map(|word| word.text.as_str())
        .collect();
    assert_eq!(texts, vec!["hello", "world"]);
}

#[test]
fn reports_a_cue_without_a_timestamp() {
    let text = "1\nnot a timestamp\nx\n";
    match parse_srt(text.as_bytes()) {
        Err(core_captions::Error::Srt { line, .. }) => assert_eq!(line, 1),
        other => panic!("expected SRT line error, got {other:?}"),
    }
}

#[test]
fn reports_a_cue_too_short_for_its_words() {
    let text = "1\n00:00:00,000 --> 00:00:00,001\na b c\n";
    assert!(matches!(
        parse_srt(text.as_bytes()),
        Err(core_captions::Error::Srt { .. })
    ));
}

#[test]
fn rejects_non_utf8_input() {
    let bytes = [0xFF, 0xFE, 0x00];
    match parse_srt(&bytes) {
        Err(core_captions::Error::Srt { line, .. }) => assert_eq!(line, 0),
        other => panic!("expected SRT error, got {other:?}"),
    }
}

#[test]
fn empty_input_is_an_empty_list() {
    assert!(parse_srt(b"").expect("empty").is_empty());
    assert!(parse_srt(b"  \n\n").expect("blank").is_empty());
}

#[test]
fn imports_into_a_transcript() {
    let transcript = transcript_from_srt("id", "name", "2026-12-08T00:00:00Z", SIMPLE.as_bytes())
        .expect("import");
    assert_eq!(transcript.source, TranscriptSource::Srt);
    assert_eq!(transcript.language, "unknown");
    assert_eq!(transcript.pack, "");
    assert_eq!(transcript.chunks.len(), 2);
    assert_eq!(transcript.created_at, "2026-12-08T00:00:00Z");
    transcript.validate().expect("valid");
}

#[test]
fn writes_visible_chunks_and_skips_hidden_ones() {
    let mut transcript = common::sample();
    transcript.chunks[1].hidden = true;
    let srt = write_srt(&transcript).expect("write");
    assert!(srt.contains("hello world"));
    assert!(!srt.contains("again"));
    assert!(srt.contains("last"));

    let chunks = parse_srt(srt.as_bytes()).expect("re-parse");
    assert_eq!(chunks.len(), 2);
    let words: Vec<&str> = chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .map(|word| word.text.as_str())
        .collect();
    assert_eq!(words, vec!["hello", "world", "last"]);
}

#[test]
fn writes_lines_when_present() {
    let mut transcript = common::sample();
    transcript.chunks[0].lines = Some(vec![vec!["hello".to_string()], vec!["world".to_string()]]);
    let srt = write_srt(&transcript).expect("write");
    assert!(srt.contains("hello\nworld"));
}

#[test]
fn write_then_parse_then_write_is_identical() {
    let transcript = common::sample();
    let first = write_srt(&transcript).expect("first write");
    let chunks = parse_srt(first.as_bytes()).expect("parse");
    let second = write_srt(&common::transcript(chunks)).expect("second write");
    assert_eq!(first, second);
}

#[test]
fn round_trips_even_word_timings() {
    let mut chunks = Vec::new();
    for (chunk_index, (start, end, words)) in
        [(0_u64, 1000_u64, 3_usize), (1500, 2600, 4), (3000, 3300, 1)]
            .into_iter()
            .enumerate()
    {
        let duration = end - start;
        let count = words as u64;
        let words: Vec<Word> = (0..words)
            .map(|index| {
                let offset = duration * index as u64 / count;
                let next = duration * (index as u64 + 1) / count;
                Word::new(format!("w{index}"), start + offset, start + next, true)
            })
            .collect();
        chunks.push(core_captions::Chunk::new(
            format!("srt-{}", chunk_index + 1),
            words,
        ));
    }
    let transcript = common::transcript(chunks);
    let srt = write_srt(&transcript).expect("write");
    let parsed = common::transcript(parse_srt(srt.as_bytes()).expect("parse"));
    assert_eq!(parsed.chunks, transcript.chunks);
}

#[test]
fn writing_an_empty_transcript_returns_an_empty_string() {
    let transcript = Transcript::new(
        "t",
        "t",
        TranscriptSource::Generated,
        "en",
        "",
        "",
        Vec::new(),
    );
    assert_eq!(write_srt(&transcript).expect("write"), "");
}

#[test]
fn invalid_transcripts_are_not_written() {
    let transcript = common::transcript(vec![common::chunk("c", &[("a", 10, 10)])]);
    assert!(write_srt(&transcript).is_err());
}
