//! Helpers for tests and benchmarks, enabled by the `testing` feature.
//!
//! Nothing here is compiled into release builds. The writers are deliberately
//! small and dependency-free so tests can generate their own temporary audio
//! instead of committing media files.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// Sample format for [`write_wav`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavFormat {
    /// Signed 16-bit little-endian PCM.
    Pcm16,
    /// Signed 24-bit little-endian PCM.
    Pcm24,
    /// Signed 32-bit little-endian PCM.
    Pcm32,
    /// 32-bit IEEE float.
    Float32,
}

impl WavFormat {
    fn bits(self) -> u16 {
        match self {
            WavFormat::Pcm16 => 16,
            WavFormat::Pcm24 => 24,
            WavFormat::Pcm32 | WavFormat::Float32 => 32,
        }
    }

    fn tag(self) -> u16 {
        match self {
            WavFormat::Float32 => 3,
            _ => 1,
        }
    }
}

/// A mono sine wave in `[-amplitude, amplitude]`.
pub fn sine_wave(freq_hz: f32, sample_rate: u32, milliseconds: u32, amplitude: f32) -> Vec<f32> {
    let frames = (u64::from(sample_rate) * u64::from(milliseconds) / 1000) as usize;
    let step = 2.0 * std::f32::consts::PI * freq_hz / sample_rate as f32;
    (0..frames)
        .map(|index| amplitude * (index as f32 * step).sin())
        .collect()
}

/// A deterministic pseudo-random noise burst from a small LCG.
pub fn white_noise(seed: u64, frames: usize, amplitude: f32) -> Vec<f32> {
    let mut state = seed | 1;
    (0..frames)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let value = ((state >> 33) as i32 as f32) / (u32::MAX as f32 / 2.0);
            value * amplitude
        })
        .collect()
}

/// Repeat every channel sample into an interleaved buffer.
pub fn interleave(mono: &[f32], channels: u16) -> Vec<f32> {
    if channels <= 1 {
        return mono.to_vec();
    }
    let mut output = Vec::with_capacity(mono.len() * usize::from(channels));
    for sample in mono {
        for _ in 0..channels {
            output.push(*sample);
        }
    }
    output
}

/// Write interleaved samples to a WAV file.
///
/// Samples are interpreted as `f32` in the nominal `[-1.0, 1.0]` range and
/// clamped before integer conversion. This writes the WAV containers the
/// decoder tests need without pulling an encoder into the shipping crate.
pub fn write_wav(
    path: impl AsRef<Path>,
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
    format: WavFormat,
) -> io::Result<()> {
    let bits = format.bits();
    let block_align = channels * (bits / 8);
    let data_len = samples.len() as u32 * u32::from(bits / 8);
    let byte_rate = sample_rate * u32::from(block_align);

    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + data_len).to_le_bytes())?;
    file.write_all(b"WAVE")?;
    file.write_all(b"fmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&format.tag().to_le_bytes())?;
    file.write_all(&channels.to_le_bytes())?;
    file.write_all(&sample_rate.to_le_bytes())?;
    file.write_all(&byte_rate.to_le_bytes())?;
    file.write_all(&block_align.to_le_bytes())?;
    file.write_all(&bits.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&data_len.to_le_bytes())?;

    for sample in samples {
        match format {
            WavFormat::Pcm16 => {
                let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
                file.write_all(&value.to_le_bytes())?;
            }
            WavFormat::Pcm24 => {
                let value = (sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                file.write_all(&value.to_le_bytes()[..3])?;
            }
            WavFormat::Pcm32 => {
                let value =
                    (f64::from(sample.clamp(-1.0, 1.0)) * f64::from(i32::MAX)).round() as i32;
                file.write_all(&value.to_le_bytes())?;
            }
            WavFormat::Float32 => {
                file.write_all(&sample.to_le_bytes())?;
            }
        }
    }
    file.flush()
}
