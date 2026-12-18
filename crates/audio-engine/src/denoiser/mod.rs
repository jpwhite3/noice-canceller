//! Neural noise suppression trait and backends for 48 kHz / 480-sample frames.

pub mod deepfilter;
pub mod passthrough;
#[cfg(feature = "rnnoise")]
pub mod rnnoise;

pub use deepfilter::DeepFilterDenoiser;
pub use passthrough::PassThroughDenoiser;
#[cfg(feature = "rnnoise")]
pub use rnnoise::RnnoiseDenoiser;

use std::fmt;

/// Errors returned when loading or running a [`Denoiser`] backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DenoiserError {
    /// Failed to load or initialize the denoiser model.
    ModelLoad(String),
    /// Runtime inference error while processing a frame.
    Process(String),
    /// Input or output slice length did not match [`Denoiser::frame_size`].
    InvalidFrameSize { expected: usize, actual: usize },
}

impl fmt::Display for DenoiserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelLoad(msg) => write!(f, "failed to load denoiser model: {msg}"),
            Self::Process(msg) => write!(f, "denoiser processing error: {msg}"),
            Self::InvalidFrameSize { expected, actual } => {
                write!(
                    f,
                    "invalid denoiser frame size: expected {expected} samples, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for DenoiserError {}

/// Maximum attenuation limit (dB) applied below 100% cleanup.
///
/// Tuning knob for Task 4 WAV evaluation: `0..=99%` maps linearly across
/// `0.0..=MAX_LIMITED_ATTEN_DB` dB (so 80% ≈ 40 dB), and `100%` maps to
/// `100.0 dB` (which disables DeepFilterNet's attenuation floor for full suppression).
pub const MAX_LIMITED_ATTEN_DB: f32 = 50.0;

/// Maps a user-facing cleanup percentage (`0.0..=100.0`) to a DeepFilterNet
/// attenuation limit in dB (`0.0..=100.0`).
///
/// - `0.0` (or non-finite / negative) → `0.0 dB` (no suppression)
/// - `0.0 < pct < 100.0` → linear `0.0..MAX_LIMITED_ATTEN_DB` dB
/// - `>= 100.0` → `100.0 dB` (full suppression, no attenuation limit)
pub fn cleanup_pct_to_atten_lim_db(cleanup_pct: f32) -> f32 {
    if !cleanup_pct.is_finite() {
        return 0.0;
    }
    let pct = cleanup_pct.clamp(0.0, 100.0);
    if pct >= 100.0 {
        100.0
    } else {
        (pct / 100.0) * MAX_LIMITED_ATTEN_DB
    }
}

pub(crate) fn validate_frame_sizes(
    expected: usize,
    input: &[f32],
    output: &[f32],
) -> Result<(), DenoiserError> {
    if input.len() != expected {
        return Err(DenoiserError::InvalidFrameSize {
            expected,
            actual: input.len(),
        });
    }
    if output.len() != expected {
        return Err(DenoiserError::InvalidFrameSize {
            expected,
            actual: output.len(),
        });
    }
    Ok(())
}

pub(crate) fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) fn sanitize_pct(pct: f32) -> f32 {
    if pct.is_finite() {
        pct.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Real-time frame-based neural noise suppressor operating at 48 kHz.
pub trait Denoiser: Send {
    /// Expected number of mono samples per call to [`Self::process_frame`].
    fn frame_size(&self) -> usize;

    /// Algorithmic latency introduced by this backend, in samples at 48 kHz.
    fn latency_samples(&self) -> usize;

    /// Updates noise suppression strength (`0.0..=100.0`).
    fn set_cleanup_pct(&mut self, pct: f32);

    /// Processes one mono frame of `frame_size()` samples.
    ///
    /// Implementations must be allocation-free, lock-free, and sanitize non-finite
    /// values on real-time paths. Returns a local SNR estimate (dB) or `0.0` when
    /// unavailable.
    fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> Result<f32, DenoiserError>;

    /// Resets internal recurrent/filter state (not intended for the audio callback).
    fn reset(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME_SIZE;

    #[test]
    fn cleanup_pct_mapping_is_monotonic_and_bounded() {
        assert_eq!(cleanup_pct_to_atten_lim_db(0.0), 0.0);
        let mid = cleanup_pct_to_atten_lim_db(50.0);
        assert!(
            mid > 0.0 && mid < 100.0,
            "expected 0 < mid < 100, got {mid}"
        );
        let high = cleanup_pct_to_atten_lim_db(80.0);
        assert!(
            high > mid && high < 100.0,
            "expected mid < high < 100, got {high}"
        );
        let full = cleanup_pct_to_atten_lim_db(100.0);
        assert!(
            full >= high && full == 100.0,
            "expected full == 100, got {full}"
        );

        // Clamping and non-finite safety
        assert_eq!(cleanup_pct_to_atten_lim_db(-10.0), 0.0);
        assert_eq!(cleanup_pct_to_atten_lim_db(150.0), 100.0);
        assert_eq!(cleanup_pct_to_atten_lim_db(f32::NAN), 0.0);

        // Monotonic sweep across 0..=100
        let mut prev = cleanup_pct_to_atten_lim_db(0.0);
        for pct in 1..=100 {
            let cur = cleanup_pct_to_atten_lim_db(pct as f32);
            assert!(
                cur >= prev && (0.0..=100.0).contains(&cur),
                "non-monotonic or out-of-bounds at {pct}: prev={prev}, cur={cur}"
            );
            prev = cur;
        }
    }

    #[test]
    fn passthrough_rejects_wrong_frame_size() {
        let mut d = PassThroughDenoiser::new();
        assert_eq!(d.frame_size(), FRAME_SIZE);
        assert_eq!(d.latency_samples(), 0);

        let short_in = vec![0.0_f32; 128];
        let mut ok_out = vec![0.0_f32; FRAME_SIZE];
        assert_eq!(
            d.process_frame(&short_in, &mut ok_out),
            Err(DenoiserError::InvalidFrameSize {
                expected: FRAME_SIZE,
                actual: 128,
            })
        );

        let ok_in = vec![0.0_f32; FRAME_SIZE];
        let mut short_out = vec![0.0_f32; 128];
        assert_eq!(
            d.process_frame(&ok_in, &mut short_out),
            Err(DenoiserError::InvalidFrameSize {
                expected: FRAME_SIZE,
                actual: 128,
            })
        );
    }

    #[test]
    fn passthrough_copies_exact_samples() {
        let mut d = PassThroughDenoiser::new();
        let mut input = vec![0.0_f32; FRAME_SIZE];
        for (i, sample) in input.iter_mut().enumerate() {
            *sample = if i == 17 {
                0.75
            } else {
                0.25 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin()
            };
        }
        let mut output = vec![-1.0_f32; FRAME_SIZE];
        let lsnr = d
            .process_frame(&input, &mut output)
            .expect("passthrough ok");
        assert_eq!(lsnr, 0.0);
        assert_eq!(output, input);
    }
}
