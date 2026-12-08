//! The whisper.cpp engine: model inspection, backend choice and decoding.
//!
//! whisper.cpp is built from a pinned release by `build.rs`; a small C shim in
//! `whisper_shim.cpp` keeps its parameter structs out of the Rust side. Only
//! scalar values and copied strings cross the FFI boundary.

use std::ffi::{c_char, c_int, CStr, CString};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use crate::error::{Result, SttError};
use crate::types::{
    Backend, BackendUsed, DecodeOpts, EngineOptions, LangCode, ModelInfo, Segment, SttEngine,
    Token, TokenTiming, WindowResult,
};

/// whisper.cpp's model file magic (`ggml`).
pub const GGML_FILE_MAGIC: u32 = 0x6767_6d6c;

/// Factor that encodes the GGML quantisation version in the header.
const GGML_QNT_VERSION_FACTOR: u32 = 1000;

/// `GGML_FTYPE_MOSTLY_Q5_0`.
const FTYPE_Q5_0: u32 = 8;

/// `GGML_FTYPE_MOSTLY_Q5_1`.
const FTYPE_Q5_1: u32 = 9;

/// Smallest plausible whisper.cpp model file.
///
/// whisper.cpp tolerates a file that ends after the header: it simply loads a
/// model with no tensors and fails later at decode time. The smallest real
/// Whisper model is about 75 MB, so a file below this bound is truncated or
/// not a model. The bound also stops a hostile file from making the engine
/// reserve a large context from a fake header.
const MIN_MODEL_FILE_BYTES: u64 = 1_000_000;

/// Whether this build has a GPU backend compiled in.
pub const GPU_BACKEND_COMPILED: bool = cfg!(any(feature = "vulkan", feature = "metal"));

/// Native whisper.cpp/ggml build type forced by the build script.
pub const NATIVE_BUILD: &str = env!("SF_NATIVE_BUILD");

/// Header values read before whisper.cpp loads a model.
///
/// Only the fields the product needs for validation and reporting are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelHeader {
    /// Model vocabulary size.
    pub n_vocab: u32,
    /// Number of audio encoder layers (12 tiny, 32 large).
    pub n_audio_layers: u32,
    /// Number of text decoder layers (4 turbo, 32 large-v3).
    pub n_text_layers: u32,
    /// Raw `ftype` value: `quantisation_version * 1000 + base_ftype`.
    pub raw_ftype: u32,
}

impl ModelHeader {
    /// The base quantisation name, for example `Q8_0`.
    pub fn quantization(&self) -> &'static str {
        match self.raw_ftype % GGML_QNT_VERSION_FACTOR {
            0 => "F32",
            1 => "F16",
            2 => "Q4_0",
            3 => "Q4_1",
            7 => "Q8_0",
            8 => "Q5_0",
            9 => "Q5_1",
            10 => "Q2_K",
            11 => "Q3_K",
            12 => "Q4_K",
            13 => "Q5_K",
            14 => "Q6_K",
            15 => "Q8_K",
            _ => "unknown",
        }
    }

    /// Whether this header describes a Q5 model. Q5 never ships (H-006).
    pub fn is_q5(&self) -> bool {
        matches!(
            self.raw_ftype % GGML_QNT_VERSION_FACTOR,
            FTYPE_Q5_0 | FTYPE_Q5_1
        )
    }
}

