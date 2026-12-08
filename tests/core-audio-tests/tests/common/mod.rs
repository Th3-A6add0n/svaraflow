//! Shared test helpers: generate temporary media files with pure-Rust
//! encoders so no audio is committed to the repository.

#![allow(dead_code)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use core_audio::testing::{interleave, write_wav, WavFormat};

pub const RATE: u32 = 48_000;

pub fn wav_file(
    directory: &Path,
    name: &str,
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
    format: WavFormat,
) -> PathBuf {
    let path = directory.join(name);
    write_wav(&path, sample_rate, channels, samples, format).expect("write temporary wav");
    path
}

pub fn flac_file(
    directory: &Path,
    name: &str,
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
) -> PathBuf {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;

    let path = directory.join(name);
    let integers: Vec<i32> = samples
        .iter()
        .map(|value| (value.clamp(-1.0, 1.0) * f64::from(i16::MAX) as f32).round() as i32)
        .collect();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .expect("default FLAC encoder config is valid");
    let source = flacenc::source::MemSource::from_samples(
        &integers,
        usize::from(channels),
        16,
        sample_rate as usize,
    );
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .expect("encode FLAC");
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).expect("serialise FLAC");
    let mut bytes = sink.as_slice().to_vec();
    // flacenc declares the true minimum block length (the final short frame)
    // in STREAMINFO while writing fixed-block-size frame headers. Symphonia
    // treats that combination as a contradiction; set the minimum equal to
    // the maximum, which is exactly what the reference encoder does when the
    // last block is the only short one.
    if bytes.len() >= 12 && &bytes[..4] == b"fLaC" {
        let maximum = u16::from_be_bytes([bytes[10], bytes[11]]);
        bytes[8..10].copy_from_slice(&maximum.to_be_bytes());
    }
    fs::write(&path, bytes).expect("write flac");
    path
}

pub fn mp3_file(
    directory: &Path,
    name: &str,
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
) -> PathBuf {
    use rusty_mp3::{Mp3Encoder, Mp3EncoderConfig};

    let path = directory.join(name);
    let mut encoder = Mp3Encoder::new(Mp3EncoderConfig {
        bitrate_kbps: 128,
        vbr_quality: None,
    });
    encoder
        .push_pcm_f32(samples, channels, sample_rate)
        .expect("push MP3 PCM");
    encoder.finish();
    let mut bytes = Vec::new();
    loop {
        match encoder.next_packet() {
            Ok(packet) => bytes.extend_from_slice(&packet),
            Err(rusty_mp3::Error::Again | rusty_mp3::Error::Eof) => break,
            Err(error) => panic!("MP3 encode failed: {error}"),
        }
    }
    fs::write(&path, bytes).expect("write mp3");
    path
}

pub fn ogg_file(
    directory: &Path,
    name: &str,
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
) -> PathBuf {
    use oxivorbis::{Channels, Options, SampleRate};

    let path = directory.join(name);
    let rate = match sample_rate {
        48_000 => SampleRate::HZ_48000,
        44_100 => SampleRate::HZ_44100,
        other => panic!("unsupported OGG test rate {other}"),
    };
    let channels = if channels == 1 {
        Channels::MONO
    } else {
        Channels::STEREO
    };
    let bytes = oxivorbis::encode_f32(samples, rate, channels, &Options::default());
    fs::write(&path, bytes).expect("write ogg");
    path
}

/// Encode AAC-LC ADTS bytes with a pure-Rust encoder.
pub fn aac_adts(sample_rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
    use oxideav_aac::encoder::{EncoderConfig, StreamEncoder};

    let integers: Vec<i16> = samples
        .iter()
        .map(|value| (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16)
        .collect();
    let mut encoder = StreamEncoder::new(EncoderConfig {
        sample_rate,
        channels: channels as u8,
        bitrate: 128_000,
    })
    .expect("create AAC encoder");
    encoder.encode_all(&integers).expect("encode AAC")
}

/// A raw AAC access unit taken from an ADTS frame.
struct AdtsFrame<'a> {
    raw: &'a [u8],
    sample_rate: u32,
    channels: u16,
}

