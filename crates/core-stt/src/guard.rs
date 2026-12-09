//! The decode guard and the re-decode ladder.
//!
//! The guard is a pure function over a window's segments and the VAD result,
//! so every bad output pattern seen in the benchmark runs can be reproduced in
//! a text fixture without a model. The ladder is the small driver that calls
//! the engine again in the documented order and records every action.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::SttError;
use crate::types::{DecodeOpts, LangCode, Segment, SttEngine, WindowResult};
use crate::Result;

/// A repeated n-gram this many times flags the window.
pub const MAX_NGRAM_REPEATS: usize = 8;
/// The same normalised segment text this many times flags the window.
pub const SAME_SEGMENT_REPEATS: usize = 3;
/// How many recent segments the cross-segment check looks at.
pub const SAME_SEGMENT_WINDOW: usize = 12;
/// This many segments starting in one second flags the window.
pub const SAME_SECOND_SEGMENTS: usize = 3;
/// Lowest plausible speech rate for a Latin-script window, in words per second.
pub const MIN_WORDS_PER_SECOND_LATIN: f32 = 0.2;
/// Highest plausible speech rate for a Latin-script window, in words per second.
pub const MAX_WORDS_PER_SECOND_LATIN: f32 = 8.0;
/// Highest plausible speech rate for other scripts.
pub const MAX_WORDS_PER_SECOND_OTHER: f32 = 12.0;

/// The script a pack expects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Script {
    /// Latin script; Devanagari, CJK, Cyrillic, Hangul and similar letters are
    /// foreign.
    #[default]
    Latin,
    /// Do not apply a foreign-script check (used by scripts without a safe
    /// range table yet).
    Any,
}

/// Thresholds for one guard pass.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardSettings {
    /// A repeated n-gram this many times flags the window.
    pub max_ngram_repeats: usize,
    /// The same normalised segment this many times flags the window.
    pub same_segment_repeats: usize,
    /// Recent-segment window for the cross-segment check.
    pub same_segment_window: usize,
    /// Segments starting in one second that flag the window.
    pub same_second_segments: usize,
    /// Lowest plausible words per second.
    pub min_words_per_second: f32,
    /// Highest plausible words per second.
    pub max_words_per_second: f32,
    /// Expected script.
    pub script: Script,
}

impl Default for GuardSettings {
    fn default() -> Self {
        Self {
            max_ngram_repeats: MAX_NGRAM_REPEATS,
            same_segment_repeats: SAME_SEGMENT_REPEATS,
            same_segment_window: SAME_SEGMENT_WINDOW,
            same_second_segments: SAME_SECOND_SEGMENTS,
            min_words_per_second: MIN_WORDS_PER_SECOND_LATIN,
            max_words_per_second: MAX_WORDS_PER_SECOND_LATIN,
            script: Script::Latin,
        }
    }
}

impl GuardSettings {
    /// Settings for a language pack with a custom script.
    pub fn for_script(script: Script) -> Self {
        Self {
            script,
            max_words_per_second: if script == Script::Latin {
                MAX_WORDS_PER_SECOND_LATIN
            } else {
                MAX_WORDS_PER_SECOND_OTHER
            },
            ..Self::default()
        }
    }
}

/// Why a window was flagged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardReason {
    /// A repeated n-gram reached the threshold.
    RepeatedNgram,
    /// The same segment appeared too often among the recent segments.
    RepeatedSegment,
    /// Several segments started in the same second.
    SameSecondSegments,
    /// Characters outside the expected script appeared.
    ForeignScript,
    /// The window was empty or punctuation-only while the VAD found speech.
    EmptyWithSpeech,
    /// The word rate is outside the plausible bounds.
    ImplausibleWordRate,
}

impl GuardReason {
    /// Stable short name for logs and guard events.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RepeatedNgram => "repeated_ngram",
            Self::RepeatedSegment => "repeated_segment",
            Self::SameSecondSegments => "same_second_segments",
            Self::ForeignScript => "foreign_script",
            Self::EmptyWithSpeech => "empty_with_speech",
            Self::ImplausibleWordRate => "implausible_word_rate",
        }
    }
}

