//! Real-time frame-based DSP pipeline wiring filtering, neural denoising,
//! voice leveling, click-free bypass crossfading, and input/output metering.

use crate::denoiser::Denoiser;
use crate::filters::{HighPassFilter, HumNotchFilter};
use crate::leveler::VoiceLeveler;
use crate::params::{DenoiseMode, DspParams};
use crate::FRAME_SIZE;

/// Linear RMS and peak levels captured around a single [`DspPipeline::process_frame`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PipelineFrameMeters {
    /// Pre-cleanup input RMS level (linear).
    pub input_rms: f32,
    /// Pre-cleanup input peak level (linear).
    pub input_peak: f32,
    /// Post-limiter, post-clamp output RMS level (linear).
    pub output_rms: f32,
    /// Post-limiter, post-clamp output peak level (linear).
    pub output_peak: f32,
}

/// Complete real-time mono DSP chain operating on [`FRAME_SIZE`]-sample frames.
///
/// Signal order:
/// 1. Sanitize non-finite input samples to `0.0`.
/// 2. Measure pre-cleanup input RMS and peak meters.
/// 3. High-pass filter (~80 Hz) → optional harmonic hum notch (50/60 Hz) →
///    active neural denoiser (skipped when `cleanup_pct == 0.0`) → voice leveler.
/// 4. Click-free linear bypass crossfade over [`FRAME_SIZE`] samples (10 ms at 48 kHz).
/// 5. Clamp finite output to `[-1.0, 1.0]` and measure post-limiter output RMS and peak.
///
/// All scratch buffers are stored inline on the struct so `process_frame` performs
/// zero heap allocations for pipeline routing, buffering, and mode switching.
pub struct DspPipeline {
    hpf: HighPassFilter,
    hum_notch: HumNotchFilter,
    leveler: VoiceLeveler,
    low_latency_denoiser: Option<Box<dyn Denoiser>>,
    quality_denoiser: Option<Box<dyn Denoiser>>,
    low_power_denoiser: Option<Box<dyn Denoiser>>,
    raw_buf: [f32; FRAME_SIZE],
    work_buf: [f32; FRAME_SIZE],
    denoise_buf: [f32; FRAME_SIZE],
    /// Current bypass crossfade position: `0.0` = fully processed, `1.0` = fully bypassed.
    bypass_mix: f32,
}

impl DspPipeline {
    /// Creates a pipeline with a single denoiser backend used for all modes.
    pub fn new(sample_rate: f32, denoiser: Box<dyn Denoiser>) -> Self {
        Self::with_mode_denoisers(sample_rate, denoiser, None)
    }

    /// Creates a pipeline holding pre-loaded `LowLatency` and optional `Quality` denoisers
    /// so switching modes on the DSP thread never allocates.
    ///
    /// When `quality` is `None`, [`DenoiseMode::Quality`] falls back to `low_latency`.
    pub fn with_mode_denoisers(
        sample_rate: f32,
        low_latency: Box<dyn Denoiser>,
        quality: Option<Box<dyn Denoiser>>,
    ) -> Self {
        Self::with_optional_mode_denoisers(sample_rate, Some(low_latency), quality)
    }

    /// Creates a pipeline with optional `LowLatency` and `Quality` denoisers so callers
    /// can load only the active mode at startup and lazily attach the other mode later.
    pub fn with_optional_mode_denoisers(
        sample_rate: f32,
        low_latency: Option<Box<dyn Denoiser>>,
        quality: Option<Box<dyn Denoiser>>,
    ) -> Self {
        Self {
            hpf: HighPassFilter::default_voice(sample_rate),
            hum_notch: HumNotchFilter::new(sample_rate, DspParams::default().hum_freq),
            leveler: VoiceLeveler::new(sample_rate),
            low_latency_denoiser: low_latency,
            quality_denoiser: quality,
            low_power_denoiser: None,
            raw_buf: [0.0; FRAME_SIZE],
            work_buf: [0.0; FRAME_SIZE],
            denoise_buf: [0.0; FRAME_SIZE],
            bypass_mix: 0.0,
        }
    }

    /// Returns `true` if a denoiser specifically built for `mode` is currently loaded.
    pub fn has_mode_denoiser(&self, mode: DenoiseMode) -> bool {
        match mode {
            DenoiseMode::LowLatency => self.low_latency_denoiser.is_some(),
            DenoiseMode::Quality => self.quality_denoiser.is_some(),
        }
    }

    /// Installs or replaces the denoiser for `mode` (call off the real-time audio thread).
    pub fn set_mode_denoiser(&mut self, mode: DenoiseMode, denoiser: Box<dyn Denoiser>) {
        match mode {
            DenoiseMode::LowLatency => self.low_latency_denoiser = Some(denoiser),
            DenoiseMode::Quality => self.quality_denoiser = Some(denoiser),
        }
    }

    /// Installs or replaces the lightweight denoiser used when `params.low_power` is enabled.
    pub fn set_low_power_denoiser(&mut self, denoiser: Option<Box<dyn Denoiser>>) {
        self.low_power_denoiser = denoiser;
    }

