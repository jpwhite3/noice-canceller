//! Post-denoiser automatic voice leveler with noise-floor guard and soft limiter.

use crate::INTERNAL_SAMPLE_RATE;

const ATTACK_SECS: f32 = 0.005;
const RELEASE_SECS: f32 = 0.080;
const GAIN_SMOOTH_SECS: f32 = 0.010;

/// Signals below this dBFS threshold receive zero makeup boost so floor noise is never amplified.
const FLOOR_GATE_LOW_DB: f32 = -50.0;
const FLOOR_GATE_HIGH_DB: f32 = -40.0;

const MIN_ENV_RMS: f32 = 1e-6;

/// Soft limiter knee (~ -3.1 dBFS) and asymptotic ceiling (-1.0 dBFS ≈ 0.89125).
const LIMITER_KNEE_LINEAR: f32 = 0.70;
const LIMITER_CEILING_LINEAR: f32 = 0.891_250_9;

/// Envelope-following speech compressor, noise-floor guard, and soft output limiter.
#[derive(Clone, Copy, Debug)]
pub struct VoiceLeveler {
    attack_coeff: f32,
    release_coeff: f32,
    gain_smooth_coeff: f32,
    env_sq: f32,
    current_gain: f32,
}

impl VoiceLeveler {
    /// Creates a new `VoiceLeveler` configured for `sample_rate` Hz.
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            INTERNAL_SAMPLE_RATE as f32
        };

        Self {
            attack_coeff: time_constant_coeff(ATTACK_SECS, sr),
            release_coeff: time_constant_coeff(RELEASE_SECS, sr),
            gain_smooth_coeff: time_constant_coeff(GAIN_SMOOTH_SECS, sr),
            env_sq: 0.0,
            current_gain: 1.0,
        }
    }

    /// Processes an audio frame in place with `boost_pct` clamped to `[0.0, 100.0]`.
    ///
    /// Performs zero heap allocations and sanitizes non-finite samples to `0.0`.
    pub fn process_frame(&mut self, buf: &mut [f32], boost_pct: f32) {
        let boost = if boost_pct.is_finite() {
            boost_pct.clamp(0.0, 100.0) * 0.01
        } else {
            0.0
        };

        for sample in buf.iter_mut() {
            let input_finite = sample.is_finite();
            let x = if input_finite { *sample } else { 0.0 };

            let sq = x * x;
            let env_coeff = if sq > self.env_sq {
                self.attack_coeff
            } else {
                self.release_coeff
            };
            self.env_sq += env_coeff * (sq - self.env_sq);
            if !self.env_sq.is_finite() || self.env_sq < 0.0 {
                self.env_sq = 0.0;
            }
            let env_rms = self.env_sq.sqrt();

            let target_gain = compute_target_gain(env_rms, boost);
            self.current_gain += self.gain_smooth_coeff * (target_gain - self.current_gain);
            if !self.current_gain.is_finite() || self.current_gain <= 0.0 {
                self.current_gain = 1.0;
            }

            if !input_finite {
                *sample = 0.0;
                continue;
            }

            let limited = soft_limit(x * self.current_gain);
            *sample = if limited.is_finite() { limited } else { 0.0 };
        }
    }

    /// Resets envelope and smoothed gain state to unity defaults.
    pub fn reset(&mut self) {
        self.env_sq = 0.0;
        self.current_gain = 1.0;
    }
}

fn time_constant_coeff(seconds: f32, sample_rate: f32) -> f32 {
    1.0 - (-1.0 / (seconds * sample_rate)).exp()
}

