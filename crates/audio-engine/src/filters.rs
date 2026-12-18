//! Pre-denoiser biquad filters: sub-bass high-pass filter and 50/60 Hz harmonic hum notch bank.

use std::f64::consts::TAU;

use crate::params::HumFrequency;
use crate::INTERNAL_SAMPLE_RATE;

/// Default voice high-pass filter cutoff frequency in Hz.
pub const VOICE_HPF_CUTOFF_HZ: f32 = 80.0;

/// Default voice high-pass filter Q factor (Butterworth-like maximally flat passband).
pub const VOICE_HPF_Q: f32 = 0.707;

/// Surgical notch Q factor for mains hum fundamental and harmonics.
pub const HUM_NOTCH_Q: f32 = 30.0;

/// Direct Form II Transposed biquad filter with non-finite input/state protection.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    /// Creates a biquad from normalized `a0 = 1` coefficients.
    ///
    /// Falls back to an identity passthrough filter if any coefficient is non-finite.
    pub fn new(b0: f32, b1: f32, b2: f32, a1: f32, a2: f32) -> Self {
        Self::from_f64(b0 as f64, b1 as f64, b2 as f64, a1 as f64, a2 as f64)
    }

    fn from_f64(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> Self {
        if b0.is_finite() && b1.is_finite() && b2.is_finite() && a1.is_finite() && a2.is_finite() {
            Self {
                b0,
                b1,
                b2,
                a1,
                a2,
                z1: 0.0,
                z2: 0.0,
            }
        } else {
            Self::identity()
        }
    }

    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Designs a 2nd-order RBJ Audio EQ Cookbook high-pass filter.
    fn high_pass(sample_rate: f64, cutoff_hz: f64, q: f64) -> Self {
        let (cos_w0, _sin_w0, alpha) = rbj_trig(sample_rate, cutoff_hz, q);
        let a0 = 1.0 + alpha;
        let one_plus_cos = 1.0 + cos_w0;
        Self::from_f64(
            (one_plus_cos * 0.5) / a0,
            -one_plus_cos / a0,
            (one_plus_cos * 0.5) / a0,
            (-2.0 * cos_w0) / a0,
            (1.0 - alpha) / a0,
        )
    }

    /// Designs a 2nd-order RBJ Audio EQ Cookbook notch filter.
    fn notch(sample_rate: f64, center_hz: f64, q: f64) -> Self {
        let (cos_w0, _sin_w0, alpha) = rbj_trig(sample_rate, center_hz, q);
        let a0 = 1.0 + alpha;
        Self::from_f64(
            1.0 / a0,
            (-2.0 * cos_w0) / a0,
            1.0 / a0,
            (-2.0 * cos_w0) / a0,
            (1.0 - alpha) / a0,
        )
    }

    /// Processes a single audio sample, sanitizing non-finite inputs and resetting poisoned state.
    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let x_f64 = if x.is_finite() { x as f64 } else { 0.0 };
        let y = self.b0 * x_f64 + self.z1;
        let next_z1 = self.b1 * x_f64 - self.a1 * y + self.z2;
        let next_z2 = self.b2 * x_f64 - self.a2 * y;

        let y_f32 = y as f32;
        if y_f32.is_finite() && next_z1.is_finite() && next_z2.is_finite() {
            self.z1 = next_z1;
            self.z2 = next_z2;
            y_f32
        } else {
            self.reset();
            0.0
        }
    }

    /// Clears internal filter delay state to zero.
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// 2nd-order high-pass filter for removing sub-bass rumble and handling noise.
#[derive(Clone, Copy, Debug)]
pub struct HighPassFilter {
    biquad: Biquad,
}

impl HighPassFilter {
    /// Creates a high-pass filter at `cutoff_hz` with Q = `0.707`.
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let cutoff = if cutoff_hz.is_finite() {
            cutoff_hz as f64
        } else {
            VOICE_HPF_CUTOFF_HZ as f64
        };
        Self {
            biquad: Biquad::high_pass(sr, cutoff, VOICE_HPF_Q as f64),
        }
    }

    /// Creates the default voice high-pass filter (`80.0 Hz`, Q = `0.707`).
    pub fn default_voice(sample_rate: f32) -> Self {
        Self::new(sample_rate, VOICE_HPF_CUTOFF_HZ)
    }

    /// Filters a mutable audio frame in place without allocating.
    pub fn process_frame(&mut self, buf: &mut [f32]) {
        for sample in buf.iter_mut() {
            *sample = self.biquad.process_sample(*sample);
        }
    }

    /// Resets filter state.
    pub fn reset(&mut self) {
        self.biquad.reset();
    }
}

/// Cascaded 3-stage notch filter bank removing 50 Hz or 60 Hz hum and its 2nd/3rd harmonics.
#[derive(Clone, Copy, Debug)]
pub struct HumNotchFilter {
    sample_rate: f64,
    freq: HumFrequency,
    stages: [Biquad; 3],
}

impl HumNotchFilter {
    /// Creates a hum notch filter bank for the specified mains `freq`.
    pub fn new(sample_rate: f32, freq: HumFrequency) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        Self {
            sample_rate: sr,
            freq,
            stages: Self::build_stages(sr, freq),
        }
    }

    /// Updates the targeted mains hum frequency (`50 Hz` or `60 Hz`), resetting state if changed.
    pub fn set_frequency(&mut self, freq: HumFrequency) {
        if freq != self.freq {
            self.freq = freq;
            self.stages = Self::build_stages(self.sample_rate, freq);
        }
    }

    /// Filters a mutable audio frame in place without allocating.
    pub fn process_frame(&mut self, buf: &mut [f32]) {
        for sample in buf.iter_mut() {
            let mut y = *sample;
            for stage in &mut self.stages {
                y = stage.process_sample(y);
            }
            *sample = y;
        }
    }

    /// Resets internal state of all cascaded notch stages.
    pub fn reset(&mut self) {
        for stage in &mut self.stages {
            stage.reset();
        }
    }

    fn build_stages(sample_rate: f64, freq: HumFrequency) -> [Biquad; 3] {
        let base_hz = match freq {
            HumFrequency::Hz60 => 60.0,
            HumFrequency::Hz50 => 50.0,
        };
        let q = HUM_NOTCH_Q as f64;
        [
            Biquad::notch(sample_rate, base_hz, q),
            Biquad::notch(sample_rate, base_hz * 2.0, q),
            Biquad::notch(sample_rate, base_hz * 3.0, q),
        ]
    }
}

