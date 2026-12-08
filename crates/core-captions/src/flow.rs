//! Caption flow: break words into captions in the rhythm of speech.

use std::collections::HashSet;

use icu_segmenter::options::WordBreakInvariantOptions;
use icu_segmenter::{WordSegmenter, WordSegmenterBorrowed};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::breakrules::BreakRules;
use crate::error::{Error, Result};
use crate::types::{Chunk, Word};

/// Display width per line for a 9:16 frame.
pub const CHARS_PER_LINE_9_16: usize = 22;
/// Display width per line for a 1:1 frame.
pub const CHARS_PER_LINE_1_1: usize = 28;
/// Display width per line for a 16:9 frame.
pub const CHARS_PER_LINE_16_9: usize = 40;
/// Default vertical gap between lines, as a percentage of the font size.
pub const DEFAULT_LINE_GAP_PCT: f32 = 12.0;
/// Default minimum gap between consecutive captions.
pub const DEFAULT_MIN_GAP_MS: u64 = 80;
/// Default maximum words in one caption.
pub const DEFAULT_MAX_WORDS: usize = 5;
/// Default maximum caption duration.
pub const DEFAULT_MAX_DURATION_MS: u64 = 3_500;
/// Default pause at which a break is a candidate.
pub const DEFAULT_PAUSE_MS: u64 = 200;
/// Default minimum caption duration for a multi-word caption.
pub const DEFAULT_MIN_DURATION_MS: u64 = 300;

/// How captions and lines are broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowStyle {
    /// Break where the speaker pauses or a phrase ends.
    FollowSpeech,
    /// Break greedily at the character limit.
    StrictChars,
}

/// Settings for one re-flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSettings {
    /// Break style.
    pub style: FlowStyle,
    /// Characters (display width) per line.
    pub chars_per_line: usize,
    /// One or two lines.
    pub lines: u8,
    /// Vertical gap between lines, as a percentage of the font size.
    pub line_gap_pct: f32,
    /// Minimum gap between consecutive captions.
    pub min_gap_between_captions_ms: u64,
    /// Maximum words in one caption.
    pub max_words_per_caption: usize,
    /// Maximum caption duration.
    pub max_duration_ms: u64,
    /// A gap this long is a break candidate.
    pub pause_ms: u64,
    /// Optional characters-per-second cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cps: Option<f32>,
    /// Minimum duration for a multi-word caption.
    #[serde(default = "default_min_duration_ms")]
    pub min_duration_ms: u64,
}

fn default_min_duration_ms() -> u64 {
    DEFAULT_MIN_DURATION_MS
}

impl Default for FlowSettings {
    fn default() -> Self {
        Self {
            style: FlowStyle::FollowSpeech,
            chars_per_line: CHARS_PER_LINE_16_9,
            lines: 2,
            line_gap_pct: DEFAULT_LINE_GAP_PCT,
            min_gap_between_captions_ms: DEFAULT_MIN_GAP_MS,
            max_words_per_caption: DEFAULT_MAX_WORDS,
            max_duration_ms: DEFAULT_MAX_DURATION_MS,
            pause_ms: DEFAULT_PAUSE_MS,
            max_cps: Some(20.0),
            min_duration_ms: DEFAULT_MIN_DURATION_MS,
        }
    }
}

impl FlowSettings {
    /// Defaults for a frame aspect ratio. 9:16, 1:1 and 16:9 map to 22, 28
    /// and 40 display columns; anything else uses 16:9.
    pub fn for_aspect(width_px: u32, height_px: u32) -> Self {
        let chars_per_line = if height_px > width_px {
            CHARS_PER_LINE_9_16
        } else if height_px == width_px {
            CHARS_PER_LINE_1_1
        } else {
            CHARS_PER_LINE_16_9
        };
        Self {
            chars_per_line,
            ..Self::default()
        }
    }

