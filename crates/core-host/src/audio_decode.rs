//! Fast decode for uncompressed PCM in QuickTime/ISO-BMFF media.
//!
//! Symphonia's MOV demuxer emits one packet per PCM frame, so a 15-minute
//! 48 kHz stereo track becomes 43 million tiny packets. That path is correct
//! but takes several seconds. The run's silence analysis only needs mono
//! source-rate PCM, so this module reads constant-size 16-bit PCM tracks
//! directly from the sample tables and falls back to `core-audio` for every
//! other container or codec.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use core_audio::Result;

/// Bytes that a single `moov` box may occupy before the fast path is skipped.
const MAX_MOOV_BYTES: u64 = 64 * 1024 * 1024;

/// Top-level QuickTime/ISO-BMFF box types accepted before parsing a file.
const CONTAINER_BOX_TYPES: [[u8; 4]; 9] = [
    *b"ftyp", *b"moov", *b"mdat", *b"free", *b"wide", *b"skip", *b"styp", *b"pnot", *b"uuid",
];

/// Decode media to mono 16 kHz audio for silence analysis.
///
/// Constant-size 16-bit PCM QuickTime tracks use a direct sample-table reader;
/// all other inputs go through `core-audio`'s decoder.
pub fn decode_mono_16k(path: impl AsRef<Path>) -> Result<Vec<f32>> {
    if let Some((sample_rate, mono)) = decode_quicktime_pcm(path.as_ref()) {
        return core_audio::resample_mono(&mono, sample_rate, 16_000);
    }
    core_audio::decode_mono_16k(path)
}

/// Decode a supported QuickTime/ISO-BMFF PCM track to mono audio at its source
/// sample rate.
///
/// Returns `None` for any container, sample format, or table shape the fast
/// path does not fully understand; callers then use the regular decoder.
pub fn decode_quicktime_pcm_mono(path: impl AsRef<Path>) -> Option<Vec<f32>> {
    decode_quicktime_pcm(path.as_ref()).map(|(_, mono)| mono)
}

fn decode_quicktime_pcm(path: &Path) -> Option<(u32, Vec<f32>)> {
    let info = analyze_quicktime(path)?;
    let mono = read_quicktime_mono(path, &info).ok()?;
    (mono.len() == info.frames).then_some((info.sample_rate, mono))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PcmEndian {
    Little,
    Big,
}

#[derive(Debug, Clone)]
struct QuickTimePcm {
    sample_rate: u32,
    channels: u16,
    frames: usize,
    endian: PcmEndian,
    chunks: Vec<(u64, u32)>,
}

fn analyze_quicktime(path: &Path) -> Option<QuickTimePcm> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    if file_len < 8 {
        return None;
    }

    let first = read_header(&mut file, 0, file_len)?;
    if !CONTAINER_BOX_TYPES.contains(&first.kind) {
        return None;
    }
    let mut moov = None;
    let mut pos = 0_u64;
    for _ in 0..1024 {
        if pos.checked_add(8)? > file_len {
            break;
        }
        let header = if pos == 0 {
            first
        } else {
            read_header(&mut file, pos, file_len)?
        };
        if &header.kind == b"moov" {
            let body_len = usize::try_from(header.size.checked_sub(header.header_len)?).ok()?;
            if (body_len as u64) > MAX_MOOV_BYTES {
                return None;
            }
            file.seek(SeekFrom::Start(header.data_start)).ok()?;
            let mut body = vec![0_u8; body_len];
            file.read_exact(&mut body).ok()?;
            moov = Some(body);
            break;
        }
        pos = header
            .data_start
            .checked_add(header.size.checked_sub(header.header_len)?)?;
    }
    let moov = moov?;

    let track = children(&moov, b"trak").find_map(parse_track)?;
    let bytes_per_frame = u64::from(track.channels).checked_mul(2)?;
    if track.sample_size != bytes_per_frame {
        return None;
    }
    let frames = usize::try_from(track.sample_count).ok()?;
    if frames == 0 {
        return Some(QuickTimePcm {
            sample_rate: track.sample_rate,
            channels: track.channels,
            frames: 0,
            endian: track.endian,
            chunks: Vec::new(),
        });
    }

    let mut chunks = Vec::new();
    let mut total_samples = 0_u64;
    let mut chunk_index = 0_usize;
    for (entry_index, &(first_chunk, samples_per_chunk)) in track.stsc.iter().enumerate() {
        let first = first_chunk.checked_sub(1)? as usize;
        if first != chunk_index {
            return None;
        }
        let next_first = track
            .stsc
            .get(entry_index + 1)
            .map(|entry| u64::from(entry.0))
            .unwrap_or(u64::MAX);
        while chunk_index < track.chunk_offsets.len() && (chunk_index as u64 + 1) < next_first {
            let samples = u64::from(samples_per_chunk);
            let bytes = samples.checked_mul(bytes_per_frame)?;
            let offset = track.chunk_offsets[chunk_index];
            if offset.checked_add(bytes)? > file_len {
                return None;
            }
            chunks.push((offset, samples_per_chunk));
            total_samples = total_samples.checked_add(samples)?;
            chunk_index += 1;
        }
    }
    if chunk_index != track.chunk_offsets.len() || total_samples != track.sample_count {
        return None;
    }

    Some(QuickTimePcm {
        sample_rate: track.sample_rate,
        channels: track.channels,
        frames,
        endian: track.endian,
        chunks,
    })
}