fn split_adts(bytes: &[u8]) -> Vec<AdtsFrame<'_>> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let mut frames = Vec::new();
    let mut offset = 0;
    while offset + 7 <= bytes.len() {
        if bytes[offset] != 0xFF || (bytes[offset + 1] & 0xF0) != 0xF0 {
            offset += 1;
            continue;
        }
        let protection_absent = bytes[offset + 1] & 1 == 1;
        let header_len = if protection_absent { 7 } else { 9 };
        let rate_index = usize::from((bytes[offset + 2] >> 2) & 0x0F);
        let channels = u16::from(((bytes[offset + 2] & 1) << 2) | ((bytes[offset + 3] >> 6) & 3));
        let frame_len = (usize::from(bytes[offset + 3] & 0x03) << 11)
            | (usize::from(bytes[offset + 4]) << 3)
            | (usize::from(bytes[offset + 5]) >> 5);
        if frame_len < header_len || offset + frame_len > bytes.len() {
            break;
        }
        let rate = RATES
            .get(rate_index)
            .copied()
            .expect("valid ADTS sample-rate index");
        let raw = &bytes[offset + header_len..offset + frame_len];
        frames.push(AdtsFrame {
            raw,
            sample_rate: rate,
            channels,
        });
        offset += frame_len;
    }
    frames
}

fn audio_specific_config(sample_rate: u32, channels: u16) -> [u8; 2] {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let index = RATES
        .iter()
        .position(|rate| *rate == sample_rate)
        .expect("AAC test rate must be in the MPEG-4 table") as u8;
    let object_type: u8 = 2; // AAC-LC
    let value = (u16::from(object_type) << 11) | (u16::from(index) << 7) | (channels << 3);
    value.to_be_bytes()
}

fn full_box(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(4 + payload.len());
    body.push(version);
    body.extend_from_slice(&flags.to_be_bytes()[1..]);
    body.extend_from_slice(payload);
    plain_box(kind, &body)
}

fn plain_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn descriptor(tag: u8, payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() < 128, "test descriptors stay one byte long");
    let mut out = Vec::with_capacity(2 + payload.len());
    out.push(tag);
    out.push(payload.len() as u8);
    out.extend_from_slice(payload);
    out
}

fn esds(sample_rate: u32, channels: u16) -> Vec<u8> {
    let asc = audio_specific_config(sample_rate, channels);
    let mut decoder = Vec::new();
    decoder.push(0x40); // MPEG-4 audio
    decoder.push(0x15); // audio stream, 0x05 << 2 | 1
    decoder.extend_from_slice(&[0x00, 0x18, 0x00]); // buffer size 6144
    decoder.extend_from_slice(&128_000_u32.to_be_bytes());
    decoder.extend_from_slice(&128_000_u32.to_be_bytes());
    decoder.extend_from_slice(&descriptor(0x05, &asc));
    let decoder = descriptor(0x04, &decoder);
    let sl = descriptor(0x06, &[0x02]);
    let mut es = Vec::new();
    es.extend_from_slice(&[0x00, 0x01]); // ES_ID
    es.push(0x00); // no dependency or URL
    es.extend_from_slice(&decoder);
    es.extend_from_slice(&sl);
    full_box(b"esds", 0, 0, &descriptor(0x03, &es))
}

fn mp4a_entry(sample_rate: u32, channels: u16) -> Vec<u8> {
    let mut entry = Vec::new();
    entry.extend_from_slice(&[0; 6]); // reserved
    entry.extend_from_slice(&1_u16.to_be_bytes()); // data reference index
    entry.extend_from_slice(&[0; 8]); // reserved
    entry.extend_from_slice(&channels.to_be_bytes());
    entry.extend_from_slice(&16_u16.to_be_bytes());
    entry.extend_from_slice(&0_u16.to_be_bytes()); // pre-defined
    entry.extend_from_slice(&0_u16.to_be_bytes()); // reserved
    entry.extend_from_slice(&(sample_rate << 16).to_be_bytes());
    entry.extend_from_slice(&esds(sample_rate, channels));
    plain_box(b"mp4a", &entry)
}