fn read_u32(reader: &mut impl Read) -> std::io::Result<u32> {
    let mut bytes = [0u8; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn truncated() -> SttError {
    SttError::InvalidModel("truncated model header".to_string())
}

/// Read and validate a whisper.cpp model header without loading the weights.
///
/// A missing file returns [`SttError::MissingModel`]; a file with a bad magic,
/// a truncated header or a file below the smallest plausible model size returns
/// [`SttError::InvalidModel`]; a Q5 model returns
/// [`SttError::UnsupportedQuantisation`] before any memory for the weights is
/// allocated.
pub fn inspect_model(path: impl AsRef<Path>) -> Result<ModelHeader> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            SttError::missing_model(path)
        } else {
            SttError::Io(error)
        }
    })?;
    let file_bytes = file.metadata().map_err(SttError::Io)?.len();
    let mut reader = std::io::BufReader::new(file);

    let magic = read_u32(&mut reader)
        .map_err(|_| SttError::InvalidModel("file is shorter than the GGML header".to_string()))?;
    if magic != GGML_FILE_MAGIC {
        return Err(SttError::InvalidModel(format!(
            "bad magic 0x{magic:08x}, expected 0x{GGML_FILE_MAGIC:08x}"
        )));
    }

    // n_vocab, n_audio_ctx, n_audio_state, n_audio_head, n_audio_layer,
    // n_text_ctx, n_text_state, n_text_head, n_text_layer, n_mels, ftype.
    let n_vocab = read_u32(&mut reader).map_err(|_| truncated())?;
    for _ in 0..3 {
        read_u32(&mut reader).map_err(|_| truncated())?;
    }
    let n_audio_layers = read_u32(&mut reader).map_err(|_| truncated())?;
    for _ in 0..3 {
        read_u32(&mut reader).map_err(|_| truncated())?;
    }
    let n_text_layers = read_u32(&mut reader).map_err(|_| truncated())?;
    read_u32(&mut reader).map_err(|_| truncated())?; // n_mels
    let raw_ftype = read_u32(&mut reader).map_err(|_| truncated())?;

    let header = ModelHeader {
        n_vocab,
        n_audio_layers,
        n_text_layers,
        raw_ftype,
    };
    if header.is_q5() {
        return Err(SttError::UnsupportedQuantisation(
            header.quantization().to_string(),
        ));
    }
    if file_bytes < MIN_MODEL_FILE_BYTES {
        return Err(SttError::InvalidModel(format!(
            "file is {file_bytes} bytes, below the smallest plausible model size"
        )));
    }
    Ok(header)
}

#[repr(C)]
struct WhisperContextOpaque {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn sf_whisper_init(
        path: *const c_char,
        use_gpu: c_int,
        flash_attn: c_int,
        dtw_preset: c_int,
    ) -> *mut WhisperContextOpaque;
    fn sf_whisper_gpu_device() -> c_int;
    fn sf_whisper_free(context: *mut WhisperContextOpaque);
    fn sf_whisper_is_multilingual(context: *mut WhisperContextOpaque) -> c_int;
    fn sf_whisper_n_vocab(context: *mut WhisperContextOpaque) -> c_int;
    fn sf_whisper_n_audio_layer(context: *mut WhisperContextOpaque) -> c_int;
    #[allow(clippy::too_many_arguments)]
    fn sf_whisper_full(
        context: *mut WhisperContextOpaque,
        samples: *const f32,
        n_samples: c_int,
        n_threads: c_int,
        translate: c_int,
        no_context: c_int,
        beam_size: c_int,
        temperature: f32,
        temperature_increment: f32,
        suppress_nst: c_int,
        token_timestamps: c_int,
        single_segment: c_int,
        language: *const c_char,
    ) -> c_int;
    fn sf_whisper_n_segments(context: *mut WhisperContextOpaque) -> c_int;
    fn sf_whisper_segment_t0(context: *mut WhisperContextOpaque, segment: c_int) -> i64;
    fn sf_whisper_segment_t1(context: *mut WhisperContextOpaque, segment: c_int) -> i64;
    fn sf_whisper_segment_text(context: *mut WhisperContextOpaque, segment: c_int)
        -> *const c_char;
    fn sf_whisper_segment_no_speech(context: *mut WhisperContextOpaque, segment: c_int) -> f32;
    fn sf_whisper_n_tokens(context: *mut WhisperContextOpaque, segment: c_int) -> c_int;
    fn sf_whisper_token_id(
        context: *mut WhisperContextOpaque,
        segment: c_int,
        token: c_int,
    ) -> c_int;
    fn sf_whisper_token_t0(context: *mut WhisperContextOpaque, segment: c_int, token: c_int)
        -> i64;
    fn sf_whisper_token_t1(context: *mut WhisperContextOpaque, segment: c_int, token: c_int)
        -> i64;
    fn sf_whisper_token_p(context: *mut WhisperContextOpaque, segment: c_int, token: c_int) -> f32;
    fn sf_whisper_token_text(
        context: *mut WhisperContextOpaque,
        segment: c_int,
        token: c_int,
    ) -> *const c_char;
    fn sf_whisper_token_eot(context: *mut WhisperContextOpaque) -> c_int;
    fn sf_whisper_full_lang_id(context: *mut WhisperContextOpaque) -> c_int;
    fn sf_whisper_lang_str(id: c_int) -> *const c_char;
}