    /// Processes a single [`FRAME_SIZE`]-sample mono frame in place from `input` to `output`.
    pub fn process_frame(
        &mut self,
        input: &[f32; FRAME_SIZE],
        output: &mut [f32; FRAME_SIZE],
        params: &DspParams,
    ) -> PipelineFrameMeters {
        // 1. Sanitize non-finite input samples -> 0.0 and 2. measure pre-cleanup input meters.
        let mut in_sum_sq = 0.0_f64;
        let mut in_peak = 0.0_f32;
        for (dst, &src) in self.raw_buf.iter_mut().zip(input.iter()) {
            let clean = if src.is_finite() { src } else { 0.0 };
            *dst = clean;
            in_sum_sq += (clean as f64) * (clean as f64);
            let abs = clean.abs();
            if abs > in_peak {
                in_peak = abs;
            }
        }
        let input_rms = finite_rms(in_sum_sq, FRAME_SIZE);
        let input_peak = if in_peak.is_finite() { in_peak } else { 0.0 };

        // Fast path: when fully bypassed (after crossfade settles), skip all DSP work
        // including neural inference to minimize CPU and battery usage.
        if params.bypass && self.bypass_mix >= 1.0 {
            for (dst, &src) in output.iter_mut().zip(self.raw_buf.iter()) {
                *dst = src.clamp(-1.0, 1.0);
            }
            return PipelineFrameMeters {
                input_rms,
                input_peak,
                output_rms: input_rms,
                output_peak: input_peak,
            };
        }

        // 3. Filter -> optional hum notch -> active denoiser -> voice leveler.
        self.work_buf.copy_from_slice(&self.raw_buf);
        self.hpf.process_frame(&mut self.work_buf);

        if params.hum_cut {
            self.hum_notch.set_frequency(params.hum_freq);
            self.hum_notch.process_frame(&mut self.work_buf);
        }

        let cleanup_pct = if params.cleanup_pct.is_finite() {
            params.cleanup_pct.clamp(0.0, 100.0)
        } else {
            0.0
        };
        if cleanup_pct > 0.0 {
            let denoiser = if params.low_power && self.low_power_denoiser.is_some() {
                self.low_power_denoiser.as_deref_mut()
            } else {
                match params.mode {
                    DenoiseMode::Quality => self
                        .quality_denoiser
                        .as_deref_mut()
                        .or(self.low_latency_denoiser.as_deref_mut()),
                    DenoiseMode::LowLatency => self
                        .low_latency_denoiser
                        .as_deref_mut()
                        .or(self.quality_denoiser.as_deref_mut()),
                }
            };
            if let Some(denoiser) = denoiser {
                denoiser.set_cleanup_pct(cleanup_pct);
                if denoiser
                    .process_frame(&self.work_buf, &mut self.denoise_buf)
                    .is_ok()
                {
                    self.work_buf.copy_from_slice(&self.denoise_buf);
                }
            }
        }

        self.leveler
            .process_frame(&mut self.work_buf, params.voice_boost_pct);

        // 4. Click-free bypass crossfade over FRAME_SIZE and 5. clamp + output meters.
        let start_mix = self.bypass_mix;
        let target_mix = if params.bypass { 1.0 } else { 0.0 };
        let inv_len = 1.0 / FRAME_SIZE as f32;

        let mut out_sum_sq = 0.0_f64;
        let mut out_peak = 0.0_f32;
        for i in 0..FRAME_SIZE {
            let mixed = if start_mix == target_mix {
                if target_mix >= 1.0 {
                    self.raw_buf[i]
                } else {
                    self.work_buf[i]
                }
            } else {
                let t = (i + 1) as f32 * inv_len;
                let mix = start_mix + (target_mix - start_mix) * t;
                self.work_buf[i] * (1.0 - mix) + self.raw_buf[i] * mix
            };

            let clamped = if mixed.is_finite() {
                mixed.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            output[i] = clamped;
            out_sum_sq += (clamped as f64) * (clamped as f64);
            let abs = clamped.abs();
            if abs > out_peak {
                out_peak = abs;
            }
        }
        self.bypass_mix = target_mix;

        let output_rms = finite_rms(out_sum_sq, FRAME_SIZE);
        let output_peak = if out_peak.is_finite() { out_peak } else { 0.0 };

        PipelineFrameMeters {
            input_rms,
            input_peak,
            output_rms,
            output_peak,
        }
    }

    /// Resets all stateful filters, leveler envelopes, denoiser states, and scratch buffers.
    pub fn reset(&mut self) {
        self.hpf.reset();
        self.hum_notch.reset();
        self.leveler.reset();
        if let Some(denoiser) = self.low_latency_denoiser.as_mut() {
            denoiser.reset();
        }
        if let Some(quality) = self.quality_denoiser.as_mut() {
            quality.reset();
        }
        if let Some(low_power) = self.low_power_denoiser.as_mut() {
            low_power.reset();
        }
        self.raw_buf.fill(0.0);
        self.work_buf.fill(0.0);
        self.denoise_buf.fill(0.0);
        self.bypass_mix = 0.0;
    }
}

#[inline]
fn finite_rms(sum_sq: f64, len: usize) -> f32 {
    if len == 0 || !sum_sq.is_finite() || sum_sq <= 0.0 {
        return 0.0;
    }
    let rms = (sum_sq / len as f64).sqrt() as f32;
    if rms.is_finite() {
        rms
    } else {
        0.0
    }
}