fn compute_target_gain(env_rms: f32, boost: f32) -> f32 {
    if boost <= 0.0 {
        return 1.0;
    }

    let env_db = 20.0 * env_rms.max(MIN_ENV_RMS).log10();
    let floor_factor = smoothstep(FLOOR_GATE_LOW_DB, FLOOR_GATE_HIGH_DB, env_db);
    if floor_factor <= 0.0 {
        return 1.0;
    }

    let threshold_db = -18.0 - 18.0 * boost;
    let ratio = 1.0 + 2.5 * boost;
    let makeup_db = 14.0 * boost;

    let comp_db = if env_db > threshold_db {
        -(env_db - threshold_db) * (1.0 - 1.0 / ratio)
    } else {
        0.0
    };

    let net_db = (comp_db + makeup_db) * floor_factor;
    10.0_f32.powf(net_db / 20.0)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn soft_limit(y: f32) -> f32 {
    let abs_y = y.abs();
    if abs_y <= LIMITER_KNEE_LINEAR {
        return y;
    }
    let headroom = LIMITER_CEILING_LINEAR - LIMITER_KNEE_LINEAR;
    let excess = abs_y - LIMITER_KNEE_LINEAR;
    let limited =
        (LIMITER_KNEE_LINEAR + headroom * (excess / headroom).tanh()).min(LIMITER_CEILING_LINEAR);
    limited.copysign(y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn rms(samples: &[f32]) -> f32 {
        let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum_sq / samples.len() as f64).sqrt() as f32
    }

    fn db_to_linear(db: f32) -> f32 {
        10.0_f32.powf(db / 20.0)
    }

    fn db_diff(out_rms: f32, in_rms: f32) -> f32 {
        20.0 * (out_rms.max(1e-12) / in_rms.max(1e-12)).log10()
    }

    #[test]
    fn leveler_boosts_quiet_speech_without_clipping_loud() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut leveler = VoiceLeveler::new(sr);

        // -32 dBFS RMS 1 kHz sine
        let amp = db_to_linear(-32.0) * std::f32::consts::SQRT_2;
        let mut quiet: Vec<f32> = (0..48_000)
            .map(|i| amp * (TAU * 1_000.0 * (i as f32) / sr).sin())
            .collect();
        let in_rms = rms(&quiet[24_000..]);
        leveler.process_frame(&mut quiet, 100.0);
        let out_rms = rms(&quiet[24_000..]);
        let boost_db = db_diff(out_rms, in_rms);
        assert!(
            boost_db >= 6.0,
            "expected >= 6 dB boost for -32 dBFS signal, got {boost_db:.2} dB"
        );

        // Loud 0.95 amplitude signal stays <= 0.95 and strictly < 1.0
        leveler.reset();
        let mut loud: Vec<f32> = (0..48_000)
            .map(|i| 0.95 * (TAU * 1_000.0 * (i as f32) / sr).sin())
            .collect();
        leveler.process_frame(&mut loud, 100.0);
        for (idx, &s) in loud.iter().enumerate() {
            assert!(s.is_finite(), "non-finite sample at {idx}");
            assert!(
                s.abs() <= 0.95 && s.abs() < 1.0,
                "expected sample <= 0.95 and < 1.0 at {idx}, got {s}"
            );
        }
    }

    #[test]
    fn leveler_does_not_amplify_silence_or_floor() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut leveler = VoiceLeveler::new(sr);

        let amp = db_to_linear(-65.0) * std::f32::consts::SQRT_2;
        let mut floor_sig: Vec<f32> = (0..48_000)
            .map(|i| amp * (TAU * 1_000.0 * (i as f32) / sr).sin())
            .collect();
        let in_rms = rms(&floor_sig[24_000..]);
        leveler.process_frame(&mut floor_sig, 100.0);
        let out_rms = rms(&floor_sig[24_000..]);
        let change_db = db_diff(out_rms, in_rms);
        assert!(
            change_db <= 1.0,
            "expected -65 dBFS floor not to increase > 1.0 dB, got {change_db:.2} dB"
        );
    }

    #[test]
    fn leveler_zero_boost_is_transparent_below_limiter() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut leveler = VoiceLeveler::new(sr);

        let amp = db_to_linear(-20.0) * std::f32::consts::SQRT_2;
        let mut sig: Vec<f32> = (0..48_000)
            .map(|i| amp * (TAU * 1_000.0 * (i as f32) / sr).sin())
            .collect();
        let in_rms = rms(&sig[24_000..]);
        leveler.process_frame(&mut sig, 0.0);
        let out_rms = rms(&sig[24_000..]);
        let diff_db = db_diff(out_rms, in_rms);
        assert!(
            diff_db.abs() <= 0.5,
            "expected zero boost to be within +-0.5 dB, got {diff_db:.2} dB"
        );
    }

    #[test]
    fn leveler_sanitizes_non_finite_samples() {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let mut leveler = VoiceLeveler::new(sr);

        let mut buf = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        let amp = db_to_linear(-20.0) * std::f32::consts::SQRT_2;
        for i in 0..48_000 {
            buf.push(amp * (TAU * 1_000.0 * (i as f32) / sr).sin());
        }

        leveler.process_frame(&mut buf, 50.0);
        assert_eq!(buf[0], 0.0);
        assert_eq!(buf[1], 0.0);
        assert_eq!(buf[2], 0.0);
        assert_eq!(buf[3], 0.0);

        for (idx, &s) in buf.iter().enumerate() {
            assert!(s.is_finite(), "non-finite sample at {idx}: {s}");
        }
        assert!(rms(&buf[24_004..]) > 0.05);
    }
}
