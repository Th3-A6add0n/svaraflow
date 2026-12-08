//! Word timing from sentence-piece tokens, with smoothing.
//!
//! Engines return sentence-piece tokens, not words. Tokens whose text starts
//! with a space begin a word; punctuation and continuation pieces join the
//! current word. Timings are moved to the global timeline and smoothed so a
//! word has positive length, words never overlap and starts never go
//! backwards.

use core_captions::Word;
use serde::{Deserialize, Serialize};

use crate::types::WindowResult;

/// Counts of timing defects in a word list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingInvariants {
    /// Words with `end_ms <= start_ms`.
    pub zero_length: usize,
    /// Adjacent words where the earlier end is after the later start.
    pub overlaps: usize,
    /// Adjacent words where the later start is before the earlier start.
    pub backwards: usize,
}

impl TimingInvariants {
    /// True when no defect was found.
    pub fn is_clean(&self) -> bool {
        self.zero_length == 0 && self.overlaps == 0 && self.backwards == 0
    }
}

/// Group tokens into words and smooth their timings onto the global timeline.
///
/// `offset_ms` is the start of the window on the timeline; token times are
/// window-relative. `window_duration_ms` bounds every returned word.
pub fn words_from_result(
    result: &WindowResult,
    offset_ms: u64,
    window_duration_ms: u64,
) -> Vec<Word> {
    let window_end = offset_ms.saturating_add(window_duration_ms.max(1));
    let mut words: Vec<Word> = Vec::new();
    let mut current: Option<Word> = None;

    for segment in &result.segments {
        if let Some(word) = current.take() {
            push_word(&mut words, word, window_end);
        }
        for token in &segment.tokens {
            let text = token.text.trim();
            if text.is_empty() {
                continue;
            }
            let starts_word = token.text.starts_with(' ');
            let token_is_word = text.chars().any(char::is_alphanumeric);
            let current_is_punctuation = current
                .as_ref()
                .is_some_and(|word| !word.text.chars().any(char::is_alphanumeric));
            let start_new =
                starts_word && token_is_word && current.is_some() && !current_is_punctuation;
            if start_new {
                if let Some(word) = current.take() {
                    push_word(&mut words, word, window_end);
                }
            }
            match current.as_mut() {
                Some(word) => {
                    if starts_word && token_is_word {
                        word.text.push(' ');
                    }
                    word.text.push_str(text);
                    word.end_ms = word.end_ms.max(token.end_ms.saturating_add(offset_ms));
                    if let Some(confidence) = word.confidence {
                        word.confidence = Some(confidence.min(token.probability));
                    }
                }
                None => {
                    current = Some(Word {
                        text: text.to_string(),
                        start_ms: token.start_ms.saturating_add(offset_ms),
                        end_ms: token.end_ms.saturating_add(offset_ms),
                        estimated: false,
                        confidence: Some(token.probability),
                    });
                }
            }
        }
    }
    if let Some(word) = current.take() {
        push_word(&mut words, word, window_end);
    }

    smooth(&mut words, offset_ms, window_end);
    words
}

fn push_word(out: &mut Vec<Word>, mut word: Word, window_end: u64) {
    word.text = word.text.trim().to_string();
    if word.text.is_empty() || word.start_ms >= window_end {
        return;
    }
    word.end_ms = word.end_ms.min(window_end).max(word.start_ms + 1);
    out.push(word);
}

fn smooth(words: &mut Vec<Word>, window_start: u64, window_end: u64) {
    let mut cursor = window_start;
    let mut kept = Vec::with_capacity(words.len());
    for mut word in words.drain(..) {
        if word.start_ms < cursor {
            word.start_ms = cursor;
        }
        if word.start_ms >= window_end {
            continue;
        }
        if word.end_ms <= word.start_ms {
            word.end_ms = word.start_ms.saturating_add(1);
        }
        if word.end_ms > window_end {
            word.end_ms = window_end;
        }
        if word.end_ms <= word.start_ms {
            continue;
        }
        cursor = word.end_ms;
        kept.push(word);
    }
    *words = kept;
}

/// Count zero-length words, overlaps and backwards starts.
pub fn timing_invariants(words: &[Word]) -> TimingInvariants {
    let mut report = TimingInvariants::default();
    for word in words {
        if word.end_ms <= word.start_ms {
            report.zero_length += 1;
        }
    }
    for pair in words.windows(2) {
        if pair[0].end_ms > pair[1].start_ms {
            report.overlaps += 1;
        }
        if pair[1].start_ms < pair[0].start_ms {
            report.backwards += 1;
        }
    }
    report
}
