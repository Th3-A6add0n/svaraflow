//! Decode, resample and mono conversion tests for `core-audio`.

mod common;

use std::fs;

use core_audio::testing::{interleave, sine_wave, WavFormat};
use core_audio::{decode_file, decode_mono_16k, resample_mono, AudioError};
use tempfile::tempdir;

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|value| value * value).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

fn rms_db(samples: &[f32]) -> f32 {
    20.0 * rms(samples).max(1e-12).log10()
}

#[test]
fn decodes_pcm16_wav() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(440.0, 48_000, 1000, 0.5);
    let path = common::wav_file(
        directory.path(),
        "tone16.wav",
        48_000,
        1,
        &signal,
        WavFormat::Pcm16,
    );

    let decoded = decode_file(&path).expect("decode wav");
    assert_eq!(decoded.sample_rate, 48_000);
    assert_eq!(decoded.channels, 1);
    assert_eq!(decoded.samples.len(), 48_000);
    assert!((rms(&decoded.samples) - 0.5 / 2.0_f32.sqrt()).abs() < 0.01);
    assert_eq!(decoded.duration_ms(), 1000);
}

#[test]
fn decodes_pcm24_wav() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(300.0, 44_100, 500, 0.25);
    let path = common::wav_file(
        directory.path(),
        "tone24.wav",
        44_100,
        1,
        &signal,
        WavFormat::Pcm24,
    );

    let decoded = decode_file(&path).expect("decode 24-bit wav");
    assert_eq!(decoded.sample_rate, 44_100);
    assert_eq!(decoded.channels, 1);
    assert_eq!(decoded.samples.len(), 22_050);
    assert!((rms(&decoded.samples) - 0.25 / 2.0_f32.sqrt()).abs() < 0.005);
}

#[test]
fn decodes_pcm32_wav() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(300.0, 32_000, 250, 0.8);
    let path = common::wav_file(
        directory.path(),
        "tone32.wav",
        32_000,
        1,
        &signal,
        WavFormat::Pcm32,
    );

    let decoded = decode_file(&path).expect("decode 32-bit wav");
    assert_eq!(decoded.sample_rate, 32_000);
    assert!((rms(&decoded.samples) - 0.8 / 2.0_f32.sqrt()).abs() < 0.01);
}

#[test]
fn decodes_float_wav() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(1000.0, 48_000, 100, 1.2);
    let path = common::wav_file(
        directory.path(),
        "tonef32.wav",
        48_000,
        1,
        &signal,
        WavFormat::Float32,
    );

    let decoded = decode_file(&path).expect("decode float wav");
    assert_eq!(decoded.sample_rate, 48_000);
    // Float WAV can exceed full scale and must not be clipped by the decoder.
    assert!(decoded.samples.iter().any(|value| value.abs() > 1.0));
}

#[test]
fn averages_multichannel_to_mono() {
    let directory = tempdir().expect("temp dir");
    let left = sine_wave(440.0, 48_000, 200, 0.5);
    let right = sine_wave(440.0, 48_000, 200, 0.1);
    let interleaved: Vec<f32> = left
        .iter()
        .zip(right.iter())
        .flat_map(|(left, right)| [*left, *right])
        .collect();
    let path = common::wav_file(
        directory.path(),
        "stereo.wav",
        48_000,
        2,
        &interleaved,
        WavFormat::Pcm16,
    );

    let decoded = decode_file(&path).expect("decode stereo wav");
    assert_eq!(decoded.channels, 2);
    let mono = decoded.to_mono();
    assert_eq!(mono.len(), 9_600);
    assert!((rms(&mono) - 0.3 / 2.0_f32.sqrt()).abs() < 0.01);
}

#[test]
fn averages_six_channels_to_mono() {
    let directory = tempdir().expect("temp dir");
    let mono = sine_wave(440.0, 48_000, 100, 0.6);
    let six = interleave(&mono, 6);
    let path = common::wav_file(
        directory.path(),
        "six.wav",
        48_000,
        6,
        &six,
        WavFormat::Pcm16,
    );
    let decoded = decode_file(&path).expect("decode six channels");
    assert_eq!(decoded.channels, 6);
    let mono = decoded.to_mono();
    assert_eq!(mono.len(), 4_800);
    assert!((rms(&mono) - 0.6 / 2.0_f32.sqrt()).abs() < 0.01);
}

#[test]
fn decodes_flac() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(440.0, 44_100, 400, 0.5);
    let path = common::flac_file(directory.path(), "tone.flac", 44_100, 1, &signal);

    let decoded = decode_file(&path).expect("decode flac");
    assert_eq!(decoded.sample_rate, 44_100);
    assert_eq!(decoded.channels, 1);
    assert!(!decoded.samples.is_empty());
    assert!((rms(&decoded.samples) - 0.5 / 2.0_f32.sqrt()).abs() < 0.01);
}

#[test]
fn decodes_mp3() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(440.0, 44_100, 800, 0.5);
    let path = common::mp3_file(directory.path(), "tone.mp3", 44_100, 1, &signal);

    let decoded = decode_file(&path).expect("decode mp3");
    assert_eq!(decoded.sample_rate, 44_100);
    assert_eq!(decoded.channels, 1);
    assert!(decoded.samples.len() > 30_000);
    let body = &decoded.samples[5_000..30_000];
    assert!((rms(body) - 0.5 / 2.0_f32.sqrt()).abs() < 0.05);
}

