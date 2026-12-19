//! Lock-free DSP parameter and audio meter state shared between UI and audio callbacks.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

const MIN_DB: f32 = -96.0;

/// Denoiser processing mode trading off latency against noise-suppression quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum DenoiseMode {
    #[default]
    LowLatency = 0,
    Quality = 1,
}

impl DenoiseMode {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Quality,
            _ => Self::LowLatency,
        }
    }
}

/// Mains hum fundamental frequency targeted by the notch filter bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum HumFrequency {
    #[default]
    Hz60 = 0,
    Hz50 = 1,
}

impl HumFrequency {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Hz50,
            _ => Self::Hz60,
        }
    }
}

/// Plain-value snapshot of all user-controllable DSP parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DspParams {
    pub bypass: bool,
    pub cleanup_pct: f32,
    pub hum_cut: bool,
    pub hum_freq: HumFrequency,
    pub voice_boost_pct: f32,
    pub mode: DenoiseMode,
    /// When `true`, routes neural denoising through the lightweight low-power backend
    /// (e.g. RNNoise) automatically on battery power. Not persisted per microphone.
    pub low_power: bool,
}

impl Default for DspParams {
    fn default() -> Self {
        Self {
            bypass: false,
            cleanup_pct: 80.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz60,
            voice_boost_pct: 30.0,
            mode: DenoiseMode::LowLatency,
            low_power: false,
        }
    }
}

/// Lock-free atomic container for `DspParams` safe for real-time audio callbacks.
#[derive(Debug)]
pub struct SharedParams {
    bypass: AtomicBool,
    cleanup_pct_bits: AtomicU32,
    hum_cut: AtomicBool,
    hum_freq: AtomicU8,
    voice_boost_pct_bits: AtomicU32,
    mode: AtomicU8,
    low_power: AtomicBool,
}

impl SharedParams {
    /// Creates a new `SharedParams` initialized with `params` (clamped/sanitized).
    pub fn new(params: DspParams) -> Self {
        Self {
            bypass: AtomicBool::new(params.bypass),
            cleanup_pct_bits: AtomicU32::new(sanitize_pct(params.cleanup_pct).to_bits()),
            hum_cut: AtomicBool::new(params.hum_cut),
            hum_freq: AtomicU8::new(params.hum_freq as u8),
            voice_boost_pct_bits: AtomicU32::new(sanitize_pct(params.voice_boost_pct).to_bits()),
            mode: AtomicU8::new(params.mode as u8),
            low_power: AtomicBool::new(params.low_power),
        }
    }

    /// Reads an atomic snapshot of all parameters.
    pub fn snapshot(&self) -> DspParams {
        DspParams {
            bypass: self.bypass.load(Ordering::Relaxed),
            cleanup_pct: f32::from_bits(self.cleanup_pct_bits.load(Ordering::Relaxed)),
            hum_cut: self.hum_cut.load(Ordering::Relaxed),
            hum_freq: HumFrequency::from_u8(self.hum_freq.load(Ordering::Relaxed)),
            voice_boost_pct: f32::from_bits(self.voice_boost_pct_bits.load(Ordering::Relaxed)),
            mode: DenoiseMode::from_u8(self.mode.load(Ordering::Relaxed)),
            low_power: self.low_power.load(Ordering::Relaxed),
        }
    }

    /// Applies all fields from `params`, sanitizing and clamping percentage values to `[0.0, 100.0]`.
    pub fn apply(&self, params: &DspParams) {
        self.set_bypass(params.bypass);
        self.set_cleanup_pct(params.cleanup_pct);
        self.set_hum_cut(params.hum_cut);
        self.set_hum_freq(params.hum_freq);
        self.set_voice_boost_pct(params.voice_boost_pct);
        self.set_mode(params.mode);
        self.set_low_power(params.low_power);
    }

    /// Enables or disables the lightweight low-power denoiser backend.
    pub fn set_low_power(&self, low_power: bool) {
        self.low_power.store(low_power, Ordering::Relaxed);
    }

