//! Core cross-platform DSP engine and shared lock-free state for NoiceCanceller.

pub mod branding;
pub mod denoiser;
pub mod devices;
pub mod filters;
pub mod leveler;
pub mod params;
pub mod pipeline;
pub mod resample;
pub mod ring;
pub mod session;

pub use params::{DenoiseMode, DspParams, HumFrequency, MeterSnapshot, SharedMeters, SharedParams};

/// Internal DSP processing sample rate in Hz (48 kHz).
pub const INTERNAL_SAMPLE_RATE: u32 = 48_000;

/// Internal DSP hop/frame size in samples (10 ms at 48 kHz).
pub const FRAME_SIZE: usize = 480;