/// Result of one guard pass.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardReport {
    /// True when at least one reason fired.
    pub flagged: bool,
    /// Every reason that fired, in a stable order.
    pub reasons: Vec<GuardReason>,
    /// Number of words in the window.
    pub total_words: usize,
    /// Words per second, or zero when the duration is unknown.
    pub words_per_second: f32,
    /// The highest repeated n-gram count found.
    pub max_ngram_repeat: usize,
}

/// Run the guard over one decoded window.
pub fn guard(
    segments: &[Segment],
    vad_found_speech: bool,
    duration_ms: u64,
    settings: &GuardSettings,
) -> GuardReport {
    let mut reasons = Vec::new();

    let mut normalized_segments = Vec::with_capacity(segments.len());
    let mut all_tokens: Vec<String> = Vec::new();
    let mut foreign = false;
    let mut recent: Vec<String> = Vec::new();
    let mut repeated_segment = false;
    let mut same_second: HashMap<u64, usize> = HashMap::new();
    let mut same_second_hit = false;

    for segment in segments {
        let normalized = normalize(&segment.text);
        foreign |= contains_foreign_script(&segment.text, settings.script);
        all_tokens.extend(normalized.split_whitespace().map(ToOwned::to_owned));
        let second = segment.start_ms / 1000;
        let count = same_second.entry(second).or_insert(0);
        *count += 1;
        if *count >= settings.same_second_segments {
            same_second_hit = true;
        }

        if !normalized.is_empty() && settings.same_segment_window > 0 {
            recent.push(normalized.clone());
            if recent.len() > settings.same_segment_window {
                recent.remove(0);
            }
            let repeats = recent
                .iter()
                .filter(|candidate| candidate.as_str() == normalized)
                .count();
            if repeats >= settings.same_segment_repeats {
                repeated_segment = true;
            }
        }
        normalized_segments.push(normalized);
    }

    let max_ngram_repeat = repeated_ngram_count(&all_tokens);
    if max_ngram_repeat >= settings.max_ngram_repeats {
        add_reason(&mut reasons, GuardReason::RepeatedNgram);
    }
    if repeated_segment {
        add_reason(&mut reasons, GuardReason::RepeatedSegment);
    }
    if same_second_hit {
        add_reason(&mut reasons, GuardReason::SameSecondSegments);
    }
    if foreign {
        add_reason(&mut reasons, GuardReason::ForeignScript);
    }
    if vad_found_speech && normalized_segments.iter().all(|segment| segment.is_empty()) {
        add_reason(&mut reasons, GuardReason::EmptyWithSpeech);
    }

    let words_per_second = if duration_ms > 0 {
        all_tokens.len() as f32 / (duration_ms as f32 / 1000.0)
    } else {
        0.0
    };
    if vad_found_speech
        && !reasons.contains(&GuardReason::EmptyWithSpeech)
        && (words_per_second < settings.min_words_per_second
            || words_per_second > settings.max_words_per_second)
    {
        add_reason(&mut reasons, GuardReason::ImplausibleWordRate);
    }

    GuardReport {
        flagged: !reasons.is_empty(),
        reasons,
        total_words: all_tokens.len(),
        words_per_second,
        max_ngram_repeat,
    }
}

/// One action taken by the re-decode ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardAction {
    /// The first greedy decode.
    Initial,
    /// Greedy decode with no text context.
    RetryNoContext,
    /// Beam-5 decode.
    RetryBeam,
    /// Decode with the pack's alternate language token.
    RetryAlternateLanguage,
    /// No retry produced a clean window; the result is marked uncertain.
    Uncertain,
}

impl GuardAction {
    /// Stable short name for logs and guard events.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Initial => "initial",
            Self::RetryNoContext => "retry_no_context",
            Self::RetryBeam => "retry_beam",
            Self::RetryAlternateLanguage => "retry_alternate_language",
            Self::Uncertain => "uncertain",
        }
    }
}