#[test]
fn decodes_ogg_vorbis() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(440.0, 48_000, 600, 0.5);
    let path = common::ogg_file(directory.path(), "tone.ogg", 48_000, 1, &signal);

    let decoded = decode_file(&path).expect("decode ogg");
    assert_eq!(decoded.sample_rate, 48_000);
    assert_eq!(decoded.channels, 1);
    assert!(decoded.samples.len() > 20_000);
    let body = &decoded.samples[2_000..20_000];
    assert!((rms(body) - 0.5 / 2.0_f32.sqrt()).abs() < 0.05);
}

fn check_aac_container(brand: &[u8; 4], extension: &str) {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(440.0, 48_000, 700, 0.5);
    let adts = common::aac_adts(48_000, 1, &signal);
    let path = directory.path().join(format!("tone.{extension}"));
    common::write_aac_container(&path, brand, &adts).expect("mux AAC");

    let decoded = decode_file(&path).expect("decode AAC in MP4");
    assert_eq!(decoded.sample_rate, 48_000, "brand {brand:?}");
    assert_eq!(decoded.channels, 1, "brand {brand:?}");
    assert!(!decoded.samples.is_empty(), "brand {brand:?}");
    // The encoder delay makes the first frame silence; inspect the body.
    let body = &decoded.samples[2_000..decoded.samples.len().min(30_000)];
    assert!(rms(body) > 0.2, "brand {brand:?} has no signal");
}

#[test]
fn decodes_aac_in_m4a() {
    check_aac_container(b"M4A ", "m4a");
}

#[test]
fn decodes_aac_in_mp4() {
    check_aac_container(b"isom", "mp4");
}

#[test]
fn decodes_aac_in_mov() {
    check_aac_container(b"qt  ", "mov");
}

#[test]
fn reports_missing_media() {
    let directory = tempdir().expect("temp dir");
    let missing = directory.path().join("absent.wav");
    match decode_file(&missing) {
        Err(AudioError::MissingMedia(path)) => assert!(path.ends_with("absent.wav")),
        other => panic!("expected MissingMedia, got {other:?}"),
    }
}

#[test]
fn reports_unsupported_media_without_panicking() {
    let directory = tempdir().expect("temp dir");
    let path = directory.path().join("not-audio.bin");
    fs::write(&path, b"this is definitely not an audio container").expect("write junk");
    match decode_file(&path) {
        Err(AudioError::Unsupported(_) | AudioError::Decode(_)) => {}
        other => panic!("expected Unsupported or Decode, got {other:?}"),
    }
}

#[test]
fn truncated_wav_does_not_panic() {
    let directory = tempdir().expect("temp dir");
    let signal = sine_wave(440.0, 16_000, 1000, 0.5);
    let path = common::wav_file(
        directory.path(),
        "truncated.wav",
        16_000,
        1,
        &signal,
        WavFormat::Pcm16,
    );
    let mut bytes = fs::read(&path).expect("read wav");
    bytes.truncate(200);
    fs::write(&path, bytes).expect("write truncated wav");
    let _ = decode_file(&path);
}

#[test]
fn resamples_to_16k_and_preserves_length() {
    let signal = sine_wave(1000.0, 48_000, 1000, 0.5);
    let output = resample_mono(&signal, 48_000, 16_000).expect("resample");
    assert_eq!(output.len(), 16_000);
    let body = &output[100..15_900];
    assert!((rms_db(body) - rms_db(&signal)).abs() < 0.5);
}

#[test]
fn resampling_identity_returns_input() {
    let signal = sine_wave(440.0, 16_000, 100, 0.5);
    let output = resample_mono(&signal, 16_000, 16_000).expect("resample");
    assert_eq!(output, signal);
}

#[test]
fn ten_kilohertz_is_rejected_when_downsampling() {
    let signal = sine_wave(10_000.0, 48_000, 1000, 0.5);
    let output = resample_mono(&signal, 48_000, 16_000).expect("resample");
    let body = &output[100..15_900];
    let attenuation = rms_db(body) - rms_db(&signal);
    assert!(
        attenuation <= -40.0,
        "10 kHz alias attenuation was only {attenuation:.1} dB"
    );
}

#[test]
fn resamples_empty_and_rejects_zero_rates() {
    assert!(resample_mono(&[], 48_000, 16_000)
        .expect("empty")
        .is_empty());
    assert!(resample_mono(&[0.0], 0, 16_000).is_err());
    assert!(resample_mono(&[0.0], 48_000, 0).is_err());
}

#[test]
fn decodes_stereo_16k_wav_to_mono() {
    let directory = tempdir().expect("temp dir");
    let mono = sine_wave(500.0, 16_000, 300, 0.4);
    let stereo = interleave(&mono, 2);
    let path = common::wav_file(
        directory.path(),
        "stereo16.wav",
        16_000,
        2,
        &stereo,
        WavFormat::Pcm16,
    );
    let output = decode_mono_16k(&path).expect("decode mono");
    assert_eq!(output.len(), 4_800);
    assert!((rms(&output) - 0.4 / 2.0_f32.sqrt()).abs() < 0.01);
}