#[derive(Debug, Clone)]
struct TrackTables {
    sample_rate: u32,
    channels: u16,
    sample_size: u64,
    sample_count: u64,
    endian: PcmEndian,
    stsc: Vec<(u32, u32)>,
    chunk_offsets: Vec<u64>,
}

fn parse_track(trak: &[u8]) -> Option<TrackTables> {
    let mdia = children(trak, b"mdia").next()?;
    let handler = children(mdia, b"hdlr").next()?;
    if handler.get(8..12)? != b"soun" {
        return None;
    }
    let stbl = children(mdia, b"minf")
        .next()
        .and_then(|minf| children(minf, b"stbl").next())?;
    let (sample_rate, channels, endian) =
        parse_sample_description(children(stbl, b"stsd").next()?)?;

    let stsz = children(stbl, b"stsz").next()?;
    let sample_size = u64::from(read_u32(stsz, 4)?);
    let sample_count = u64::from(read_u32(stsz, 8)?);
    if sample_size == 0 {
        return None;
    }

    let stsc_body = children(stbl, b"stsc").next()?;
    let stsc_count = read_u32(stsc_body, 4)? as usize;
    if stsc_count == 0 || stsc_body.len() < 8 + stsc_count * 12 {
        return None;
    }
    let mut stsc: Vec<(u32, u32)> = Vec::with_capacity(stsc_count);
    for index in 0..stsc_count {
        let base = 8 + index * 12;
        let first_chunk = read_u32(stsc_body, base)?;
        let samples_per_chunk = read_u32(stsc_body, base + 4)?;
        let description_index = read_u32(stsc_body, base + 8)?;
        if samples_per_chunk == 0 || description_index != 1 || first_chunk == 0 {
            return None;
        }
        if index == 0 && first_chunk != 1 {
            return None;
        }
        if index > 0 && first_chunk <= stsc[index - 1].0 {
            return None;
        }
        stsc.push((first_chunk, samples_per_chunk));
    }

    let chunk_offsets = if let Some(stco) = children(stbl, b"stco").next() {
        parse_chunk_offsets_32(stco)?
    } else {
        parse_chunk_offsets_64(children(stbl, b"co64").next()?)?
    };
    if chunk_offsets.is_empty() {
        return None;
    }

    Some(TrackTables {
        sample_rate,
        channels,
        sample_size,
        sample_count,
        endian,
        stsc,
        chunk_offsets,
    })
}

fn parse_sample_description(stsd: &[u8]) -> Option<(u32, u16, PcmEndian)> {
    let entry_count = read_u32(stsd, 4)?;
    if entry_count == 0 {
        return None;
    }
    let entry = stsd.get(8..)?;
    let entry_size = read_u32(entry, 0)? as usize;
    if entry_size < 36 || entry.len() < entry_size {
        return None;
    }
    let format = entry.get(4..8)?;
    let version = u16::from_be_bytes(entry.get(16..18)?.try_into().ok()?);
    if version > 1 {
        return None;
    }
    let channels = u16::from_be_bytes(entry.get(24..26)?.try_into().ok()?);
    let sample_size = u16::from_be_bytes(entry.get(26..28)?.try_into().ok()?);
    let sample_rate = read_u32(entry, 32)? >> 16;
    if channels == 0 || channels > 8 || sample_size != 16 || sample_rate == 0 {
        return None;
    }
    let endian = match format {
        b"sowt" => PcmEndian::Little,
        b"twos" => PcmEndian::Big,
        _ => return None,
    };
    Some((sample_rate, channels, endian))
}

fn parse_chunk_offsets_32(stco: &[u8]) -> Option<Vec<u64>> {
    let count = read_u32(stco, 4)? as usize;
    if stco.len() < 8 + count * 4 {
        return None;
    }
    let mut offsets = Vec::with_capacity(count);
    for index in 0..count {
        offsets.push(u64::from(read_u32(stco, 8 + index * 4)?));
    }
    Some(offsets)
}

