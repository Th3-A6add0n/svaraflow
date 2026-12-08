//! Speech-to-text for SvaraFlow: the engine trait, the whisper.cpp engine,
//! the decode guard and word timing.
//!
//! The crate is CPU-only by default. The `vulkan` feature (Windows) and the
//! `metal` feature (macOS) add the matching whisper.cpp GPU backend. Audio
//! passed to an engine is always 16 kHz mono `f32`, as produced by
//! `core-audio`.

#![deny(missing_docs)]

mod error;
mod guard;
mod pack;
mod packing;
mod pipeline;
mod types;
mod whisper;
mod word_timing;

pub use error::{Result, SttError};
pub use guard::{
    decode_with_guard, guard, GuardAction, GuardEvent, GuardReason, GuardReport, GuardSettings,
    GuardedWindow, Script, MAX_NGRAM_REPEATS, MAX_WORDS_PER_SECOND_LATIN,
    MAX_WORDS_PER_SECOND_OTHER, MIN_WORDS_PER_SECOND_LATIN, SAME_SECOND_SEGMENTS,
    SAME_SEGMENT_REPEATS, SAME_SEGMENT_WINDOW,
};
pub use pack::{PackCatalog, SttPack};
pub use packing::pack_windows;
pub use pipeline::{
    guard_action_name, spawn_transcribe, transcribe, PipelineResult, PipelineTimings,
    SpeechDetector, TranscribeOptions, TranscribeProgress, TranscribeStage,
};
pub use types::{
    Backend, BackendUsed, DecodeOpts, EngineOptions, LangCode, ModelInfo, Segment, SttEngine,
    Token, TokenTiming, WindowResult,
};
pub use whisper::{
    inspect_model, whisper_language_code, ModelHeader, WhisperCppEngine, GGML_FILE_MAGIC,
    GPU_BACKEND_COMPILED, NATIVE_BUILD,
};
pub use word_timing::{timing_invariants, words_from_result, TimingInvariants};