const SF_DTW_NONE: c_int = 0;
const SF_DTW_LARGE_V3: c_int = 1;
const SF_DTW_LARGE_V3_TURBO: c_int = 2;
const SF_DTW_TOP_MOST: c_int = 3;

/// The whisper.cpp language token for a product language code.
///
/// Hinglish is decoded with the English token, never `hi` (measured in Run 3,
/// H-007); every other code is passed through unchanged.
pub fn whisper_language_code(language: &LangCode) -> &str {
    if language.is_hinglish() {
        "en"
    } else {
        language.as_str()
    }
}

fn dtw_preset(header: &ModelHeader, token_timing: TokenTiming) -> c_int {
    if token_timing != TokenTiming::Dtw {
        return SF_DTW_NONE;
    }
    match (header.n_audio_layers, header.n_text_layers) {
        (32, 4) => SF_DTW_LARGE_V3_TURBO,
        (32, 32) => SF_DTW_LARGE_V3,
        _ => SF_DTW_TOP_MOST,
    }
}

fn copy_c_string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        None
    } else {
        // SAFETY: whisper.cpp returns a NUL-terminated string that stays valid
        // until the next decode call on the same context; we copy immediately.
        Some(
            unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

fn whisper_language(id: c_int) -> Option<LangCode> {
    if id < 0 {
        return None;
    }
    // SAFETY: whisper_lang_str returns a static NUL-terminated string for every
    // id in the whisper.cpp language table.
    copy_c_string(unsafe { sf_whisper_lang_str(id) }).map(LangCode::new)
}

/// The whisper.cpp engine with a loaded model.
///
/// whisper.cpp is not thread safe for a single context, so decode calls are
/// serialised by a mutex; the loaded model can still be shared between
/// threads.
pub struct WhisperCppEngine {
    context: *mut WhisperContextOpaque,
    info: ModelInfo,
    languages: Vec<LangCode>,
    decode_lock: Mutex<()>,
}

// SAFETY: every access to the raw context is serialised by `decode_lock`, and
// `sf_whisper_free` runs only when the engine is dropped.
unsafe impl Send for WhisperCppEngine {}
unsafe impl Sync for WhisperCppEngine {}

impl std::fmt::Debug for WhisperCppEngine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WhisperCppEngine")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl Drop for WhisperCppEngine {
    fn drop(&mut self) {
        if !self.context.is_null() {
            // SAFETY: the pointer came from sf_whisper_init and is freed once.
            unsafe { sf_whisper_free(self.context) };
        }
    }
}

/// Languages the product routes through whisper.cpp in T2.
fn product_languages() -> Vec<LangCode> {
    [
        "en", "es", "ja", "fr", "it", "de", "zh", "vi", "th", "ar", "ru", "pt", "ko", "hi", "ur",
        "te", "ta", "ml", "kn", "bn", "mr",
    ]
    .into_iter()
    .map(LangCode::new)
    .collect()
}

fn default_threads() -> i32 {
    std::thread::available_parallelism()
        .map(|count| count.get().min(8))
        .unwrap_or(4)
        .max(1) as i32
}

impl WhisperCppEngine {
    /// Load a whisper.cpp model from a path.
    ///
    /// The header is checked first, so a missing file, a foreign format and a
    /// Q5 model are typed errors rather than a whisper.cpp crash or a long
    /// failed load. When a GPU was requested (or chosen by
    /// [`Backend::Auto`]) and initialisation fails, the engine retries on the
    /// CPU and records the reason in [`ModelInfo::gpu_fallback`].
    pub fn new(path: impl AsRef<Path>, backend: Backend) -> Result<Self> {
        Self::new_with_options(
            path,
            EngineOptions {
                backend,
                ..EngineOptions::default()
            },
        )
    }

    /// Load a model with explicit engine options.
    pub fn new_with_options(path: impl AsRef<Path>, options: EngineOptions) -> Result<Self> {
        let path = path.as_ref();
        let header = inspect_model(path)?;
        let want_gpu = match options.backend {
            Backend::Cpu => false,
            Backend::Gpu | Backend::Auto => GPU_BACKEND_COMPILED,
        };
        let effective_flash = options.flash_attn && options.token_timing == TokenTiming::Plain;
        let preset = dtw_preset(&header, options.token_timing);
        let path_c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| SttError::InvalidModel("model path contains a NUL byte".to_string()))?;

        let mut gpu_fallback = None;
        let mut context = std::ptr::null_mut();
        if want_gpu {
            // SAFETY: path_c is NUL-terminated and the shim only reads it.
            context =
                unsafe { sf_whisper_init(path_c.as_ptr(), 1, effective_flash as c_int, preset) };
            let has_gpu = unsafe { sf_whisper_gpu_device() } != 0;
            if !context.is_null() && !has_gpu {
                // whisper.cpp keeps the CPU backend when asked for a GPU on a
                // machine without one; free it and load explicitly on the CPU
                // so the reported backend matches what runs.
                unsafe { sf_whisper_free(context) };
                context = std::ptr::null_mut();
                gpu_fallback = Some("no GPU device available; using the CPU".to_string());
            } else if context.is_null() {
                gpu_fallback = Some("GPU initialisation failed; using the CPU".to_string());
            }
        }
        if context.is_null() {
            // SAFETY: as above.
            context =
                unsafe { sf_whisper_init(path_c.as_ptr(), 0, effective_flash as c_int, preset) };
            if context.is_null() {
                return Err(SttError::ModelLoad(
                    "whisper.cpp could not load the model".to_string(),
                ));
            }
        }
        if matches!(options.backend, Backend::Gpu | Backend::Auto)
            && !GPU_BACKEND_COMPILED
            && gpu_fallback.is_none()
        {
            gpu_fallback = Some("this build has no GPU backend compiled in".to_string());
        }

        let backend_used = if want_gpu && gpu_fallback.is_none() {
            BackendUsed::Gpu
        } else {
            BackendUsed::Cpu
        };
        // SAFETY: context is non-null and owned by the engine.
        let (multilingual, n_vocab, n_audio_layers) = unsafe {
            (
                sf_whisper_is_multilingual(context) != 0,
                sf_whisper_n_vocab(context).max(0) as u32,
                sf_whisper_n_audio_layer(context).max(0) as u32,
            )
        };
        let info = ModelInfo {
            quantization: header.quantization().to_string(),
            multilingual,
            n_vocab,
            n_audio_layers,
            backend: backend_used,
            token_timing: options.token_timing,
            flash_attn: effective_flash,
            gpu_fallback,
        };

        Ok(Self {
            context,
            info,
            languages: product_languages(),
            decode_lock: Mutex::new(()),
        })
    }

    /// Information about the loaded model.
    pub fn model_info(&self) -> &ModelInfo {
        &self.info
    }

    fn validate_opts(opts: &DecodeOpts) -> Result<()> {
        if opts.beam_size == 0 || opts.beam_size > 8 {
            return Err(SttError::InvalidOption {
                field: "beam_size",
                reason: "must be between 1 and 8".to_string(),
            });
        }
        if !(0.0..=1.0).contains(&opts.temperature) || !opts.temperature.is_finite() {
            return Err(SttError::InvalidOption {
                field: "temperature",
                reason: "must be finite and between 0.0 and 1.0".to_string(),
            });
        }
        if !opts.temperature_increment.is_finite() || opts.temperature_increment < 0.0 {
            return Err(SttError::InvalidOption {
                field: "temperature_increment",
                reason: "must be finite and not negative".to_string(),
            });
        }
        if matches!(opts.threads, Some(0)) || matches!(opts.threads, Some(threads) if threads > 64)
        {
            return Err(SttError::InvalidOption {
                field: "threads",
                reason: "must be between 1 and 64".to_string(),
            });
        }
        Ok(())
    }
}