fn sanitize_sample_rate(sample_rate: f32) -> f64 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate as f64
    } else {
        INTERNAL_SAMPLE_RATE as f64
    }
}

fn rbj_trig(sample_rate: f64, freq_hz: f64, q: f64) -> (f64, f64, f64) {
    let clamped_freq = freq_hz.clamp(1.0, 0.45 * sample_rate);
    let clamped_q = q.max(0.01);
    let w0 = TAU * clamped_freq / sample_rate;
    let cos_w0 = w0.cos();
    let sin_w0 = w0.sin();
    let alpha = sin_w0 / (2.0 * clamped_q);
    (cos_w0, sin_w0, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine_rms(
        freq_hz: f32,
        sample_rate: f32,
        total_samples: usize,
        settle_samples: usize,
        process: &mut impl FnMut(&mut [f32]),
    ) -> (f32, f32) {
        let mut buf: Vec<f32> = (0..total_samples)
            .map(|i| (TAU * freq_hz * (i as f32) / sample_rate).sin())
            .collect();
        let in_rms = rms(&buf[settle_samples..]);
        process(&mut buf);
        let out_rms = rms(&buf[settle_samples..]);
        (in_rms, out_rms)
    }

    fn rms(samples: &[f32]) -> f32 {
        let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum_sq / samples.len() as f64).sqrt() as f32
    }

    fn db_diff(out_rms: f32, in_rms: f32) -> f32 {
        20.0 * (out_rms.max(1e-12) / in_rms.max(1e-12)).log10()
    }

    #[test]
    fn hpf_attenuates_sub_bass_preserves_speech() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut hpf = HighPassFilter::default_voice(sr);

        let (in_25, out_25) = sine_rms(25.0, sr, 96_000, 48_000, &mut |b| hpf.process_frame(b));
        let atten_25_db = db_diff(out_25, in_25);
        assert!(
            atten_25_db <= -18.0,
            "expected >= 18 dB attenuation at 25 Hz, got {atten_25_db:.2} dB"
        );

        hpf.reset();
        let (in_1k, out_1k) = sine_rms(1_000.0, sr, 96_000, 48_000, &mut |b| hpf.process_frame(b));
        let gain_1k_db = db_diff(out_1k, in_1k);
        assert!(
            gain_1k_db.abs() <= 1.0,
            "expected 1 kHz within +-1 dB, got {gain_1k_db:.2} dB"
        );
    }

    #[test]
    fn hum_notch_60hz_and_harmonics_cut_cleanly() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut notch = HumNotchFilter::new(sr, HumFrequency::Hz60);

        for freq in [60.0, 120.0, 180.0] {
            notch.reset();
            let (in_r, out_r) = sine_rms(freq, sr, 96_000, 48_000, &mut |b| notch.process_frame(b));
            let diff_db = db_diff(out_r, in_r);
            assert!(
                diff_db <= -18.0,
                "expected >= 18 dB attenuation at {freq} Hz, got {diff_db:.2} dB"
            );
        }

        notch.reset();
        let (in_1k, out_1k) =
            sine_rms(1_000.0, sr, 96_000, 48_000, &mut |b| notch.process_frame(b));
        let gain_1k_db = db_diff(out_1k, in_1k);
        assert!(
            gain_1k_db.abs() <= 0.5,
            "expected 1 kHz within +-0.5 dB, got {gain_1k_db:.2} dB"
        );
    }

    #[test]
    fn hum_notch_50hz_mode() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut notch = HumNotchFilter::new(sr, HumFrequency::Hz60);
        notch.set_frequency(HumFrequency::Hz50);

        for freq in [50.0, 100.0, 150.0] {
            notch.reset();
            let (in_r, out_r) = sine_rms(freq, sr, 96_000, 48_000, &mut |b| notch.process_frame(b));
            let diff_db = db_diff(out_r, in_r);
            assert!(
                diff_db <= -18.0,
                "expected >= 18 dB attenuation at {freq} Hz, got {diff_db:.2} dB"
            );
        }
    }

    #[test]
    fn filters_survive_nan_and_inf() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut hpf = HighPassFilter::default_voice(sr);
        let mut notch = HumNotchFilter::new(sr, HumFrequency::Hz60);

        let mut buf = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        for i in 0..48_000 {
            buf.push(0.5 * (TAU * 1_000.0 * (i as f32) / sr).sin());
        }

        hpf.process_frame(&mut buf);
        notch.process_frame(&mut buf);

        for (idx, &sample) in buf.iter().enumerate() {
            assert!(
                sample.is_finite(),
                "non-finite output at sample {idx}: {sample}"
            );
        }

        let tail_rms = rms(&buf[24_004..]);
        let expected_rms = 0.5 / std::f32::consts::SQRT_2;
        let diff_db = db_diff(tail_rms, expected_rms);
        assert!(
            diff_db.abs() <= 1.0,
            "expected clean recovery to 1 kHz sine after NaN/Inf, got {diff_db:.2} dB"
        );
    }
}
