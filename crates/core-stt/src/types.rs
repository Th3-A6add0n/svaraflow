//! Shared speech-to-text types used by every engine and by the pipeline.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A language code in the product's pack notation.
///
/// Codes are lowercase and follow the pack ids used by the product:
/// `hinglish` is its own entry even though the Whisper engine decodes it with
/// the English token. A two-letter ISO 639-1 code is used for every other
/// language. The type is deliberately a thin wrapper so future pack formats
/// do not need a code change.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LangCode(String);

impl LangCode {
    /// Create a language code from any string-like value.
    pub fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    /// The code as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is the Roman-script Hinglish category.
    ///
    /// Hinglish is decoded with Whisper's English token (measured, H-007), so
    /// engines map this category to `en` internally while the transcript keeps
    /// the Hinglish pack id.
    pub fn is_hinglish(&self) -> bool {
        self.0.eq_ignore_ascii_case("hinglish")
    }
}

impl fmt::Display for LangCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<&str> for LangCode {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for LangCode {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// Which compute backend the caller wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Backend {
    /// Use the GPU when this build has one compiled in, otherwise CPU.
    #[default]
    Auto,
    /// Require the GPU, falling back to CPU with a reported reason.
    Gpu,
    /// Force CPU (the CI and laptop path).
    Cpu,
}

/// How token timestamps are produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TokenTiming {
    /// whisper.cpp's plain token timestamps (cross-attention during decode).
    /// Measured on whisper.cpp 1.9.5 with flash attention: 8.4 s for 10 min
    /// of Hinglish on the author's GPU.
    #[default]
    Plain,
    /// whisper.cpp's DTW alignment heads. Measured at 13.7 s for the same
    /// input because DTW needs flash attention off.
    Dtw,
}

/// Construction options for the whisper.cpp engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineOptions {
    /// Backend preference.
    pub backend: Backend,
    /// Token timestamp producer.
    pub token_timing: TokenTiming,
    /// Enable flash attention when the token timing mode allows it. DTW needs
    /// the attention matrices, so this is forced off for [`TokenTiming::Dtw`].
    pub flash_attn: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            backend: Backend::Auto,
            token_timing: TokenTiming::Plain,
            flash_attn: true,
        }
    }
}

/// The backend a loaded model actually uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackendUsed {
    /// The model runs on the CPU.
    Cpu,
    /// The model runs on a GPU backend (Vulkan or Metal).
    Gpu,
}

/// Information about a loaded model, useful for the UI and for logs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    /// Human-readable quantisation, for example `Q8_0`.
    pub quantization: String,
    /// Whether the model has Whisper's language tokens (turbo and larger).
    pub multilingual: bool,
    /// Vocabulary size reported by whisper.cpp.
    pub n_vocab: u32,
    /// Number of audio encoder layers (12 tiny, 32 large).
    pub n_audio_layers: u32,
    /// Backend the model ended up on.
    pub backend: BackendUsed,
    /// Token timestamp producer selected at load time.
    pub token_timing: TokenTiming,
    /// Whether flash attention is active for this context.
    pub flash_attn: bool,
    /// Why the GPU path was not used, when a fallback happened.
    pub gpu_fallback: Option<String>,
}

/// Options for one decode call.
///
/// The defaults are the measured settings from Run 2 to Run 4: greedy with no
/// temperature fallback, default text context kept, non-speech tokens
/// suppressed, and token timestamps on.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodeOpts {
    /// Target language, or `None` for Whisper's auto-detection.
    pub language: Option<LangCode>,
    /// Translate to English instead of transcribing.
    pub translate: bool,
    /// Drop the text context between windows (`false` keeps the measured
    /// default text context).
    pub no_context: bool,
    /// Sampling beam size. `1` means greedy.
    pub beam_size: u32,
    /// Sampling temperature in the range `0.0..=1.0`.
    pub temperature: f32,
    /// Temperature increment for fallback sampling. Measured runs use `0.0`:
    /// there is no temperature fallback.
    pub temperature_increment: f32,
    /// Suppress non-speech tokens.
    pub suppress_non_speech: bool,
    /// Request word-level token timestamps.
    pub token_timestamps: bool,
    /// Decoder thread count. `None` lets the engine choose 8 threads, capped
    /// by the machine's available parallelism.
    pub threads: Option<u16>,
    /// Decode the window as one segment instead of splitting at pauses.
    pub single_segment: bool,
}

impl Default for DecodeOpts {
    fn default() -> Self {
        Self {
            language: None,
            translate: false,
            no_context: false,
            beam_size: 1,
            temperature: 0.0,
            temperature_increment: 0.0,
            suppress_non_speech: true,
            token_timestamps: true,
            threads: None,
            single_segment: false,
        }
    }
}

impl DecodeOpts {
    /// Options for a fixed language with every measured default.
    pub fn for_language(language: impl Into<LangCode>) -> Self {
        Self {
            language: Some(language.into()),
            ..Self::default()
        }
    }
}

/// One token with its timing, as returned by the engine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    /// Token text exactly as the engine emitted it (often with a leading
    /// space); the pipeline normalises it.
    pub text: String,
    /// Start of the token in milliseconds on the window timeline.
    pub start_ms: u64,
    /// End of the token in milliseconds on the window timeline.
    pub end_ms: u64,
    /// Mean token probability in the range `0.0..=1.0`.
    pub probability: f32,
    /// Engine token id, useful for diagnostics and special-token filtering.
    pub id: u32,
}

/// One decoded segment with its tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    /// Start of the segment in milliseconds on the window timeline.
    pub start_ms: u64,
    /// End of the segment in milliseconds on the window timeline.
    pub end_ms: u64,
    /// Segment text.
    pub text: String,
    /// Whisper's no-speech probability, when the engine reports one.
    pub no_speech_probability: Option<f32>,
    /// Word-level tokens; empty when token timestamps were not requested.
    pub tokens: Vec<Token>,
}

/// Result of decoding one packed window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowResult {
    /// Segments in engine order.
    pub segments: Vec<Segment>,
    /// Language actually used (or detected when the request was automatic).
    pub language: Option<LangCode>,
    /// Length of the input window in milliseconds.
    pub duration_ms: u64,
}

/// A speech-to-text engine.
///
/// Engines are stateless from the caller's point of view: a loaded model can
/// be shared, but callers serialise decode calls. Every engine must return
/// word timestamps for the languages it advertises; an engine without word
/// timestamps is not eligible for the product.
pub trait SttEngine: Send + Sync {
    /// Stable engine id, for example `whisper.cpp`.
    fn id(&self) -> &str;

    /// Languages this engine can decode with word timestamps.
    fn languages(&self) -> &[LangCode];

    /// Decode one window of 16 kHz mono `f32` audio.
    fn transcribe_window(&self, pcm16k: &[f32], opts: &DecodeOpts) -> crate::Result<WindowResult>;
}
