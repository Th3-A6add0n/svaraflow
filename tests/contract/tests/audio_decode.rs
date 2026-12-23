//! Fast QuickTime PCM decode tests for silence-analysis media.

use std::path::Path;

use core_audio::testing::WavFormat;
use core_host::{decode_mono_16k, decode_quicktime_pcm_mono};
use tempfile::tempdir;

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&((8 + body.len()) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn full_box(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(body);
    out
}

fn mov_pcm(
    sample_rate: u32,
    channels: u16,
    format: &[u8; 4],
    chunks: &[Vec<i16>],
) -> Vec<u8> {
    let per_chunk: Vec<u32> = chunks
        .iter()
        .map(|chunk| (chunk.len() / usize::from(channels)) as u32)
        .collect();
    let total_frames: u32 = per_chunk.iter().sum();
    let bytes_per_frame = channels * 2;

    let mut entry = Vec::new();
    entry.extend_from_slice(&36_u32.to_be_bytes());
    entry.extend_from_slice(format);
    entry.extend_from_slice(&[0_u8; 6]);
    entry.extend_from_slice(&1_u16.to_be_bytes());
    entry.extend_from_slice(&0_u16.to_be_bytes());
    entry.extend_from_slice(&0_u16.to_be_bytes());
    entry.extend_from_slice(&0_u32.to_be_bytes());
    entry.extend_from_slice(&channels.to_be_bytes());
    entry.extend_from_slice(&16_u16.to_be_bytes());
    entry.extend_from_slice(&0_u16.to_be_bytes());
    entry.extend_from_slice(&0_u16.to_be_bytes());
    entry.extend_from_slice(&(sample_rate << 16).to_be_bytes());
    let mut stsd = full_box(&1_u32.to_be_bytes());
    stsd.extend_from_slice(&entry);

    let mut stts = full_box(&1_u32.to_be_bytes());
    stts.extend_from_slice(&total_frames.to_be_bytes());
    stts.extend_from_slice(&1_u32.to_be_bytes());

    let mut stsc = full_box(&(per_chunk.len() as u32).to_be_bytes());
    for (index, frames) in per_chunk.iter().enumerate() {
        stsc.extend_from_slice(&((index + 1) as u32).to_be_bytes());
        stsc.extend_from_slice(&frames.to_be_bytes());
        stsc.extend_from_slice(&1_u32.to_be_bytes());
    }

    let mut stsz = full_box(&u32::from(bytes_per_frame).to_be_bytes());
    stsz.extend_from_slice(&total_frames.to_be_bytes());

    let mut hdlr = full_box(&[0_u8; 4]);
    hdlr.extend_from_slice(b"soun");
    hdlr.extend_from_slice(&[0_u8; 12]);
    hdlr.push(0);

    let ftyp = bx(b"ftyp", b"qt  \0\0\0\0qt  ");
    let make_moov = |offsets: &[u32]| {
        let mut stco = full_box(&(offsets.len() as u32).to_be_bytes());
        for offset in offsets {
            stco.extend_from_slice(&offset.to_be_bytes());
        }
        let stbl = bx(
            b"stbl",
            &[
                bx(b"stsd", &stsd),
                bx(b"stts", &stts),
                bx(b"stsc", &stsc),
                bx(b"stsz", &stsz),
                bx(b"stco", &stco),
            ]
            .concat(),
        );
        let minf = bx(b"minf", &stbl);
        let mdia = bx(b"mdia", &[bx(b"hdlr", &hdlr), minf].concat());
        bx(b"moov", &bx(b"trak", &mdia))
    };

    let placeholder = make_moov(&vec![0; chunks.len()]);
    let mdat_start = ftyp.len() + placeholder.len() + 8;
    let mut offsets = Vec::with_capacity(chunks.len());
    let mut cursor = mdat_start as u32;
    for chunk in chunks {
        offsets.push(cursor);
        cursor += (chunk.len() * 2) as u32;
    }
    let moov = make_moov(&offsets);
    assert_eq!(moov.len(), placeholder.len());
    let mut payload = Vec::new();
    for chunk in chunks {
        for value in chunk {
            if format == b"twos" {
                payload.extend_from_slice(&value.to_be_bytes());
            } else {
                payload.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    [ftyp, moov, bx(b"mdat", &payload)].concat()
}

fn write_file(directory: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, bytes).expect("write fixture");
    path
}

#[test]
fn quicktime_sowt_fast_path_decodes_chunks_and_resamples() {
    let directory = tempdir().expect("temp dir");
    let first: Vec<i16> = (0..480_usize)
        .flat_map(|frame| {
            let left = ((frame * 37) % 20_001) as i16 - 10_000;
            let right = -left / 2;
            [left, right]
        })
        .collect();
    let second: Vec<i16> = (480..800_usize)
        .flat_map(|frame| {
            let left = ((frame * 53) % 20_001) as i16 - 10_000;
            let right = -left / 2;
            [left, right]
        })
        .collect();
    let mov = mov_pcm(48_000, 2, b"sowt", &[first.clone(), second.clone()]);
    let path = write_file(directory.path(), "stereo.mov", &mov);

    let source = decode_quicktime_pcm_mono(&path).expect("fast path");
    assert_eq!(source.len(), 800);
    for frame in 0..800 {
        let left = if frame < 480 {
            first[frame * 2]
        } else {
            second[(frame - 480) * 2]
        };
        let right = if frame < 480 {
            first[frame * 2 + 1]
        } else {
            second[(frame - 480) * 2 + 1]
        };
        let expected = (f32::from(left) / 32768.0 + f32::from(right) / 32768.0) / 2.0;
        assert!(
            (source[frame] - expected).abs() < 1e-6,
            "frame {frame}: {} vs {expected}",
            source[frame]
        );
    }

    let resampled = decode_mono_16k(&path).expect("decode 16k");
    assert_eq!(resampled.len(), 267);
}

#[test]
fn quicktime_twos_fast_path_and_unsupported_format_fallback() {
    let directory = tempdir().expect("temp dir");
    let samples: Vec<i16> = (0..480).map(|index| (index - 240) as i16 * 100).collect();
    let mov = mov_pcm(48_000, 1, b"twos", std::slice::from_ref(&samples));
    let path = write_file(directory.path(), "mono.mov", &mov);
    let source = decode_quicktime_pcm_mono(&path).expect("big-endian fast path");
    assert_eq!(source.len(), 480);
    for (index, value) in samples.iter().enumerate() {
        assert_eq!(source[index], f32::from(*value) / 32768.0);
    }

    let unsupported = mov_pcm(48_000, 1, b"lpcm", &[samples]);
    let path = write_file(directory.path(), "lpcm.mov", &unsupported);
    assert!(decode_quicktime_pcm_mono(&path).is_none());
}

#[test]
fn wav_inputs_use_the_regular_decoder() {
    let directory = tempdir().expect("temp dir");
    let path = directory.path().join("tone.wav");
    let samples: Vec<f32> = (0..16_000)
        .map(|index| (index as f32 * 440.0 * 2.0 * std::f32::consts::PI / 16_000.0).sin() * 0.2)
        .collect();
    core_audio::testing::write_wav(&path, 16_000, 1, &samples, WavFormat::Pcm16)
        .expect("write wav");
    assert!(decode_quicktime_pcm_mono(&path).is_none());
    let decoded = decode_mono_16k(&path).expect("decode wav");
    assert_eq!(decoded.len(), 16_000);
    let worst = decoded
        .iter()
        .zip(samples.iter())
        .map(|(left, right)| (left - right).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 0.001, "worst sample error {worst}");
}
