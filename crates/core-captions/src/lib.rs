//! Transcript types, SRT import and export, and the reversible editor.

#![deny(missing_docs)]

mod breakrules;
mod edit;
mod error;
mod flow;
mod srt;
mod style;
mod types;

pub use breakrules::BreakRules;
pub use edit::{Editor, HISTORY_LIMIT};
pub use error::{Error, Result};
pub use flow::{
    boundary_f1, display_width, flow, speech_weight, FlowResult, FlowSettings, FlowStyle,
    CHARS_PER_LINE_16_9, CHARS_PER_LINE_1_1, CHARS_PER_LINE_9_16, DEFAULT_LINE_GAP_PCT,
    DEFAULT_MAX_DURATION_MS, DEFAULT_MAX_WORDS, DEFAULT_MIN_DURATION_MS, DEFAULT_MIN_GAP_MS,
    DEFAULT_PAUSE_MS,
};
pub use srt::{parse_srt, transcript_from_srt, write_srt};
pub use style::{
    AnimationStyle, Box, CaptionBox, CaptionStyle, FontStyle, FormatStyle, HighlightStyle,
    LayoutStyle, OutlineStyle, TransitionStyle,
};
pub use types::{Chunk, GuardEvent, Transcript, TranscriptSource, Word, DEFAULT_ESTIMATED_WORD_MS};