impl SttEngine for WhisperCppEngine {
    fn id(&self) -> &str {
        "whisper.cpp"
    }

    fn languages(&self) -> &[LangCode] {
        &self.languages
    }

    fn transcribe_window(&self, pcm16k: &[f32], opts: &DecodeOpts) -> Result<WindowResult> {
        Self::validate_opts(opts)?;
        if pcm16k.is_empty() {
            return Err(SttError::EmptyAudio);
        }
        if pcm16k.iter().any(|sample| !sample.is_finite()) {
            return Err(SttError::InvalidAudio(
                "samples must be finite (no NaN or infinity)".to_string(),
            ));
        }
        let n_samples = c_int::try_from(pcm16k.len()).map_err(|_| {
            SttError::InvalidAudio("window is longer than the engine accepts".to_string())
        })?;
        let threads = opts
            .threads
            .map(i32::from)
            .unwrap_or_else(default_threads)
            .max(1);
        let language = opts
            .language
            .as_ref()
            .map(|language| CString::new(whisper_language_code(language)).unwrap_or_default());
        let language_pointer = language
            .as_ref()
            .map(|value| value.as_ptr())
            .unwrap_or(std::ptr::null());

        let _guard = self
            .decode_lock
            .lock()
            .map_err(|_| SttError::Decode("engine lock is poisoned".to_string()))?;
        // SAFETY: the context is valid, the sample slice is alive for the call,
        // and the language pointer (when present) is NUL-terminated.
        let status = unsafe {
            sf_whisper_full(
                self.context,
                pcm16k.as_ptr(),
                n_samples,
                threads,
                opts.translate as c_int,
                opts.no_context as c_int,
                c_int::try_from(opts.beam_size).unwrap_or(1),
                opts.temperature,
                opts.temperature_increment,
                opts.suppress_non_speech as c_int,
                opts.token_timestamps as c_int,
                opts.single_segment as c_int,
                language_pointer,
            )
        };
        if status != 0 {
            return Err(SttError::Decode(format!("whisper_full returned {status}")));
        }

        // SAFETY: all calls read from the same live context and index values
        // returned by whisper.cpp.
        let segments = self.collect_segments()?;
        // SAFETY: as above.
        let detected = if opts.language.is_none() {
            whisper_language(unsafe { sf_whisper_full_lang_id(self.context) })
        } else {
            None
        };
        Ok(WindowResult {
            segments,
            language: opts.language.clone().or(detected),
            duration_ms: (pcm16k.len() as u64).saturating_mul(1000) / 16_000,
        })
    }
}