fn stbl(sample_rate: u32, channels: u16, sizes: &[u32], chunk_offset: u32) -> Vec<u8> {
    let mut stsd_payload = Vec::new();
    stsd_payload.extend_from_slice(&1_u32.to_be_bytes());
    stsd_payload.extend_from_slice(&mp4a_entry(sample_rate, channels));
    let stsd = full_box(b"stsd", 0, 0, &stsd_payload);

    let mut stts_payload = Vec::new();
    stts_payload.extend_from_slice(&1_u32.to_be_bytes());
    stts_payload.extend_from_slice(&(sizes.len() as u32).to_be_bytes());
    stts_payload.extend_from_slice(&1024_u32.to_be_bytes());
    let stts = full_box(b"stts", 0, 0, &stts_payload);

    let mut stsc_payload = Vec::new();
    stsc_payload.extend_from_slice(&1_u32.to_be_bytes());
    stsc_payload.extend_from_slice(&1_u32.to_be_bytes());
    stsc_payload.extend_from_slice(&(sizes.len() as u32).to_be_bytes());
    stsc_payload.extend_from_slice(&1_u32.to_be_bytes());
    let stsc = full_box(b"stsc", 0, 0, &stsc_payload);

    let mut stsz_payload = Vec::new();
    stsz_payload.extend_from_slice(&0_u32.to_be_bytes());
    stsz_payload.extend_from_slice(&(sizes.len() as u32).to_be_bytes());
    for size in sizes {
        stsz_payload.extend_from_slice(&size.to_be_bytes());
    }
    let stsz = full_box(b"stsz", 0, 0, &stsz_payload);

    let mut stco_payload = Vec::new();
    stco_payload.extend_from_slice(&1_u32.to_be_bytes());
    stco_payload.extend_from_slice(&chunk_offset.to_be_bytes());
    let stco = full_box(b"stco", 0, 0, &stco_payload);

    let mut payload = Vec::new();
    payload.extend_from_slice(&stsd);
    payload.extend_from_slice(&stts);
    payload.extend_from_slice(&stsc);
    payload.extend_from_slice(&stsz);
    payload.extend_from_slice(&stco);
    plain_box(b"stbl", &payload)
}

fn moov(sample_rate: u32, channels: u16, sizes: &[u32], chunk_offset: u32) -> Vec<u8> {
    let frames = sizes.len() as u64;
    let media_duration = frames * 1024;
    let movie_duration = media_duration * 1000 / u64::from(sample_rate);

    let identity = [
        0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00,
        0x00, 0x00,
    ];

    let mut mvhd_payload = Vec::new();
    mvhd_payload.extend_from_slice(&0_u32.to_be_bytes()); // creation
    mvhd_payload.extend_from_slice(&0_u32.to_be_bytes()); // modification
    mvhd_payload.extend_from_slice(&1000_u32.to_be_bytes()); // movie timescale
    mvhd_payload.extend_from_slice(&(movie_duration as u32).to_be_bytes());
    mvhd_payload.extend_from_slice(&0x0001_0000_u32.to_be_bytes()); // rate 1.0
    mvhd_payload.extend_from_slice(&0x0100_u16.to_be_bytes()); // volume
    mvhd_payload.extend_from_slice(&0_u16.to_be_bytes());
    mvhd_payload.extend_from_slice(&[0; 8]);
    mvhd_payload.extend_from_slice(&identity);
    mvhd_payload.extend_from_slice(&[0; 24]);
    mvhd_payload.extend_from_slice(&2_u32.to_be_bytes()); // next track id
    let mvhd = full_box(b"mvhd", 0, 0, &mvhd_payload);

    let mut tkhd_payload = Vec::new();
    tkhd_payload.extend_from_slice(&0_u32.to_be_bytes());
    tkhd_payload.extend_from_slice(&0_u32.to_be_bytes());
    tkhd_payload.extend_from_slice(&1_u32.to_be_bytes()); // track id
    tkhd_payload.extend_from_slice(&0_u32.to_be_bytes()); // reserved
    tkhd_payload.extend_from_slice(&(movie_duration as u32).to_be_bytes());
    tkhd_payload.extend_from_slice(&[0; 8]);
    tkhd_payload.extend_from_slice(&0_u16.to_be_bytes()); // layer
    tkhd_payload.extend_from_slice(&0_u16.to_be_bytes()); // alternate group
    tkhd_payload.extend_from_slice(&0x0100_u16.to_be_bytes()); // volume
    tkhd_payload.extend_from_slice(&0_u16.to_be_bytes());
    tkhd_payload.extend_from_slice(&identity);
    tkhd_payload.extend_from_slice(&0_u32.to_be_bytes()); // width
    tkhd_payload.extend_from_slice(&0_u32.to_be_bytes()); // height
    let tkhd = full_box(b"tkhd", 0, 7, &tkhd_payload);

    let mut mdhd_payload = Vec::new();
    mdhd_payload.extend_from_slice(&0_u32.to_be_bytes());
    mdhd_payload.extend_from_slice(&0_u32.to_be_bytes());
    mdhd_payload.extend_from_slice(&sample_rate.to_be_bytes());
    mdhd_payload.extend_from_slice(&(media_duration as u32).to_be_bytes());
    mdhd_payload.extend_from_slice(&0x55C4_u16.to_be_bytes()); // language "und"
    mdhd_payload.extend_from_slice(&0_u16.to_be_bytes());
    let mdhd = full_box(b"mdhd", 0, 0, &mdhd_payload);

    let mut hdlr_payload = Vec::new();
    hdlr_payload.extend_from_slice(&0_u32.to_be_bytes());
    hdlr_payload.extend_from_slice(b"soun");
    hdlr_payload.extend_from_slice(&[0; 12]);
    hdlr_payload.extend_from_slice(b"SoundHandler\0");
    let hdlr = full_box(b"hdlr", 0, 0, &hdlr_payload);

    let smhd = full_box(b"smhd", 0, 0, &[0; 4]);
    let url = full_box(b"url ", 0, 1, &[]);
    let mut dref_payload = Vec::new();
    dref_payload.extend_from_slice(&1_u32.to_be_bytes());
    dref_payload.extend_from_slice(&url);
    let dref = full_box(b"dref", 0, 0, &dref_payload);
    let dinf = plain_box(b"dinf", &dref);

    let stbl = stbl(sample_rate, channels, sizes, chunk_offset);
    let mut minf_payload = Vec::new();
    minf_payload.extend_from_slice(&smhd);
    minf_payload.extend_from_slice(&dinf);
    minf_payload.extend_from_slice(&stbl);
    let minf = plain_box(b"minf", &minf_payload);

    let mut mdia_payload = Vec::new();
    mdia_payload.extend_from_slice(&mdhd);
    mdia_payload.extend_from_slice(&hdlr);
    mdia_payload.extend_from_slice(&minf);
    let mdia = plain_box(b"mdia", &mdia_payload);

    let mut trak_payload = Vec::new();
    trak_payload.extend_from_slice(&tkhd);
    trak_payload.extend_from_slice(&mdia);
    let trak = plain_box(b"trak", &trak_payload);

    let mut payload = Vec::new();
    payload.extend_from_slice(&mvhd);
    payload.extend_from_slice(&trak);
    plain_box(b"moov", &payload)
}