    /// Sets the DSP bypass flag.
    pub fn set_bypass(&self, bypass: bool) {
        self.bypass.store(bypass, Ordering::Relaxed);
    }

    /// Sets noise cleanup strength percentage, clamped to `[0.0, 100.0]`.
    pub fn set_cleanup_pct(&self, cleanup_pct: f32) {
        self.cleanup_pct_bits
            .store(sanitize_pct(cleanup_pct).to_bits(), Ordering::Relaxed);
    }

    /// Enables or disables the mains hum notch filter.
    pub fn set_hum_cut(&self, hum_cut: bool) {
        self.hum_cut.store(hum_cut, Ordering::Relaxed);
    }

    /// Sets the mains hum fundamental frequency (`60 Hz` or `50 Hz`).
    pub fn set_hum_freq(&self, hum_freq: HumFrequency) {
        self.hum_freq.store(hum_freq as u8, Ordering::Relaxed);
    }

    /// Sets voice boost percentage, clamped to `[0.0, 100.0]`.
    pub fn set_voice_boost_pct(&self, voice_boost_pct: f32) {
        self.voice_boost_pct_bits
            .store(sanitize_pct(voice_boost_pct).to_bits(), Ordering::Relaxed);
    }

    /// Sets the denoiser latency/quality mode.
    pub fn set_mode(&self, mode: DenoiseMode) {
        self.mode.store(mode as u8, Ordering::Relaxed);
    }
}

impl Default for SharedParams {
    fn default() -> Self {
        Self::new(DspParams::default())
    }
}

/// Snapshot of input and output linear RMS and peak levels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeterSnapshot {
    pub input_rms: f32,
    pub input_peak: f32,
    pub output_rms: f32,
    pub output_peak: f32,
}

/// Lock-free atomic level meters written by the audio engine and read by the UI.
#[derive(Debug)]
pub struct SharedMeters {
    input_rms_bits: AtomicU32,
    input_peak_bits: AtomicU32,
    output_rms_bits: AtomicU32,
    output_peak_bits: AtomicU32,
}

impl SharedMeters {
    /// Creates a new zero-initialized `SharedMeters`.
    pub fn new() -> Self {
        let zero_bits = 0.0_f32.to_bits();
        Self {
            input_rms_bits: AtomicU32::new(zero_bits),
            input_peak_bits: AtomicU32::new(zero_bits),
            output_rms_bits: AtomicU32::new(zero_bits),
            output_peak_bits: AtomicU32::new(zero_bits),
        }
    }

    /// Updates input RMS and peak levels, sanitizing non-finite values to `0.0`.
    pub fn update_input(&self, rms: f32, peak: f32) {
        self.input_rms_bits
            .store(sanitize_finite(rms).to_bits(), Ordering::Relaxed);
        self.input_peak_bits
            .store(sanitize_finite(peak).to_bits(), Ordering::Relaxed);
    }

    /// Updates output RMS and peak levels, sanitizing non-finite values to `0.0`.
    pub fn update_output(&self, rms: f32, peak: f32) {
        self.output_rms_bits
            .store(sanitize_finite(rms).to_bits(), Ordering::Relaxed);
        self.output_peak_bits
            .store(sanitize_finite(peak).to_bits(), Ordering::Relaxed);
    }

    /// Reads the latest input/output meter levels.
    pub fn snapshot(&self) -> MeterSnapshot {
        MeterSnapshot {
            input_rms: f32::from_bits(self.input_rms_bits.load(Ordering::Relaxed)),
            input_peak: f32::from_bits(self.input_peak_bits.load(Ordering::Relaxed)),
            output_rms: f32::from_bits(self.output_rms_bits.load(Ordering::Relaxed)),
            output_peak: f32::from_bits(self.output_peak_bits.load(Ordering::Relaxed)),
        }
    }

