//! Zero-latency pass-through denoiser implementation for testing and bypass fallbacks.

use crate::FRAME_SIZE;

use super::{sanitize_pct, validate_frame_sizes, Denoiser, DenoiserError};

/// Copies input frames verbatim to output with zero algorithmic latency.
#[derive(Clone, Debug, Default)]
pub struct PassThroughDenoiser {
    cleanup_pct: f32,
}

impl PassThroughDenoiser {
    /// Creates a new pass-through denoiser.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Denoiser for PassThroughDenoiser {
    fn frame_size(&self) -> usize {
        FRAME_SIZE
    }

    fn latency_samples(&self) -> usize {
        0
    }

    fn set_cleanup_pct(&mut self, pct: f32) {
        self.cleanup_pct = sanitize_pct(pct);
    }

    fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> Result<f32, DenoiserError> {
        validate_frame_sizes(FRAME_SIZE, input, output)?;
        output.copy_from_slice(input);
        Ok(0.0)
    }

    fn reset(&mut self) {}
}