    /// Validate ranges that the flow cannot work with.
    pub fn validate(&self) -> Result<()> {
        if self.chars_per_line == 0 || self.chars_per_line > 200 {
            return Err(Error::Invalid(
                "charsPerLine must be between 1 and 200".to_string(),
            ));
        }
        if self.lines != 1 && self.lines != 2 {
            return Err(Error::Invalid("lines must be 1 or 2".to_string()));
        }
        if !self.line_gap_pct.is_finite() || !(0.0..=100.0).contains(&self.line_gap_pct) {
            return Err(Error::Invalid(
                "lineGapPct must be between 0 and 100".to_string(),
            ));
        }
        if self.max_words_per_caption == 0 {
            return Err(Error::Invalid(
                "maxWordsPerCaption must be greater than zero".to_string(),
            ));
        }
        if self.max_duration_ms == 0 {
            return Err(Error::Invalid(
                "maxDurationMs must be greater than zero".to_string(),
            ));
        }
        if self.min_duration_ms > self.max_duration_ms {
            return Err(Error::Invalid(
                "minDurationMs must not exceed maxDurationMs".to_string(),
            ));
        }
        if let Some(max_cps) = self.max_cps {
            if !max_cps.is_finite() || max_cps <= 0.0 {
                return Err(Error::Invalid(
                    "maxCps must be a positive finite number".to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// The result of a re-flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowResult {
    /// Captions in timeline order.
    pub chunks: Vec<Chunk>,
    /// Vertical line gap to pass to the renderer.
    pub line_gap_pct: f32,
    /// Minimum gap that was requested between captions.
    pub min_gap_between_captions_ms: u64,
}

/// Display width of a string in terminal cells.
pub fn display_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Approximate speech weight of a word.
///
/// Latin and Roman Hinglish count vowel groups; Indic scripts and Thai count
/// grapheme clusters (aksharas); CJK counts characters; Arabic counts letters.
pub fn speech_weight(text: &str) -> f32 {
    let mut weight = 0.0_f32;
    let mut latin_run = String::new();
    for grapheme in text.graphemes(true) {
        let character = grapheme.chars().next().unwrap_or(' ');
        if character.is_ascii_alphabetic() || is_latin(character) {
            latin_run.push(character);
            continue;
        }
        if !latin_run.is_empty() {
            weight += latin_vowel_groups(&latin_run);
            latin_run.clear();
        }
        if character.is_alphabetic() {
            weight += 1.0;
        }
    }
    if !latin_run.is_empty() {
        weight += latin_vowel_groups(&latin_run);
    }
    weight.max(if text.chars().any(char::is_alphabetic) {
        1.0
    } else {
        0.0
    })
}

fn is_latin(character: char) -> bool {
    matches!(character, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}')
}

fn latin_vowel_groups(text: &str) -> f32 {
    let mut groups = 0;
    let mut in_vowel = false;
    for character in text.chars().flat_map(char::to_lowercase) {
        let vowel = matches!(character, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
        if vowel && !in_vowel {
            groups += 1;
        }
        in_vowel = vowel;
    }
    groups.max(1) as f32
}

fn is_punctuation_only(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|character| {
            character.is_whitespace()
                || matches!(
                    character,
                    '.' | ','
                        | '!'
                        | '?'
                        | ';'
                        | ':'
                        | '"'
                        | '\''
                        | '…'
                        | '—'
                        | '–'
                        | '-'
                        | '。'
                        | '，'
                        | '！'
                        | '？'
                        | '；'
                        | '：'
                        | '、'
                        | '।'
                        | '॥'
                )
        })
}

fn is_sentence_end(text: &str) -> bool {
    text.trim_end().chars().last().is_some_and(|character| {
        matches!(
            character,
            '.' | '!' | '?' | '؟' | '۔' | '。' | '！' | '？' | '।' | '॥'
        )
    })
}

fn is_clause_end(text: &str) -> bool {
    text.trim_end().chars().last().is_some_and(|character| {
        matches!(
            character,
            ',' | ';' | ':' | '،' | '؛' | '，' | '；' | '：' | '、'
        )
    })
}

fn uses_icu(language: &str) -> bool {
    matches!(language, "zh" | "ja" | "th")
}

fn concatenates_units(language: &str) -> bool {
    uses_icu(language)
}

fn clock_start(word: &Word, offset: u64) -> u64 {
    word.start_ms.saturating_add(offset)
}

fn split_word(word: &Word, parts: &[&str], estimated: bool) -> Vec<Word> {
    if parts.len() <= 1 || word.end_ms <= word.start_ms {
        return vec![word.clone()];
    }
    let total_weight: usize = parts.iter().map(|part| display_width(part).max(1)).sum();
    let duration = word.end_ms - word.start_ms;
    if duration < parts.len() as u64 {
        return vec![word.clone()];
    }
    let mut output = Vec::with_capacity(parts.len());
    let mut consumed = 0_usize;
    for (index, part) in parts.iter().enumerate() {
        let before = duration * consumed as u64 / total_weight as u64;
        consumed += display_width(part).max(1);
        let after = duration * consumed as u64 / total_weight as u64;
        let start = clock_start(word, before);
        let end = if index + 1 == parts.len() {
            word.end_ms
        } else {
            clock_start(word, after)
        };
        output.push(Word::new(
            *part,
            start,
            end.max(start + 1).min(word.end_ms),
            word.estimated || estimated,
        ));
    }
    output
}

fn cjk_units(word: &Word, segmenter: WordSegmenterBorrowed<'static>) -> Vec<Word> {
    let boundaries: Vec<usize> = segmenter.segment_str(&word.text).collect();
    let mut pieces: Vec<String> = Vec::new();
    for window in boundaries.windows(2) {
        let piece = &word.text[window[0]..window[1]];
        if piece.chars().all(char::is_whitespace) {
            continue;
        }
        if is_punctuation_only(piece) {
            // Keep punctuation with the unit it follows: a break before a
            // full stop would look wrong and would split the display unit.
            if let Some(previous) = pieces.last_mut() {
                previous.push_str(piece);
                continue;
            }
        }
        pieces.push(piece.to_string());
    }
    if pieces.len() <= 1 {
        return vec![word.clone()];
    }
    let parts: Vec<&str> = pieces.iter().map(String::as_str).collect();
    split_word(word, &parts, true)
}

fn spaced_units(word: &Word) -> Vec<Word> {
    let parts: Vec<&str> = word.text.split_whitespace().collect();
    if parts.len() <= 1 {
        return vec![word.clone()];
    }
    split_word(word, &parts, true)
}

#[derive(Debug, Clone)]
struct Unit {
    word: Word,
    width: usize,
    weight: f32,
}

fn units_from_words(words: &[Word], language: &str) -> Vec<Unit> {
    let segmenter =
        uses_icu(language).then(|| WordSegmenter::new_auto(WordBreakInvariantOptions::default()));
    let mut output = Vec::new();
    for word in words {
        let parts = match segmenter {
            Some(segmenter) => cjk_units(word, segmenter),
            None => spaced_units(word),
        };
        for part in parts {
            let width = display_width(&part.text);
            let weight = speech_weight(&part.text);
            output.push(Unit {
                word: part,
                width,
                weight,
            });
        }
    }
    output
}

fn line_width(units: &[Unit], language: &str) -> usize {
    if units.is_empty() {
        return 0;
    }
    let words: usize = units.iter().map(|unit| unit.width).sum();
    if concatenates_units(language) {
        words
    } else {
        words + units.len() - 1
    }
}

fn join_line(units: &[Unit], language: &str) -> String {
    if concatenates_units(language) {
        units.iter().map(|unit| unit.word.text.as_str()).collect()
    } else {
        units
            .iter()
            .map(|unit| unit.word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Debug, Clone)]
struct LineSplit {
    lines: Vec<Vec<String>>,
    widths: Vec<usize>,
}

fn split_lines(
    units: &[Unit],
    chars_per_line: usize,
    max_lines: u8,
    language: &str,
    settings: &FlowSettings,
    rules: &BreakRules,
) -> Option<LineSplit> {
    if units.is_empty() {
        return None;
    }
    if max_lines == 1 {
        let width = line_width(units, language);
        if width > chars_per_line && units.len() > 1 {
            return None;
        }
        return Some(LineSplit {
            lines: vec![vec![join_line(units, language)]],
            widths: vec![width],
        });
    }
    let whole = line_width(units, language);
    if whole <= chars_per_line {
        return Some(LineSplit {
            lines: vec![vec![join_line(units, language)]],
            widths: vec![whole],
        });
    }
    if units.len() == 1 {
        // A single unit cannot be split without breaking a word.
        return Some(LineSplit {
            lines: vec![vec![units[0].word.text.clone()]],
            widths: vec![units[0].width],
        });
    }

    let mut best: Option<(f64, usize, usize, usize)> = None;
    for split in 1..units.len() {
        // The dependent-word rules that govern caption breaks also govern a
        // line break inside a caption. A candidate that would end or start a
        // line on a forbidden word is not usable.
        if rules.blocks_line_end(&units[split - 1].word.text)
            || rules.blocks_line_start(&units[split].word.text)
        {
            continue;
        }
        let first_width = line_width(&units[..split], language);
        let second_width = line_width(&units[split..], language);
        if first_width > chars_per_line || second_width > chars_per_line {
            continue;
        }
        let balance = (first_width as f64 - second_width as f64).abs();
        let top_penalty = if first_width <= second_width {
            0.0
        } else {
            0.5
        };
        let score = break_score(units, split, settings, rules);
        let cost = balance + top_penalty - score;
        if best.is_none_or(|(current, ..)| cost < current) {
            best = Some((cost, split, first_width, second_width));
        }
    }
    let (_, split, first_width, second_width) = best?;
    Some(LineSplit {
        lines: vec![
            vec![join_line(&units[..split], language)],
            vec![join_line(&units[split..], language)],
        ],
        widths: vec![first_width, second_width],
    })
}

fn break_score(
    units: &[Unit],
    boundary: usize,
    settings: &FlowSettings,
    rules: &BreakRules,
) -> f64 {
    if boundary == 0 || boundary >= units.len() {
        return 0.0;
    }
    let previous = &units[boundary - 1];
    let next = &units[boundary];
    let gap = next.word.start_ms.saturating_sub(previous.word.end_ms);
    let mut score = 0.0;
    if settings.pause_ms > 0 && gap >= settings.pause_ms {
        let steps = (gap / settings.pause_ms).min(3) as f64;
        score += 10.0 + steps * 2.0;
    } else if gap >= 50 {
        score += 1.0;
    } else {
        score -= 2.0;
    }
    if is_sentence_end(&previous.word.text) {
        score += 8.0;
    } else if is_clause_end(&previous.word.text) {
        score += 4.0;
    }
    if rules.is_conjunction(&next.word.text) {
        score += 3.0;
    }
    if rules.blocks_line_end(&previous.word.text) {
        score -= 10.0;
    }
    if rules.blocks_line_start(&next.word.text) {
        score -= 10.0;
    }
    score
}

fn forced_break(units: &[Unit], boundary: usize, pause_ms: u64) -> bool {
    if pause_ms == 0 || boundary == 0 || boundary >= units.len() {
        return false;
    }
    let gap = units[boundary]
        .word
        .start_ms
        .saturating_sub(units[boundary - 1].word.end_ms);
    gap >= pause_ms.saturating_mul(2)
}

fn caption_cost(
    units: &[Unit],
    range: std::ops::Range<usize>,
    settings: &FlowSettings,
    split: &LineSplit,
) -> f64 {
    let count = range.end - range.start;
    let duration = units[range.end - 1]
        .word
        .end_ms
        .saturating_sub(units[range.start].word.start_ms);
    let duration_fraction = (duration as f64 / settings.max_duration_ms as f64).clamp(0.0, 1.0);
    let mut cost = 0.5 * settings.max_words_per_caption.saturating_sub(count) as f64;
    cost += 1.0 * (1.0 - duration_fraction);
    if split.widths.len() == 2 {
        cost += 0.05 * (split.widths[0] as f64 - split.widths[1] as f64).abs();
        if split.widths[0] > split.widths[1] {
            cost += 0.2;
        }
    }
    if count > 1 && duration < settings.min_duration_ms {
        cost += 20.0;
    }
    if count > 1 && display_width(&units[range.end - 1].word.text) <= 1 {
        cost += 1.0;
    }
    // The speech weight is used to keep captions balanced; units with more
    // syllables cost a little more when packed into one caption.
    let weight: f32 = units[range].iter().map(|unit| unit.weight).sum();
    cost + f64::from(weight.max(0.0)) * 0.05
}

fn caption_fits(
    units: &[Unit],
    range: std::ops::Range<usize>,
    settings: &FlowSettings,
    split: &LineSplit,
) -> bool {
    let count = range.end - range.start;
    if count > settings.max_words_per_caption {
        return false;
    }
    let duration = units[range.end - 1]
        .word
        .end_ms
        .saturating_sub(units[range.start].word.start_ms);
    if duration > settings.max_duration_ms {
        return false;
    }
    if count > 1 && duration < settings.min_duration_ms {
        return false;
    }
    if let Some(max_cps) = settings.max_cps {
        if count > 1 && duration > 0 {
            let total_width: usize = split.widths.iter().sum();
            let cps = total_width as f64 / (duration as f64 / 1000.0);
            if cps > f64::from(max_cps) {
                return false;
            }
        }
    }
    true
}

fn fresh_id(used: &mut HashSet<String>, counter: &mut u64) -> String {
    loop {
        let id = format!("flow-{counter}");
        *counter += 1;
        if !used.contains(&id) {
            used.insert(id.clone());
            return id;
        }
    }
}

fn chunk_from_range(
    units: &[Unit],
    range: std::ops::Range<usize>,
    settings: &FlowSettings,
    rules: &BreakRules,
    language: &str,
    id: String,
) -> Option<Chunk> {
    let slice = &units[range];
    let split = split_lines(
        slice,
        settings.chars_per_line,
        settings.lines,
        language,
        settings,
        rules,
    )?;
    let words: Vec<Word> = slice.iter().map(|unit| unit.word.clone()).collect();
    Some(Chunk {
        id,
        words,
        hidden: false,
        locked: false,
        lines: Some(split.lines),
        display_start_ms: None,
        display_end_ms: None,
    })
}

fn partition_follow_speech(
    units: &[Unit],
    settings: &FlowSettings,
    rules: &BreakRules,
    language: &str,
    used: &mut HashSet<String>,
    counter: &mut u64,
) -> Vec<Chunk> {
    let n = units.len();
    let mut best = vec![f64::INFINITY; n + 1];
    let mut previous = vec![usize::MAX; n + 1];
    best[0] = 0.0;

    for end in 1..=n {
        let mut start = end;
        while start > 0 {
            start -= 1;
            let range = start..end;
            let count = range.end - range.start;
            if count > settings.max_words_per_caption {
                break;
            }
            let duration = units[end - 1]
                .word
                .end_ms
                .saturating_sub(units[start].word.start_ms);
            if duration > settings.max_duration_ms {
                break;
            }
            if (start + 1..end).any(|boundary| forced_break(units, boundary, settings.pause_ms)) {
                continue;
            }
            let Some(split) = split_lines(
                &units[range.clone()],
                settings.chars_per_line,
                settings.lines,
                language,
                settings,
                rules,
            ) else {
                continue;
            };
            if !caption_fits(units, range.clone(), settings, &split) {
                continue;
            }
            let score = if start == 0 {
                0.0
            } else {
                break_score(units, start, settings, rules)
            };
            let cost = best[start] + caption_cost(units, range, settings, &split) - score;
            if cost < best[end] {
                best[end] = cost;
                previous[end] = start;
            }
        }
    }

    let mut ranges = Vec::new();
    let mut end = n;
    while end > 0 {
        let start = previous[end];
        if start == usize::MAX {
            // Defensive fallback: one unit per caption.
            ranges.push(end - 1..end);
            end -= 1;
        } else {
            ranges.push(start..end);
            end = start;
        }
    }
    ranges.reverse();

    let mut chunks = Vec::new();
    for range in ranges {
        let id = fresh_id(used, counter);
        if let Some(chunk) = chunk_from_range(units, range, settings, rules, language, id) {
            chunks.push(chunk);
        }
    }
    chunks
}

fn partition_strict(
    units: &[Unit],
    settings: &FlowSettings,
    rules: &BreakRules,
    language: &str,
    used: &mut HashSet<String>,
    counter: &mut u64,
) -> Vec<Chunk> {
    let n = units.len();
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        while end < n {
            if forced_break(units, end, settings.pause_ms) {
                break;
            }
            let candidate = start..end + 1;
            let count = candidate.end - candidate.start;
            if count > settings.max_words_per_caption {
                break;
            }
            let duration = units[candidate.end - 1]
                .word
                .end_ms
                .saturating_sub(units[candidate.start].word.start_ms);
            if duration > settings.max_duration_ms {
                break;
            }
            let Some(split) = split_lines(
                &units[candidate.clone()],
                settings.chars_per_line,
                settings.lines,
                language,
                settings,
                rules,
            ) else {
                break;
            };
            if !caption_fits(units, candidate, settings, &split) {
                break;
            }
            end += 1;
        }
        let id = fresh_id(used, counter);
        if let Some(chunk) = chunk_from_range(units, start..end, settings, rules, language, id) {
            chunks.push(chunk);
        }
        start = end;
    }
    chunks
}

/// Apply the requested gap between consecutive captions.
///
/// A caption is pulled back only when that still leaves its last word on
/// screen: the display end never goes before the last word's start. Locked
/// chunks are never modified, and when the previous caption is too short to
/// give up any display time the natural word span is kept rather than hiding
/// a word.
fn apply_display_gap(chunks: &mut [Chunk], min_gap_ms: u64) {
    for index in 0..chunks.len() {
        if chunks[index].locked || chunks[index].words.is_empty() {
            continue;
        }
        let start = chunks[index].display_start_ms.unwrap_or(0);
        let last_word_start = chunks[index]
            .words
            .last()
            .map(|word| word.start_ms)
            .unwrap_or(start);
        let natural_end = chunks[index].display_end_ms.unwrap_or_else(|| {
            chunks[index]
                .words
                .last()
                .map(|word| word.end_ms)
                .unwrap_or(start)
        });
        if let Some(next) = chunks.get(index + 1) {
            if next.words.is_empty() {
                continue;
            }
            let next_start = next
                .display_start_ms
                .unwrap_or_else(|| next.words.first().map(|word| word.start_ms).unwrap_or(0));
            let desired = next_start.saturating_sub(min_gap_ms);
            let floor = last_word_start.max(start + 1);
            if desired >= floor && desired < natural_end {
                chunks[index].display_end_ms = Some(desired);
            }
        }
    }
}

fn set_display_times(chunk: &mut Chunk, settings: &FlowSettings) {
    let start = chunk.words.first().map(|word| word.start_ms).unwrap_or(0);
    let natural_end = chunk.words.last().map(|word| word.end_ms).unwrap_or(start);
    let mut end = natural_end;
    if chunk.words.len() == 1 {
        // A single unit cannot be split, so extend its display time to the
        // minimum duration and the characters-per-second limit, bounded by
        // the maximum duration.
        end = end.max(start.saturating_add(settings.min_duration_ms));
        if let Some(max_cps) = settings.max_cps {
            let width = chunk
                .words
                .first()
                .map(|word| display_width(&word.text).max(1))
                .unwrap_or(1);
            let needed = ((width as f64 / f64::from(max_cps)) * 1000.0).ceil() as u64;
            end = end.max(start.saturating_add(needed));
        }
        end = end
            .min(start.saturating_add(settings.max_duration_ms))
            .max(natural_end);
    }
    chunk.display_start_ms = Some(start);
    chunk.display_end_ms = Some(end.max(start + 1));
}

/// Re-flow chunks into captions.
///
/// Locked and hidden chunks are barriers and are copied exactly. Every other
/// chunk's words are collected and partitioned. The flow is deterministic.
///
/// Display times on new chunks start at the first word and end at the last
/// word. When the natural gap to the next caption is shorter than
/// `min_gap_between_captions_ms`, the previous display end is pulled back, but
/// never before its last word's start; if no gap can be made without hiding a
/// word the natural span is kept. Locked chunks are never modified.
pub fn flow(
    chunks: &[Chunk],
    language: &str,
    settings: &FlowSettings,
    rules: &BreakRules,
) -> Result<FlowResult> {
    settings.validate()?;
    if language.trim().is_empty() {
        return Err(Error::Invalid("a language is required".to_string()));
    }
    if rules.language.trim().is_empty() {
        return Err(Error::Invalid("break rules have no language".to_string()));
    }

    let mut used: HashSet<String> = chunks.iter().map(|chunk| chunk.id.clone()).collect();
    let mut counter = 1_u64;
    let mut output: Vec<Chunk> = Vec::new();
    let mut pending: Vec<Word> = Vec::new();

    let flush = |pending: &mut Vec<Word>,
                 output: &mut Vec<Chunk>,
                 used: &mut HashSet<String>,
                 counter: &mut u64| {
        if pending.is_empty() {
            return;
        }
        let units = units_from_words(pending, language);
        let mut flowed = if settings.style == FlowStyle::StrictChars {
            partition_strict(&units, settings, rules, language, used, counter)
        } else {
            partition_follow_speech(&units, settings, rules, language, used, counter)
        };
        for chunk in &mut flowed {
            set_display_times(chunk, settings);
        }
        output.append(&mut flowed);
        pending.clear();
    };

    for chunk in chunks {
        if chunk.locked || chunk.hidden {
            flush(&mut pending, &mut output, &mut used, &mut counter);
            output.push(chunk.clone());
        } else {
            pending.extend(chunk.words.iter().cloned());
        }
    }
    flush(&mut pending, &mut output, &mut used, &mut counter);

    apply_display_gap(&mut output, settings.min_gap_between_captions_ms);

    Ok(FlowResult {
        chunks: output,
        line_gap_pct: settings.line_gap_pct,
        min_gap_between_captions_ms: settings.min_gap_between_captions_ms,
    })
}

/// Precision, recall and F1 of caption boundary times within a tolerance.
///
/// Each predicted time matches at most one reference time. Both empty inputs
/// return 1.0; one empty input returns 0.0.
pub fn boundary_f1(predicted: &[u64], reference: &[u64], tolerance_ms: u64) -> f64 {
    let mut predicted = predicted.to_vec();
    predicted.sort_unstable();
    predicted.dedup();
    let mut reference = reference.to_vec();
    reference.sort_unstable();
    reference.dedup();

    if predicted.is_empty() && reference.is_empty() {
        return 1.0;
    }
    if predicted.is_empty() || reference.is_empty() {
        return 0.0;
    }

    let mut matched = 0_usize;
    let mut reference_index = 0_usize;
    for time in &predicted {
        while reference_index < reference.len()
            && reference[reference_index].saturating_add(tolerance_ms) < *time
        {
            reference_index += 1;
        }
        if reference_index < reference.len()
            && reference[reference_index].abs_diff(*time) <= tolerance_ms
        {
            matched += 1;
            reference_index += 1;
        }
    }
    let precision = matched as f64 / predicted.len() as f64;
    let recall = matched as f64 / reference.len() as f64;
    if precision + recall == 0.0 {
        0.0
    } else {
        2.0 * precision * recall / (precision + recall)
    }
}