fn ftyp(brand: &[u8; 4]) -> Vec<u8> {
    let compatible: &[&[u8; 4]] = match brand {
        b"M4A " => &[b"M4A ", b"isom", b"iso2"],
        b"qt  " => &[b"qt  "],
        _ => &[b"isom", b"iso2", b"mp41"],
    };
    let mut payload = Vec::new();
    payload.extend_from_slice(brand);
    payload.extend_from_slice(&0_u32.to_be_bytes());
    for entry in compatible {
        payload.extend_from_slice(*entry);
    }
    plain_box(b"ftyp", &payload)
}

/// Mux AAC-LC ADTS bytes into an M4A, MP4 or MOV file.
///
/// The container is the small non-fragmented layout Symphonia's ISO/MP4
/// demuxer reads: `ftyp`, one `mdat` chunk holding the raw access units,
/// then `moov` with a single audio track. Three brand presets exercise the
/// M4A, MP4 and QuickTime paths.
pub fn write_aac_container(path: impl AsRef<Path>, brand: &[u8; 4], adts: &[u8]) -> io::Result<()> {
    let frames = split_adts(adts);
    assert!(!frames.is_empty(), "AAC encoder produced no frames");
    let sample_rate = frames[0].sample_rate;
    let channels = frames[0].channels;
    assert!(frames.iter().all(|frame| frame.sample_rate == sample_rate));
    assert!(frames.iter().all(|frame| frame.channels == channels));

    let ftyp = ftyp(brand);
    let mut mdat_payload = Vec::new();
    let mut sizes = Vec::with_capacity(frames.len());
    for frame in &frames {
        sizes.push(frame.raw.len() as u32);
        mdat_payload.extend_from_slice(frame.raw);
    }
    let chunk_offset = (ftyp.len() + 8) as u32;
    let moov = moov(sample_rate, channels, &sizes, chunk_offset);
    let mdat = plain_box(b"mdat", &mdat_payload);

    let mut file = Vec::with_capacity(ftyp.len() + mdat.len() + moov.len());
    file.extend_from_slice(&ftyp);
    file.extend_from_slice(&mdat);
    file.extend_from_slice(&moov);
    fs::write(path, file)
}

/// Build a stereo test signal: a sine on the left, silence on the right.
pub fn stereo_left_only(
    freq_hz: f32,
    sample_rate: u32,
    milliseconds: u32,
    amplitude: f32,
) -> Vec<f32> {
    core_audio::testing::sine_wave(freq_hz, sample_rate, milliseconds, amplitude)
        .into_iter()
        .flat_map(|sample| [sample, 0.0])
        .collect()
}

/// Interleave a mono signal for convenience.
pub fn mono_interleaved(mono: &[f32], channels: u16) -> Vec<f32> {
    interleave(mono, channels)
}
