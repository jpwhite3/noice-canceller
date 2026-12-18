//! Channel mapping (mono/stereo) and streaming sample-rate conversion.

use std::fmt;

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

const RESAMPLER_CHUNK_SIZE: usize = 256;
const PENDING_IN_INITIAL_CAPACITY: usize = 4_096;
const SINC_LEN: usize = 64;
const OVERSAMPLING_FACTOR: usize = 128;

/// Errors produced when constructing or running [`StreamingResampler`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResampleError {
    /// One or both sample rates were zero.
    InvalidSampleRate { from_rate: u32, to_rate: u32 },
    /// Error returned by the underlying `rubato` resampler.
    Backend(String),
}

impl fmt::Display for ResampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate { from_rate, to_rate } => {
                write!(
                    f,
                    "invalid sample rate conversion: {from_rate} Hz -> {to_rate} Hz"
                )
            }
            Self::Backend(msg) => write!(f, "resampler error: {msg}"),
        }
    }
}

impl std::error::Error for ResampleError {}

/// Averages interleaved multi-channel audio into mono samples in `out`.
///
/// Clears `out` first and performs no heap allocation when `out` has sufficient
/// capacity (`interleaved.len() / channels`). Returns immediately as a no-op
/// when `channels == 0`. Trailing incomplete frames are ignored.
pub fn downmix_to_mono(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    match channels {
        0 => {}
        1 => out.extend_from_slice(interleaved),
        2 => {
            for frame in interleaved.as_chunks::<2>().0 {
                out.push(0.5 * (frame[0] + frame[1]));
            }
        }
        n => {
            let inv = 1.0 / n as f32;
            for frame in interleaved.chunks_exact(n) {
                let sum: f32 = frame.iter().copied().sum();
                out.push(sum * inv);
            }
        }
    }
}

/// Duplicates each mono sample into left and right slots of `out_interleaved`.
///
/// Writes as many complete stereo frames as fit in `out_interleaved`.
pub fn upmix_mono_to_stereo(mono: &[f32], out_interleaved: &mut [f32]) {
    for (dst, &sample) in out_interleaved
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(mono.iter())
    {
        dst[0] = sample;
        dst[1] = sample;
    }
}

struct SincState {
    resampler: Async<f32>,
    pending_in: Vec<f32>,
    scratch_out: Vec<f32>,
}

enum ResamplerMode {
    Identity,
    Sinc(Box<SincState>),
}

/// Streaming mono resampler with pre-allocated internal scratch buffers.
pub struct StreamingResampler {
    mode: ResamplerMode,
}

impl StreamingResampler {
    /// Creates a new mono streaming resampler converting `from_rate` to `to_rate`.
    ///
    /// Uses a zero-overhead identity fast-path when `from_rate == to_rate`.
    /// Supports standard audio rates including 44.1 / 48 / 88.2 / 96 kHz.
    pub fn new(from_rate: u32, to_rate: u32) -> Result<Self, ResampleError> {
        if from_rate == 0 || to_rate == 0 {
            return Err(ResampleError::InvalidSampleRate { from_rate, to_rate });
        }

        if from_rate == to_rate {
            return Ok(Self {
                mode: ResamplerMode::Identity,
            });
        }

        let ratio = to_rate as f64 / from_rate as f64;
        let params = SincInterpolationParameters::new(SINC_LEN, WindowFunction::BlackmanHarris2)
            .oversampling_factor(OVERSAMPLING_FACTOR)
            .interpolation(SincInterpolationType::Linear);

        let resampler = Async::<f32>::new_sinc(
            ratio,
            1.0,
            &params,
            RESAMPLER_CHUNK_SIZE,
            1,
            FixedAsync::Input,
        )
        .map_err(|e| ResampleError::Backend(e.to_string()))?;

        let out_frames_max = resampler.output_frames_max();
        let pending_cap = PENDING_IN_INITIAL_CAPACITY.max(RESAMPLER_CHUNK_SIZE * 8);

        Ok(Self {
            mode: ResamplerMode::Sinc(Box::new(SincState {
                resampler,
                pending_in: Vec::with_capacity(pending_cap),
                scratch_out: vec![0.0; out_frames_max],
            })),
        })
    }