/// One entry in the transcript's `guardEvents` list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardEvent {
    /// Start of the window on the timeline.
    pub window_start_ms: u64,
    /// Action that was taken.
    pub action: GuardAction,
}

/// The final window plus every action that was taken.
#[derive(Clone, Debug, PartialEq)]
pub struct GuardedWindow {
    /// Result to keep (the last retry, even when uncertain).
    pub result: WindowResult,
    /// Report for the kept result.
    pub report: GuardReport,
    /// Every action in order, including the initial decode.
    pub events: Vec<GuardEvent>,
    /// True when every retry still failed the guard.
    pub uncertain: bool,
}

/// Decode one window and walk the re-decode ladder when the guard flags it.
///
/// The order is greedy no-context, beam 5, then the alternate language token.
/// If all three fail, the window is returned with `uncertain = true` and no
/// segments: showing a shorter caption is preferable to showing garbage, and
/// the pipeline can still mark or skip the window. The guard report then
/// records `empty_with_speech` when the VAD did find speech.
#[allow(clippy::too_many_arguments)]
pub fn decode_with_guard(
    engine: &dyn SttEngine,
    pcm16k: &[f32],
    base_opts: &DecodeOpts,
    settings: &GuardSettings,
    vad_found_speech: bool,
    alternate_language: Option<&LangCode>,
    window_start_ms: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<GuardedWindow> {
    if cancel() {
        return Err(SttError::Cancelled);
    }
    let duration_ms = (pcm16k.len() as u64).saturating_mul(1000) / 16_000;
    let initial = engine.transcribe_window(pcm16k, base_opts)?;
    let report = guard(&initial.segments, vad_found_speech, duration_ms, settings);
    let mut events = vec![GuardEvent {
        window_start_ms,
        action: GuardAction::Initial,
    }];
    if !report.flagged {
        return Ok(GuardedWindow {
            result: initial,
            report,
            events,
            uncertain: false,
        });
    }

    // The first rung only changes anything when the initial decode carried
    // text context; a caller that already decodes without context goes
    // straight to beam search, because repeating the same decode would always
    // produce the same flagged text.
    if !base_opts.no_context {
        if cancel() {
            return Err(SttError::Cancelled);
        }
        let mut no_context = base_opts.clone();
        no_context.no_context = true;
        no_context.beam_size = 1;
        let retry = engine.transcribe_window(pcm16k, &no_context)?;
        let retry_report = guard(&retry.segments, vad_found_speech, duration_ms, settings);
        events.push(GuardEvent {
            window_start_ms,
            action: GuardAction::RetryNoContext,
        });
        if !retry_report.flagged {
            return Ok(GuardedWindow {
                result: retry,
                report: retry_report,
                events,
                uncertain: false,
            });
        }
    }

    let mut beam = base_opts.clone();
    beam.beam_size = 5;
    if cancel() {
        return Err(SttError::Cancelled);
    }
    let retry = engine.transcribe_window(pcm16k, &beam)?;
    let retry_report = guard(&retry.segments, vad_found_speech, duration_ms, settings);
    events.push(GuardEvent {
        window_start_ms,
        action: GuardAction::RetryBeam,
    });
    if !retry_report.flagged {
        return Ok(GuardedWindow {
            result: retry,
            report: retry_report,
            events,
            uncertain: false,
        });
    }

    let mut alternate_result = None;
    if let Some(language) = alternate_language {
        let mut alternate = base_opts.clone();
        alternate.language = Some(language.clone());
        alternate.no_context = true;
        alternate.beam_size = 1;
        if cancel() {
            return Err(SttError::Cancelled);
        }
        let retry = engine.transcribe_window(pcm16k, &alternate)?;
        let retry_report = guard(&retry.segments, vad_found_speech, duration_ms, settings);
        events.push(GuardEvent {
            window_start_ms,
            action: GuardAction::RetryAlternateLanguage,
        });
        if !retry_report.flagged {
            return Ok(GuardedWindow {
                result: retry,
                report: retry_report,
                events,
                uncertain: false,
            });
        }
        alternate_result = Some((retry, retry_report));
    }

    events.push(GuardEvent {
        window_start_ms,
        action: GuardAction::Uncertain,
    });
    let (mut result, _report) = alternate_result.unwrap_or((retry, retry_report));
    result.segments.clear();
    let report = guard(&result.segments, vad_found_speech, duration_ms, settings);
    Ok(GuardedWindow {
        result,
        report,
        events,
        uncertain: true,
    })
}

fn add_reason(reasons: &mut Vec<GuardReason>, reason: GuardReason) {
    if !reasons.contains(&reason) {
        reasons.push(reason);
    }
}

fn normalize(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_alphanumeric() {
            normalized.extend(character.to_lowercase());
        } else if character.is_whitespace() && !normalized.ends_with(' ') {
            normalized.push(' ');
        }
    }
    normalized.trim().to_string()
}

