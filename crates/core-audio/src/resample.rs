//! High-quality mono resampling.

use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

use crate::error::{AudioError, Result};

/// Resample mono audio from `from_hz` to `to_hz`.
///
/// A band-limited sinc interpolator is used, so downsampling is
/// anti-aliased (a 10 kHz tone taken from 48 kHz to 16 kHz is attenuated by
/// at least 40 dB) while the passband stays flat (a 1 kHz tone keeps its
/// level within 0.5 dB). The output length is rounded to the nearest sample
/// of `input.len() * to_hz / from_hz`.
pub fn resample_mono(input: &[f32], from_hz: u32, to_hz: u32) -> Result<Vec<f32>> {
    if from_hz == 0 || to_hz == 0 {
        return Err(AudioError::Invalid(
            "sample rates must be greater than zero".to_string(),
        ));
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }
    if from_hz == to_hz {
        return Ok(input.to_vec());
    }

    let ratio = f64::from(to_hz) / f64::from(from_hz);
    let expected = ((input.len() as f64) * ratio).round().max(0.0) as usize;
    if expected == 0 {
        return Ok(Vec::new());
    }

    let parameters = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.95,
        oversampling_factor: 128,
        interpolation: SincInterpolationType::Linear,
        window: WindowFunction::BlackmanHarris2,
    };
    let chunk_size = 1024;
    let mut resampler = SincFixedIn::<f32>::new(ratio, 1.0, parameters, chunk_size, 1)
        .map_err(|error| AudioError::Invalid(error.to_string()))?;
    let delay = resampler.output_delay();

    let mut output: Vec<f32> = Vec::with_capacity(expected.saturating_add(chunk_size));
    let mut position = 0;
    while position < input.len() {
        let end = (position + chunk_size).min(input.len());
        let mut chunk = vec![0.0_f32; chunk_size];
        chunk[..end - position].copy_from_slice(&input[position..end]);
        let processed = resampler
            .process(&[chunk], None)
            .map_err(|error| AudioError::Decode(error.to_string()))?;
        if let Some(channel) = processed.first() {
            output.extend_from_slice(channel);
        }
        position = end;
    }

    if delay > 0 && output.len() > delay {
        output.drain(..delay);
    }
    output.truncate(expected);
    output.resize(expected, 0.0);
    Ok(output)
}