    /// Resamples `input` into `output`, clearing `output` first.
    ///
    /// Allocates zero bytes on the steady-state audio path when `output` and
    /// internal buffers already have sufficient capacity.
    pub fn process_into(
        &mut self,
        input: &[f32],
        output: &mut Vec<f32>,
    ) -> Result<(), ResampleError> {
        output.clear();

        match &mut self.mode {
            ResamplerMode::Identity => {
                output.extend_from_slice(input);
                Ok(())
            }
            ResamplerMode::Sinc(state) => {
                state.pending_in.extend_from_slice(input);
                let mut read_pos = 0usize;

                loop {
                    let needed = state.resampler.input_frames_next();
                    if state.pending_in.len() - read_pos < needed {
                        break;
                    }

                    let in_slice = &state.pending_in[read_pos..read_pos + needed];
                    let in_adapter = InterleavedSlice::new(in_slice, 1, needed)
                        .map_err(|e| ResampleError::Backend(e.to_string()))?;

                    let out_cap = state.scratch_out.len();
                    let mut out_adapter =
                        InterleavedSlice::new_mut(&mut state.scratch_out, 1, out_cap)
                            .map_err(|e| ResampleError::Backend(e.to_string()))?;

                    let (nbr_in, nbr_out) = state
                        .resampler
                        .process_into_buffer(&in_adapter, &mut out_adapter, None)
                        .map_err(|e| ResampleError::Backend(e.to_string()))?;

                    read_pos += nbr_in;
                    output.extend_from_slice(&state.scratch_out[..nbr_out]);
                }

                if read_pos > 0 {
                    let remaining = state.pending_in.len() - read_pos;
                    state.pending_in.copy_within(read_pos.., 0);
                    state.pending_in.truncate(remaining);
                }

                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FRAME_SIZE, INTERNAL_SAMPLE_RATE};
    use std::f32::consts::PI;

    fn sine_wave(freq_hz: f32, sample_rate: u32, duration_secs: f32) -> Vec<f32> {
        let len = (sample_rate as f32 * duration_secs).round() as usize;
        (0..len)
            .map(|i| (2.0 * PI * freq_hz * i as f32 / sample_rate as f32).sin() * 0.5)
            .collect()
    }

    fn zero_crossing_freq_hz(samples: &[f32], sample_rate: u32) -> f32 {
        // Trim startup transient / settling region.
        let skip = (samples.len() / 10).min(256);
        let tail = &samples[skip..];
        let mut crossings = Vec::new();
        for i in 1..tail.len() {
            let prev = tail[i - 1];
            let curr = tail[i];
            if prev < 0.0 && curr >= 0.0 {
                let frac = -prev / (curr - prev);
                crossings.push((i - 1) as f32 + frac);
            }
        }
        assert!(
            crossings.len() >= 2,
            "expected at least 2 rising zero crossings, got {}",
            crossings.len()
        );
        let total_periods = (crossings.len() - 1) as f32;
        let total_samples = crossings[crossings.len() - 1] - crossings[0];
        sample_rate as f32 * total_periods / total_samples
    }

    #[test]
    fn downmix_stereo_and_multichannel_averages_correctly() {
        let mut out = Vec::with_capacity(16);

        // Stereo
        let stereo = [1.0, -1.0, 0.25, 0.75, -0.5, -0.5];
        downmix_to_mono(&stereo, 2, &mut out);
        assert_eq!(out, vec![0.0, 0.5, -0.5]);

        // 4-channel with trailing incomplete frame ignored
        let quad = [0.2, 0.4, 0.6, 0.8, 1.0, 0.0, 0.0, 0.0, 9.9, 9.9];
        downmix_to_mono(&quad, 4, &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!((out[1] - 0.25).abs() < 1e-6);

        // Mono passthrough
        let mono = [0.1, -0.2, 0.3];
        downmix_to_mono(&mono, 1, &mut out);
        assert_eq!(out, mono);

        // Zero channels is a graceful no-op
        downmix_to_mono(&stereo, 0, &mut out);
        assert!(out.is_empty());

        // Pre-allocated capacity was preserved (no reallocation)
        assert_eq!(out.capacity(), 16);
    }

    #[test]
    fn upmix_mono_duplicates_to_left_and_right() {
        let mono = [0.1, -0.5, 0.9];
        let mut stereo = [0.0f32; 6];
        upmix_mono_to_stereo(&mono, &mut stereo);
        assert_eq!(stereo, [0.1, 0.1, -0.5, -0.5, 0.9, 0.9]);

        // Truncates cleanly if destination is shorter
        let mut short = [0.0f32; 5];
        upmix_mono_to_stereo(&mono, &mut short);
        assert_eq!(short, [0.1, 0.1, -0.5, -0.5, 0.0]);
    }

    #[test]
    fn resample_44k1_to_48k_and_96k_to_48k_preserves_frequency_and_duration() {
        for &src_rate in &[44_100u32, 88_200u32, 96_000u32] {
            let input = sine_wave(1_000.0, src_rate, 0.5);
            let mut resampler = StreamingResampler::new(src_rate, INTERNAL_SAMPLE_RATE)
                .expect("resampler construction should succeed");

            let mut out = Vec::with_capacity(26_000);
            let mut chunk_out = Vec::with_capacity(2_048);
            for chunk in input.chunks(FRAME_SIZE) {
                resampler
                    .process_into(chunk, &mut chunk_out)
                    .expect("resample should succeed");
                out.extend_from_slice(&chunk_out);
            }

            let expected = 24_000.0f32;
            let rel_err = (out.len() as f32 - expected).abs() / expected;
            assert!(
                rel_err <= 0.02,
                "{src_rate} -> 48000: expected ~24000 samples (±2%), got {}",
                out.len()
            );

            let est_freq = zero_crossing_freq_hz(&out, INTERNAL_SAMPLE_RATE);
            assert!(
                (est_freq - 1_000.0).abs() <= 15.0,
                "{src_rate} -> 48000: expected 1000 Hz (±15 Hz), got {est_freq:.2} Hz"
            );
            assert!(out.iter().all(|s| s.is_finite()));
        }
    }

    #[test]
    fn resample_48k_identity_is_exact() {
        let input = sine_wave(440.0, INTERNAL_SAMPLE_RATE, 0.05);
        let mut resampler = StreamingResampler::new(INTERNAL_SAMPLE_RATE, INTERNAL_SAMPLE_RATE)
            .expect("identity resampler should succeed");
        let mut out = Vec::with_capacity(input.len());
        resampler
            .process_into(&input, &mut out)
            .expect("identity process should succeed");
        assert_eq!(out, input);
    }

    #[test]
    fn resample_rejects_zero_sample_rate() {
        assert!(matches!(
            StreamingResampler::new(0, INTERNAL_SAMPLE_RATE),
            Err(ResampleError::InvalidSampleRate {
                from_rate: 0,
                to_rate: INTERNAL_SAMPLE_RATE
            })
        ));
        assert!(matches!(
            StreamingResampler::new(INTERNAL_SAMPLE_RATE, 0),
            Err(ResampleError::InvalidSampleRate {
                from_rate: INTERNAL_SAMPLE_RATE,
                to_rate: 0
            })
        ));
    }
}