fn repeated_ngram_count(tokens: &[String]) -> usize {
    let mut maximum = 0;
    for n in 1..=6 {
        if tokens.len() < n {
            break;
        }
        let mut counts: HashMap<Vec<&str>, usize> = HashMap::new();
        for window in tokens.windows(n) {
            let key: Vec<&str> = window.iter().map(String::as_str).collect();
            let count = counts.entry(key).or_insert(0);
            *count += 1;
            maximum = maximum.max(*count);
        }
    }
    maximum
}

fn contains_foreign_script(text: &str, script: Script) -> bool {
    if script != Script::Latin {
        return false;
    }
    text.chars().any(|character| {
        character.is_alphabetic() && !is_latin(character) && is_foreign_range(character)
    })
}

fn is_latin(character: char) -> bool {
    matches!(character as u32,
        0x0041..=0x005A | 0x0061..=0x007A
        | 0x00C0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F
        | 0xA720..=0xA7FF)
}

fn is_foreign_range(character: char) -> bool {
    matches!(character as u32,
        0x0370..=0x03FF // Greek
        | 0x0400..=0x052F // Cyrillic
        | 0x0530..=0x058F // Armenian
        | 0x0590..=0x05FF // Hebrew
        | 0x0600..=0x06FF // Arabic
        | 0x0700..=0x074F // Syriac
        | 0x0780..=0x07BF // Thaana
        | 0x07C0..=0x07FF // NKo
        | 0x0900..=0x097F // Devanagari
        | 0x0980..=0x09FF // Bengali
        | 0x0A00..=0x0A7F // Gurmukhi
        | 0x0A80..=0x0AFF // Gujarati
        | 0x0B00..=0x0B7F // Oriya
        | 0x0B80..=0x0BFF // Tamil
        | 0x0C00..=0x0C7F // Telugu
        | 0x0C80..=0x0CFF // Kannada
        | 0x0D00..=0x0D7F // Malayalam
        | 0x0D80..=0x0DFF // Sinhala
        | 0x0E00..=0x0E7F // Thai
        | 0x0E80..=0x0EFF // Lao
        | 0x0F00..=0x0FFF // Tibetan
        | 0x1000..=0x109F // Myanmar
        | 0x10A0..=0x10FF // Georgian
        | 0x1100..=0x11FF // Hangul Jamo
        | 0x1200..=0x137F // Ethiopic
        | 0x13A0..=0x13FF // Cherokee
        | 0x1400..=0x167F // Canadian Aboriginal
        | 0x1780..=0x17FF // Khmer
        | 0x1800..=0x18AF // Mongolian
        | 0x3040..=0x30FF // Hiragana and Katakana
        | 0x4E00..=0x9FFF // CJK unified
        | 0xAC00..=0xD7AF // Hangul syllables
        | 0xF900..=0xFAFF // CJK compatibility
        | 0xFF66..=0xFF9D // Halfwidth Katakana
        | 0x20000..=0x2FA1F) // CJK extension
}