    /// Converts a linear amplitude (`>= 0.0`) to dBFS, floored at `-96.0 dBFS`.
    pub fn linear_to_db(x: f32) -> f32 {
        if !x.is_finite() || x <= 0.0 {
            return MIN_DB;
        }
        (20.0 * x.log10()).max(MIN_DB)
    }
}

impl Default for SharedMeters {
    fn default() -> Self {
        Self::new()
    }
}

fn sanitize_finite(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

fn sanitize_pct(value: f32) -> f32 {
    sanitize_finite(value).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_params_round_trip_and_clamp() {
        let shared = SharedParams::new(DspParams::default());
        assert_eq!(shared.snapshot(), DspParams::default());

        let updated = DspParams {
            bypass: true,
            cleanup_pct: 145.0,
            hum_cut: false,
            hum_freq: HumFrequency::Hz50,
            voice_boost_pct: -12.5,
            mode: DenoiseMode::Quality,
            low_power: true,
        };
        shared.apply(&updated);

        let snap = shared.snapshot();
        assert!(snap.bypass);
        assert_eq!(snap.cleanup_pct, 100.0);
        assert!(!snap.hum_cut);
        assert_eq!(snap.hum_freq, HumFrequency::Hz50);
        assert_eq!(snap.voice_boost_pct, 0.0);
        assert_eq!(snap.mode, DenoiseMode::Quality);
        assert!(snap.low_power);
    }

    #[test]
    fn shared_params_sanitizes_non_finite_and_individual_setters() {
        let shared = SharedParams::default();
        shared.set_bypass(true);
        shared.set_cleanup_pct(f32::NAN);
        shared.set_hum_cut(false);
        shared.set_hum_freq(HumFrequency::Hz50);
        shared.set_voice_boost_pct(f32::INFINITY);
        shared.set_mode(DenoiseMode::Quality);

        let snap = shared.snapshot();
        assert!(snap.bypass);
        assert_eq!(snap.cleanup_pct, 0.0);
        assert!(!snap.hum_cut);
        assert_eq!(snap.hum_freq, HumFrequency::Hz50);
        assert_eq!(snap.voice_boost_pct, 0.0);
        assert_eq!(snap.mode, DenoiseMode::Quality);

        shared.set_cleanup_pct(42.5);
        shared.set_voice_boost_pct(75.0);
        let snap2 = shared.snapshot();
        assert_eq!(snap2.cleanup_pct, 42.5);
        assert_eq!(snap2.voice_boost_pct, 75.0);
    }

    #[test]
    fn shared_meters_atomic_round_trip_and_db() {
        let meters = SharedMeters::new();
        meters.update_input(0.25, 0.5);
        meters.update_output(0.125, 0.75);

        let snap = meters.snapshot();
        assert!(snap.input_rms.is_finite());
        assert!(snap.input_peak.is_finite());
        assert!(snap.output_rms.is_finite());
        assert!(snap.output_peak.is_finite());
        assert_eq!(snap.input_rms, 0.25);
        assert_eq!(snap.input_peak, 0.5);
        assert_eq!(snap.output_rms, 0.125);
        assert_eq!(snap.output_peak, 0.75);

        assert_eq!(SharedMeters::linear_to_db(1.0), 0.0);
        let floor_db = SharedMeters::linear_to_db(0.0);
        assert!(floor_db.is_finite() && floor_db <= -90.0);

        let half_db = SharedMeters::linear_to_db(0.5);
        assert!((half_db - (-6.0206)).abs() < 0.01, "got {half_db}");

        // Non-finite meter updates sanitize to 0.0
        meters.update_input(f32::NAN, f32::INFINITY);
        meters.update_output(f32::NEG_INFINITY, f32::NAN);
        let sanitized = meters.snapshot();
        assert_eq!(sanitized, MeterSnapshot::default());
        assert!(SharedMeters::linear_to_db(f32::NAN).is_finite());
        assert!(SharedMeters::linear_to_db(-0.5) <= -90.0);
    }
}
