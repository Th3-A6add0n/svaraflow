//! Model header validation, with synthetic headers so no model is needed.

use std::io::Write;

use core_stt::{inspect_model, SttError, GGML_FILE_MAGIC};
use tempfile::NamedTempFile;

fn header_bytes(magic: u32, n_vocab: u32, n_audio_layers: u32, ftype: u32) -> Vec<u8> {
    header_bytes_for_text_layers(magic, n_vocab, n_audio_layers, 4, ftype)
}

fn header_bytes_for_text_layers(
    magic: u32,
    n_vocab: u32,
    n_audio_layers: u32,
    n_text_layers: u32,
    ftype: u32,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [
        magic,
        n_vocab,
        1500,
        1280,
        20,
        n_audio_layers,
        448,
        1280,
        20,
        n_text_layers,
        128,
        ftype,
    ] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn write_raw(bytes: &[u8]) -> NamedTempFile {
    let mut file = NamedTempFile::new().expect("create temp file");
    file.write_all(bytes).expect("write temp file");
    file.flush().expect("flush temp file");
    file
}

fn write_file(bytes: &[u8]) -> NamedTempFile {
    // The validator rejects files below the smallest plausible model size.
    let mut padded = bytes.to_vec();
    padded.resize(1_000_000, 0);
    write_raw(&padded)
}

#[test]
fn reads_a_valid_q8_header() {
    let file = write_file(&header_bytes(GGML_FILE_MAGIC, 51_866, 32, 2007));
    let header = inspect_model(file.path()).expect("valid header");
    assert_eq!(header.n_vocab, 51_866);
    assert_eq!(header.n_audio_layers, 32);
    assert_eq!(header.n_text_layers, 4);
    assert_eq!(header.raw_ftype, 2007);
    assert_eq!(header.quantization(), "Q8_0");
    assert!(!header.is_q5());
}

#[test]
fn reads_the_full_large_v3_text_layer_count() {
    let file = write_file(&header_bytes_for_text_layers(
        GGML_FILE_MAGIC,
        51_866,
        32,
        32,
        2007,
    ));
    let header = inspect_model(file.path()).expect("valid large-v3 header");
    assert_eq!(header.n_text_layers, 32);
    assert_eq!(header.n_audio_layers, 32);
}

#[test]
fn reads_f16_and_f32_headers() {
    for (raw, name) in [(2001, "F16"), (2000, "F32")] {
        let file = write_file(&header_bytes(GGML_FILE_MAGIC, 51_866, 32, raw));
        let header = inspect_model(file.path()).expect("valid header");
        assert_eq!(header.quantization(), name);
        assert!(!header.is_q5());
    }
}

#[test]
fn rejects_q5_models_before_loading() {
    for (raw, name) in [(2008, "Q5_0"), (2009, "Q5_1")] {
        let file = write_file(&header_bytes(GGML_FILE_MAGIC, 51_866, 32, raw));
        let error = inspect_model(file.path()).expect_err("Q5 must be rejected");
        match error {
            SttError::UnsupportedQuantisation(found) => assert_eq!(found, name),
            other => panic!("expected UnsupportedQuantisation, got {other:?}"),
        }
    }
}

#[test]
fn rejects_a_bad_magic() {
    let file = write_file(&header_bytes(0xdead_beef, 51_866, 32, 2007));
    let error = inspect_model(file.path()).expect_err("bad magic must be rejected");
    assert!(matches!(error, SttError::InvalidModel(_)));
}

#[test]
fn rejects_a_truncated_header() {
    let file = write_raw(&[0x6c, 0x6d, 0x67, 0x67, 0x01]);
    let error = inspect_model(file.path()).expect_err("truncated header must be rejected");
    assert!(matches!(error, SttError::InvalidModel(_)));
}

#[test]
fn missing_file_is_a_typed_error() {
    let directory = tempfile::tempdir().expect("temp dir");
    let missing = directory.path().join("missing.bin");
    let error = inspect_model(&missing).expect_err("missing file must be rejected");
    assert!(matches!(error, SttError::MissingModel(_)));
}

#[test]
fn unknown_ftype_is_reported_without_panicking() {
    let file = write_file(&header_bytes(GGML_FILE_MAGIC, 51_866, 32, 2999));
    let header = inspect_model(file.path()).expect("unknown ftype is still a header");
    assert_eq!(header.quantization(), "unknown");
    assert!(!header.is_q5());
}