impl WhisperCppEngine {
    fn collect_segments(&self) -> Result<Vec<Segment>> {
        let count = unsafe { sf_whisper_n_segments(self.context) }.max(0);
        let end_of_text = unsafe { sf_whisper_token_eot(self.context) };
        let mut segments = Vec::with_capacity(count as usize);
        for index in 0..count {
            let text = unsafe { sf_whisper_segment_text(self.context, index) };
            let text = copy_c_string(text).unwrap_or_default();
            let mut tokens = Vec::new();
            let token_count = unsafe { sf_whisper_n_tokens(self.context, index) }.max(0);
            for token_index in 0..token_count {
                let id = unsafe { sf_whisper_token_id(self.context, index, token_index) };
                if id >= end_of_text {
                    continue;
                }
                let token_text = unsafe { sf_whisper_token_text(self.context, index, token_index) };
                tokens.push(Token {
                    text: copy_c_string(token_text).unwrap_or_default(),
                    start_ms: unsafe { sf_whisper_token_t0(self.context, index, token_index) }
                        .max(0) as u64
                        * 10,
                    end_ms: unsafe { sf_whisper_token_t1(self.context, index, token_index) }.max(0)
                        as u64
                        * 10,
                    probability: unsafe { sf_whisper_token_p(self.context, index, token_index) },
                    id: id.max(0) as u32,
                });
            }
            segments.push(Segment {
                start_ms: unsafe { sf_whisper_segment_t0(self.context, index) }.max(0) as u64 * 10,
                end_ms: unsafe { sf_whisper_segment_t1(self.context, index) }.max(0) as u64 * 10,
                text,
                no_speech_probability: Some(unsafe {
                    sf_whisper_segment_no_speech(self.context, index)
                }),
                tokens,
            });
        }
        Ok(segments)
    }
}
