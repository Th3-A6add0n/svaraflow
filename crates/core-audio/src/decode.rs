//! Decoding media files to interleaved `f32` samples, then to mono 16 kHz.

use std::fs::File;
use std::io;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::error::{AudioError, Result};
use crate::resample::resample_mono;
use crate::TARGET_SAMPLE_RATE;

/// Audio decoded at its source sample rate, channel-interleaved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecodedAudio {
    /// Source sample rate in Hz.
    pub sample_rate: u32,
    /// Source channel count.
    pub channels: u16,
    /// Interleaved samples; `samples.len()` is frames times channels.
    pub samples: Vec<f32>,
}

impl DecodedAudio {
    /// Duration in milliseconds, rounded down.
    pub fn duration_ms(&self) -> u64 {
        let channels = self.channels.max(1) as u64;
        let frames = self.samples.len() as u64 / channels;
        if self.sample_rate == 0 {
            0
        } else {
            frames.saturating_mul(1000) / self.sample_rate as u64
        }
    }

    /// Average all channels into a single mono track at the source rate.
    ///
    /// A single-channel source is returned unchanged. Multi-channel sources
    /// are averaged, which is the documented behaviour of the whole crate.
    pub fn to_mono(&self) -> Vec<f32> {
        let channels = usize::from(self.channels);
        if channels <= 1 {
            return self.samples.clone();
        }
        self.samples
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            .collect()
    }
}

fn open_error(path: &Path, error: io::Error) -> AudioError {
    if error.kind() == io::ErrorKind::NotFound {
        AudioError::MissingMedia(path.display().to_string())
    } else {
        AudioError::Io(error)
    }
}

/// Decode an audio file to interleaved `f32` at its source rate.
///
/// Supported containers and codecs come from Symphonia (`all` features):
/// WAV PCM 16/24/32-bit and float, FLAC, MP3, OGG Vorbis, AAC in M4A, MP4
/// and MOV, and the other formats the library reads. A missing file returns
/// [`AudioError::MissingMedia`]; a codec or container the decoder cannot
/// read returns [`AudioError::Unsupported`]. Neither panics.
pub fn decode_file(path: impl AsRef<Path>) -> Result<DecodedAudio> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|error| open_error(path, error))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }

    let probe = symphonia::default::get_probe().probe(
        &hint,
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    );
    let mut format = probe.map_err(|error| AudioError::Unsupported(error.to_string()))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| AudioError::Unsupported("no audio track".to_string()))?;
    let track_id = track.id;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .cloned()
        .ok_or_else(|| AudioError::Unsupported("missing audio codec parameters".to_string()))?;

    let hint_rate = codec_params.sample_rate.unwrap_or(0);
    let hint_channels = codec_params
        .channels
        .as_ref()
        .map(|channels| channels.count() as u16)
        .unwrap_or(0);

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
        .map_err(|error| AudioError::Unsupported(error.to_string()))?;

    let mut sample_rate = hint_rate;
    let mut channels = hint_channels;
    let mut samples: Vec<f32> = Vec::new();
    let mut interleaved: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(SymphoniaError::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(error) => return Err(AudioError::Decode(error.to_string())),
        };

        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(buffer) => {
                let spec = buffer.spec();
                sample_rate = spec.rate();
                channels = spec.channels().count() as u16;
                let count = buffer.samples_interleaved();
                interleaved.resize(count, 0.0);
                buffer.copy_to_slice_interleaved(&mut interleaved);
                samples.extend_from_slice(&interleaved);
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(error) => return Err(AudioError::Decode(error.to_string())),
        }
    }

    if sample_rate == 0 {
        return Err(AudioError::Unsupported(
            "the decoder reported no sample rate".to_string(),
        ));
    }
    if channels == 0 {
        channels = if hint_channels == 0 { 1 } else { hint_channels };
    }

    Ok(DecodedAudio {
        sample_rate,
        channels,
        samples,
    })
}

/// Decode a file and return mono audio resampled to 16 kHz.
pub fn decode_mono_16k(path: impl AsRef<Path>) -> Result<Vec<f32>> {
    let decoded = decode_file(path)?;
    let mono = decoded.to_mono();
    resample_mono(&mono, decoded.sample_rate, TARGET_SAMPLE_RATE)
}
