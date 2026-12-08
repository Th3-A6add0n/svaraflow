//! Engine construction, option defaults and typed load errors.

use std::io::Write;

use core_stt::{
    Backend, BackendUsed, DecodeOpts, LangCode, SttError, WhisperCppEngine, GGML_FILE_MAGIC,
};
use tempfile::NamedTempFile;

fn header_bytes(ftype: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [
        GGML_FILE_MAGIC,
        51_866u32,
        1500,
        1280,
        20,
        32,
        448,
        1280,
        20,
        4,
        128,
        ftype,
    ] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn write_file(bytes: &[u8]) -> NamedTempFile {
    // The validator rejects files below the smallest plausible model size.
    let mut padded = bytes.to_vec();
    padded.resize(1_000_000, 0);
    let mut file = NamedTempFile::new().expect("create temp file");
    file.write_all(&padded).expect("write temp file");
    file.flush().expect("flush temp file");
    file
}

#[test]
fn missing_model_is_reported() {
    let directory = tempfile::tempdir().expect("temp dir");
    let missing = directory.path().join("model.bin");
    let error = WhisperCppEngine::new(&missing, Backend::Cpu).expect_err("must fail");
    assert!(matches!(error, SttError::MissingModel(_)));
}

#[test]
fn q5_model_is_reported() {
    let file = write_file(&header_bytes(2008));
    let error = WhisperCppEngine::new(file.path(), Backend::Cpu).expect_err("must fail");
    assert!(matches!(error, SttError::UnsupportedQuantisation(_)));
}

#[test]
fn foreign_file_is_reported() {
    let file = write_file(b"not a ggml model");
    let error = WhisperCppEngine::new(file.path(), Backend::Cpu).expect_err("must fail");
    assert!(matches!(error, SttError::InvalidModel(_)));
}

#[test]
fn a_valid_header_with_a_bad_body_fails_to_load_without_panicking() {
    let file = write_file(&header_bytes(2007));
    let error = WhisperCppEngine::new(file.path(), Backend::Cpu).expect_err("must fail");
    assert!(matches!(error, SttError::ModelLoad(_)));
}

#[test]
fn decode_defaults_are_the_measured_greedy_settings() {
    let options = DecodeOpts::default();
    assert!(options.language.is_none());
    assert_eq!(options.beam_size, 1);
    assert_eq!(options.temperature, 0.0);
    assert_eq!(options.temperature_increment, 0.0);
    assert!(!options.no_context);
    assert!(options.suppress_non_speech);
    assert!(options.token_timestamps);
    assert!(!options.translate);
    assert!(!options.single_segment);
    assert!(options.threads.is_none());
}

#[test]
fn for_language_keeps_the_measured_defaults() {
    let options = DecodeOpts::for_language("hinglish");
    assert_eq!(options.language, Some(LangCode::new("hinglish")));
    assert_eq!(options.beam_size, 1);
}

#[test]
fn hinglish_uses_the_english_whisper_token() {
    assert_eq!(
        core_stt::whisper_language_code(&LangCode::new("hinglish")),
        "en"
    );
    assert_eq!(core_stt::whisper_language_code(&LangCode::new("hi")), "hi");
    assert_eq!(core_stt::whisper_language_code(&LangCode::new("en")), "en");
}

#[test]
fn language_codes_are_transparent_json_strings() {
    let code = LangCode::new("hinglish");
    let json = serde_json::to_string(&code).expect("serialise");
    assert_eq!(json, "\"hinglish\"");
    let back: LangCode = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, code);
    assert!(back.is_hinglish());
    assert!(!LangCode::new("hi").is_hinglish());
    assert_eq!(back.to_string(), "hinglish");
}

#[test]
fn backend_used_serialises_in_camel_case() {
    let json = serde_json::to_string(&BackendUsed::Cpu).expect("serialise");
    assert_eq!(json, "\"cpu\"");
}
