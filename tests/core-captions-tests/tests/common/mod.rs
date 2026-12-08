//! Shared transcript builders for the captions tests.

#![allow(dead_code)]

use core_captions::{Chunk, Transcript, TranscriptSource, Word};

pub fn word(text: &str, start: u64, end: u64) -> Word {
    Word::new(text, start, end, false)
}

pub fn chunk(id: &str, words: &[(&str, u64, u64)]) -> Chunk {
    Chunk::new(
        id,
        words
            .iter()
            .map(|(text, start, end)| word(text, *start, *end))
            .collect(),
    )
}

pub fn transcript(chunks: Vec<Chunk>) -> Transcript {
    Transcript::new(
        "t1",
        "Test transcript",
        TranscriptSource::Generated,
        "en",
        "test-pack",
        "2026-12-08T00:00:00Z",
        chunks,
    )
}

/// Three chunks with visible gaps: c1 0-600, c2 700-1000, c3 1100-1400.
pub fn sample() -> Transcript {
    transcript(vec![
        chunk("c1", &[("hello", 0, 300), ("world", 320, 600)]),
        chunk("c2", &[("again", 700, 1000)]),
        chunk("c3", &[("last", 1100, 1400)]),
    ])
}

pub fn texts(transcript: &Transcript) -> Vec<&str> {
    transcript
        .chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .map(|word| word.text.as_str())
        .collect()
}
