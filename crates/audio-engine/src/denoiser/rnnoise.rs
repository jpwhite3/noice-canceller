//! Optional RNNoise backend powered by pure-Rust `nnnoiseless` (`--features rnnoise`).

use nnnoiseless::DenoiseState;

use crate::params::DspParams;
use crate::FRAME_SIZE;

use super::{sanitize_pct, sanitize_sample, validate_frame_sizes, Denoiser, DenoiserError};

const PCM_SCALE: f32 = 32_768.0;
const INV_PCM_SCALE: f32 = 1.0 / PCM_SCALE;

/// RNNoise-based fallback denoiser operating on 48 kHz / 480-sample mono frames.
///
/// `process_frame` is lock-free, allocation-free, and uses wet/dry mixing to honor
/// `cleanup_pct` (`0%` dry, `100%` fully denoised).
pub struct RnnoiseDenoiser {
    state: Box<DenoiseState<'static>>,
    input_buf: [f32; FRAME_SIZE],
    output_buf: [f32; FRAME_SIZE],
    cleanup_pct: f32,
    last_vad_prob: f32,
}

impl RnnoiseDenoiser {
    /// Creates a new RNNoise denoiser initialized with default cleanup strength.
    pub fn new() -> Self {
        let mut state = DenoiseState::new();
        // Warm up `nnnoiseless`'s lazy `OnceCell` tables off the real-time thread.
        let zeros = [0.0_f32; FRAME_SIZE];
        let mut out = [0.0_f32; FRAME_SIZE];
        let _ = state.process_frame(&mut out, &zeros);
        // Re-create clean state after global init (very cheap, zero table rebuild).
        Self {
            state: DenoiseState::new(),
            input_buf: [0.0; FRAME_SIZE],
            output_buf: [0.0; FRAME_SIZE],
            cleanup_pct: DspParams::default().cleanup_pct,
            last_vad_prob: 0.0,
        }
    }

    /// Returns the voice-activity probability (`0.0..=1.0`) from the most recent processed frame.
    pub fn last_vad_prob(&self) -> f32 {
        self.last_vad_prob
    }
}

impl Default for RnnoiseDenoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Denoiser for RnnoiseDenoiser {
    fn frame_size(&self) -> usize {
        FRAME_SIZE
    }

    fn latency_samples(&self) -> usize {
        FRAME_SIZE
    }

    fn set_cleanup_pct(&mut self, pct: f32) {
        self.cleanup_pct = sanitize_pct(pct);
    }

    fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> Result<f32, DenoiserError> {
        validate_frame_sizes(FRAME_SIZE, input, output)?;

        for (dst, &src) in self.input_buf.iter_mut().zip(input.iter()) {
            *dst = sanitize_sample(src) * PCM_SCALE;
        }

        let vad_prob = self
            .state
            .process_frame(&mut self.output_buf, &self.input_buf);

        let wet = self.cleanup_pct / 100.0;
        let dry = 1.0 - wet;
        for (dst, (&in_s, &out_s)) in output
            .iter_mut()
            .zip(input.iter().zip(self.output_buf.iter()))
        {
            let dry_s = sanitize_sample(in_s);
            let wet_s = sanitize_sample(out_s * INV_PCM_SCALE);
            *dst = sanitize_sample(dry * dry_s + wet * wet_s);
        }

        self.last_vad_prob = if vad_prob.is_finite() {
            vad_prob.clamp(0.0, 1.0)
        } else {
            0.0
        };

        Ok(0.0)
    }

    fn reset(&mut self) {
        self.state = DenoiseState::new();
        self.input_buf.fill(0.0);
        self.output_buf.fill(0.0);
        self.last_vad_prob = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rnnoise_rejects_wrong_frame_size() {
        let mut d = RnnoiseDenoiser::new();
        assert_eq!(d.frame_size(), FRAME_SIZE);
        assert_eq!(d.latency_samples(), FRAME_SIZE);
        let short = vec![0.0_f32; 64];
        let mut out = vec![0.0_f32; FRAME_SIZE];
        assert_eq!(
            d.process_frame(&short, &mut out),
            Err(DenoiserError::InvalidFrameSize {
                expected: FRAME_SIZE,
                actual: 64,
            })
        );
    }

    #[test]
    fn rnnoise_produces_finite_bounded_output() {
        let mut d = RnnoiseDenoiser::new();
        let input = vec![0.1_f32; FRAME_SIZE];
        let mut output = vec![0.0_f32; FRAME_SIZE];
        let lsnr = d.process_frame(&input, &mut output).expect("rnnoise ok");
        assert_eq!(lsnr, 0.0);
        assert!((0.0..=1.0).contains(&d.last_vad_prob()));
        assert!(output
            .iter()
            .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));

        d.reset();
        assert_eq!(d.last_vad_prob(), 0.0);
    }
}