fn parse_chunk_offsets_64(co64: &[u8]) -> Option<Vec<u64>> {
    let count = read_u32(co64, 4)? as usize;
    if co64.len() < 8 + count * 8 {
        return None;
    }
    let mut offsets = Vec::with_capacity(count);
    for index in 0..count {
        let base = 8 + index * 8;
        let bytes: [u8; 8] = co64.get(base..base + 8)?.try_into().ok()?;
        offsets.push(u64::from_be_bytes(bytes));
    }
    Some(offsets)
}

fn read_quicktime_mono(path: &Path, info: &QuickTimePcm) -> io::Result<Vec<f32>> {
    if info.frames == 0 {
        return Ok(Vec::new());
    }
    let mut file = File::open(path)?;
    let channels = usize::from(info.channels);
    let bytes_per_frame = channels * 2;
    let mut mono = Vec::new();
    mono.try_reserve_exact(info.frames).map_err(|_| {
        io::Error::new(
            io::ErrorKind::OutOfMemory,
            "could not allocate decoded audio",
        )
    })?;
    let mut cursor = 0_u64;
    let mut bytes = Vec::new();
    for &(offset, samples) in &info.chunks {
        let count = samples as usize;
        let bytes_needed = count.checked_mul(bytes_per_frame).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "audio chunk is too large")
        })?;
        if offset != cursor {
            file.seek(SeekFrom::Start(offset))?;
        }
        bytes.resize(bytes_needed, 0);
        file.read_exact(&mut bytes)?;
        cursor = offset + bytes_needed as u64;
        for frame in bytes.chunks_exact(bytes_per_frame) {
            let mut sum = 0.0_f32;
            for sample in frame.as_chunks::<2>().0 {
                let raw = match info.endian {
                    PcmEndian::Little => i16::from_le_bytes(*sample),
                    PcmEndian::Big => i16::from_be_bytes(*sample),
                };
                sum += f32::from(raw) / 32768.0;
            }
            mono.push(sum / channels as f32);
        }
    }
    Ok(mono)
}

#[derive(Clone, Copy)]
struct BoxHeader {
    kind: [u8; 4],
    size: u64,
    header_len: u64,
    data_start: u64,
}

fn read_header(file: &mut File, pos: u64, file_len: u64) -> Option<BoxHeader> {
    if pos.checked_add(8)? > file_len {
        return None;
    }
    file.seek(SeekFrom::Start(pos)).ok()?;
    let mut head = [0_u8; 16];
    file.read_exact(&mut head[..8]).ok()?;
    let size32 = u32::from_be_bytes(head[0..4].try_into().ok()?);
    let mut kind = [0_u8; 4];
    kind.copy_from_slice(&head[4..8]);
    let (size, header_len) = if size32 == 1 {
        if pos.checked_add(16)? > file_len {
            return None;
        }
        file.read_exact(&mut head[8..16]).ok()?;
        (u64::from_be_bytes(head[8..16].try_into().ok()?), 16)
    } else if size32 == 0 {
        (file_len.checked_sub(pos)?, 8)
    } else {
        (u64::from(size32), 8)
    };
    let data_start = pos.checked_add(header_len)?;
    if size < header_len || data_start.checked_add(size - header_len)? > file_len {
        return None;
    }
    Some(BoxHeader {
        kind,
        size,
        header_len,
        data_start,
    })
}

fn children<'a>(parent: &'a [u8], kind: &'a [u8; 4]) -> impl Iterator<Item = &'a [u8]> + 'a {
    let mut pos = 0_usize;
    std::iter::from_fn(move || loop {
        if pos.checked_add(8)? > parent.len() {
            return None;
        }
        let size32 = u32::from_be_bytes(parent[pos..pos + 4].try_into().ok()?) as usize;
        let box_kind = parent.get(pos + 4..pos + 8)?;
        let (size, header_len) = if size32 == 1 {
            if pos + 16 > parent.len() {
                return None;
            }
            let size64 = u64::from_be_bytes(parent[pos + 8..pos + 16].try_into().ok()?);
            (usize::try_from(size64).ok()?, 16)
        } else if size32 == 0 {
            (parent.len().checked_sub(pos)?, 8)
        } else {
            (size32, 8)
        };
        if size < header_len || pos.checked_add(size)? > parent.len() {
            return None;
        }
        let body = &parent[pos + header_len..pos + size];
        let matched = box_kind == kind;
        pos += size;
        if matched {
            return Some(body);
        }
    })
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes(slice.try_into().ok()?))
}
