use std::f32::consts::TAU;

use audio_engine::denoiser::PassThroughDenoiser;
use audio_engine::pipeline::DspPipeline;
use audio_engine::{DenoiseMode, DspParams, HumFrequency, FRAME_SIZE, INTERNAL_SAMPLE_RATE};

fn fill_sine(buf: &mut [f32; FRAME_SIZE], freq_hz: f32, amp: f32, sample_offset: usize) {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    for (i, sample) in buf.iter_mut().enumerate() {
        let t = (sample_offset + i) as f32 / sr;
        *sample = amp * (TAU * freq_hz * t).sin();
    }
}

fn fill_sum_sines(buf: &mut [f32; FRAME_SIZE], tones: &[(f32, f32)], sample_offset: usize) {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    for (i, sample) in buf.iter_mut().enumerate() {
        let t = (sample_offset + i) as f32 / sr;
        *sample = tones.iter().map(|&(f, a)| a * (TAU * f * t).sin()).sum();
    }
}

fn frame_rms(buf: &[f32]) -> f32 {
    let sum_sq: f64 = buf.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / buf.len() as f64).sqrt() as f32
}

fn db_diff(a: f32, b: f32) -> f32 {
    20.0 * (a.max(1e-12) / b.max(1e-12)).log10()
}

#[test]
fn pipeline_suppresses_hum_and_preserves_meters() {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    let mut pipeline = DspPipeline::new(sr, Box::new(PassThroughDenoiser::new()));
    let params = DspParams {
        bypass: false,
        cleanup_pct: 80.0,
        hum_cut: true,
        hum_freq: HumFrequency::Hz60,
        voice_boost_pct: 0.0,
        mode: DenoiseMode::LowLatency,
        low_power: false,
    };

    let mut input = [0.0_f32; FRAME_SIZE];
    let mut output = [0.0_f32; FRAME_SIZE];

    // Feed pure 60 Hz hum for 100 frames (1.0 s) so the high-Q notch settles.
    let mut last_meters = Default::default();
    for frame in 0..100 {
        fill_sine(&mut input, 60.0, 0.5, frame * FRAME_SIZE);
        last_meters = pipeline.process_frame(&input, &mut output, &params);
    }

    let expected_in_rms = frame_rms(&input);
    let expected_in_peak = input.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(
        (last_meters.input_rms - expected_in_rms).abs() < 1e-5,
        "input meter should reflect pre-cleanup level ({expected_in_rms:.5}), got {:.5}",
        last_meters.input_rms
    );
    assert!(
        (last_meters.input_peak - expected_in_peak).abs() < 1e-5,
        "input peak should reflect pre-cleanup peak ({expected_in_peak:.5}), got {:.5}",
        last_meters.input_peak
    );
    let hum_atten_db = db_diff(last_meters.output_rms, last_meters.input_rms);
    assert!(
        hum_atten_db <= -18.0,
        "expected >= 18 dB suppression on pure 60 Hz hum, got {hum_atten_db:.2} dB"
    );
    assert!(
        (last_meters.output_rms - frame_rms(&output)).abs() < 1e-5,
        "output meter RMS must match post-limiter output buffer"
    );

    // Feed 60 Hz hum + 1 kHz speech-like tone; speech should pass cleanly.
    pipeline.reset();
    for frame in 0..100 {
        fill_sum_sines(
            &mut input,
            &[(60.0, 0.25), (1_000.0, 0.35)],
            frame * FRAME_SIZE,
        );
        last_meters = pipeline.process_frame(&input, &mut output, &params);
    }
    let expected_speech_rms = 0.35 / std::f32::consts::SQRT_2;
    let speech_diff_db = db_diff(last_meters.output_rms, expected_speech_rms);
    assert!(
        speech_diff_db.abs() <= 1.5,
        "expected 1 kHz tone preserved within +-1.5 dB after hum cut, got {speech_diff_db:.2} dB"
    );
}

#[test]
fn pipeline_bypass_matches_raw_input_after_crossfade() {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    let mut pipeline = DspPipeline::new(sr, Box::new(PassThroughDenoiser::new()));
    let params = DspParams {
        bypass: true,
        cleanup_pct: 100.0,
        hum_cut: true,
        hum_freq: HumFrequency::Hz60,
        voice_boost_pct: 100.0,
        mode: DenoiseMode::LowLatency,
        low_power: false,
    };

    let mut input = [0.0_f32; FRAME_SIZE];
    let mut output = [0.0_f32; FRAME_SIZE];

    // Frame 1 performs the 10 ms crossfade from active (0.0) to bypassed (1.0).
    fill_sum_sines(&mut input, &[(60.0, 0.3), (1_000.0, 0.2)], 0);
    let _ = pipeline.process_frame(&input, &mut output, &params);

    // Frame 2 must match sanitized raw input within 1e-5.
    fill_sum_sines(&mut input, &[(60.0, 0.3), (1_000.0, 0.2)], FRAME_SIZE);
    let meters = pipeline.process_frame(&input, &mut output, &params);

    for (idx, (&got, &want)) in output.iter().zip(input.iter()).enumerate() {
        assert!(
            (got - want).abs() <= 1e-5,
            "sample {idx} mismatch in bypass: got {got}, want {want}"
        );
    }
    assert!(
        (meters.output_rms - meters.input_rms).abs() <= 1e-5,
        "bypassed RMS should match input RMS"
    );
}

#[test]
fn pipeline_bypass_toggle_has_no_step_discontinuity() {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    let mut pipeline = DspPipeline::new(sr, Box::new(PassThroughDenoiser::new()));

    let active_params = DspParams {
        bypass: false,
        cleanup_pct: 0.0,
        hum_cut: false,
        hum_freq: HumFrequency::Hz60,
        voice_boost_pct: 100.0, // Strong gain difference vs raw input
        mode: DenoiseMode::LowLatency,
        low_power: false,
    };
    let bypass_params = DspParams {
        bypass: true,
        ..active_params
    };

    let mut input = [0.0_f32; FRAME_SIZE];
    let mut output = [0.0_f32; FRAME_SIZE];

    // Warm up voice leveler on a quiet 1 kHz sine (-28 dBFS) shifted by +pi/2 so frame
    // boundaries land directly on the positive peak (|input[0]| == amp).
    let freq_hz = 1_000.0;
    let amp = 0.056;
    let phase = std::f32::consts::FRAC_PI_2;
    for frame in 0..40 {
        for (i, sample) in input.iter_mut().enumerate() {
            let t = (frame * FRAME_SIZE + i) as f32 / sr;
            *sample = amp * (TAU * freq_hz * t + phase).sin();
        }
        let _ = pipeline.process_frame(&input, &mut output, &active_params);
    }
    let last_active_sample = output[FRAME_SIZE - 1];
    let active_rms = frame_rms(&output);

    // Toggle bypass ON at the peak of the sine wave.
    for (i, sample) in input.iter_mut().enumerate() {
        let t = (40 * FRAME_SIZE + i) as f32 / sr;
        *sample = amp * (TAU * freq_hz * t + phase).sin();
    }
    let _ = pipeline.process_frame(&input, &mut output, &bypass_params);

    // Verify there really was a substantial gain difference before toggling.
    let raw_rms = frame_rms(&input);
    assert!(
        active_rms > raw_rms * 1.8,
        "expected boosted active RMS ({active_rms:.4}) >> raw RMS ({raw_rms:.4})"
    );

    // Maximum sample-to-sample delta across the boundary and crossfade frame.
    let boundary_delta = (output[0] - last_active_sample).abs();
    let max_frame_delta = output
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(boundary_delta, f32::max);

    // Expected max step for a boosted 1 kHz sine is ~amp_boosted * TAU * 1000 / 48000.
    let max_allowed_step = (active_rms * std::f32::consts::SQRT_2) * (TAU * freq_hz / sr) + 0.01;

    // Prove an unsmoothed bypass switch at this peak would violate max_allowed_step.
    let unsmoothed_step = (last_active_sample - input[0]).abs();
    assert!(
        unsmoothed_step > max_allowed_step * 2.0,
        "test setup must produce a large unsmoothed step at the toggle boundary: unsmoothed_step={unsmoothed_step:.5}, max_allowed_step={max_allowed_step:.5}"
    );

    assert!(
        max_frame_delta <= max_allowed_step,
        "step discontinuity detected on bypass toggle: max_delta={max_frame_delta:.5}, allowed={max_allowed_step:.5}, boundary_delta={boundary_delta:.5}"
    );
}

#[test]
fn pipeline_mode_switch_is_panic_free_and_finite() {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    let mut pipeline = DspPipeline::with_mode_denoisers(
        sr,
        Box::new(PassThroughDenoiser::new()),
        Some(Box::new(PassThroughDenoiser::new())),
    );

    let mut input = [0.0_f32; FRAME_SIZE];
    let mut output = [0.0_f32; FRAME_SIZE];

    for frame in 0..20 {
        let mode = if frame % 2 == 0 {
            DenoiseMode::LowLatency
        } else {
            DenoiseMode::Quality
        };
        let params = DspParams {
            bypass: false,
            cleanup_pct: 80.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz60,
            voice_boost_pct: 50.0,
            mode,
            low_power: false,
        };
        fill_sum_sines(
            &mut input,
            &[(300.0, 0.3), (1_200.0, 0.4)],
            frame * FRAME_SIZE,
        );
        let meters = pipeline.process_frame(&input, &mut output, &params);
        assert!(
            output
                .iter()
                .all(|&s| s.is_finite() && (-1.0..=1.0).contains(&s)),
            "non-finite or out-of-range sample at frame {frame}"
        );
        assert!(meters.input_rms.is_finite());
        assert!(meters.input_peak.is_finite());
        assert!(meters.output_rms.is_finite());
        assert!(meters.output_peak.is_finite());
    }

    // Also verify switching to Quality when quality denoiser is None falls back cleanly.
    let mut single_pipeline = DspPipeline::new(sr, Box::new(PassThroughDenoiser::new()));
    let quality_params = DspParams {
        mode: DenoiseMode::Quality,
        ..DspParams::default()
    };
    let meters = single_pipeline.process_frame(&input, &mut output, &quality_params);
    assert!(output
        .iter()
        .all(|&s| s.is_finite() && (-1.0..=1.0).contains(&s)));
    assert!(meters.output_rms.is_finite() && meters.output_peak.is_finite());
}

#[test]
fn pipeline_sanitizes_nan_input_and_meters_stay_finite() {
    let sr = INTERNAL_SAMPLE_RATE as f32;
    let mut pipeline = DspPipeline::new(sr, Box::new(PassThroughDenoiser::new()));
    let params = DspParams {
        bypass: false,
        cleanup_pct: 80.0,
        hum_cut: true,
        hum_freq: HumFrequency::Hz60,
        voice_boost_pct: 60.0,
        mode: DenoiseMode::LowLatency,
        low_power: false,
    };

    let mut input = [0.0_f32; FRAME_SIZE];
    fill_sine(&mut input, 1_000.0, 0.3, 0);
    input[0] = f32::NAN;
    input[1] = f32::INFINITY;
    input[2] = f32::NEG_INFINITY;
    input[240] = f32::NAN;
    input[479] = f32::INFINITY;

    let mut output = [0.0_f32; FRAME_SIZE];
    let meters = pipeline.process_frame(&input, &mut output, &params);

    assert!(
        output
            .iter()
            .all(|&s| s.is_finite() && (-1.0..=1.0).contains(&s)),
        "output must remain finite and clamped in [-1.0, 1.0]"
    );
    assert!(meters.input_rms.is_finite());
    assert!(meters.input_peak.is_finite());
    assert!(meters.output_rms.is_finite());
    assert!(meters.output_peak.is_finite());
    assert!(meters.input_rms >= 0.0 && meters.input_peak >= 0.0);
    assert!(meters.output_rms >= 0.0 && meters.output_peak >= 0.0);
}

#[test]
fn pipeline_full_bypass_skips_denoiser_and_low_power_selects_lightweight_slot() {
    use audio_engine::denoiser::{Denoiser, DenoiserError};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct CountingDenoiser(Arc<AtomicUsize>);
    impl Denoiser for CountingDenoiser {
        fn frame_size(&self) -> usize {
            FRAME_SIZE
        }
        fn latency_samples(&self) -> usize {
            FRAME_SIZE
        }
        fn set_cleanup_pct(&mut self, _pct: f32) {}
        fn process_frame(
            &mut self,
            input: &[f32],
            output: &mut [f32],
        ) -> Result<f32, DenoiserError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            output.copy_from_slice(input);
            Ok(0.0)
        }
        fn reset(&mut self) {}
    }

    let primary_calls = Arc::new(AtomicUsize::new(0));
    let lp_calls = Arc::new(AtomicUsize::new(0));
    let mut pipeline = DspPipeline::new(
        INTERNAL_SAMPLE_RATE as f32,
        Box::new(CountingDenoiser(Arc::clone(&primary_calls))),
    );
    pipeline.set_low_power_denoiser(Some(Box::new(CountingDenoiser(Arc::clone(&lp_calls)))));

    let input = [0.1_f32; FRAME_SIZE];
    let mut output = [0.0_f32; FRAME_SIZE];

    // Normal active frame uses primary denoiser.
    let _ = pipeline.process_frame(&input, &mut output, &DspParams::default());
    assert_eq!(primary_calls.load(Ordering::Relaxed), 1);
    assert_eq!(lp_calls.load(Ordering::Relaxed), 0);

    // Low-power frame uses lightweight denoiser slot.
    let lp_params = DspParams {
        low_power: true,
        ..DspParams::default()
    };
    let _ = pipeline.process_frame(&input, &mut output, &lp_params);
    assert_eq!(primary_calls.load(Ordering::Relaxed), 1);
    assert_eq!(lp_calls.load(Ordering::Relaxed), 1);

    // First bypass frame crossfades; second bypass frame skips denoiser completely.
    let bypass_params = DspParams {
        bypass: true,
        ..DspParams::default()
    };
    let _ = pipeline.process_frame(&input, &mut output, &bypass_params);
    let calls_after_fade = primary_calls.load(Ordering::Relaxed);
    let _ = pipeline.process_frame(&input, &mut output, &bypass_params);
    assert_eq!(primary_calls.load(Ordering::Relaxed), calls_after_fade);
    assert_eq!(lp_calls.load(Ordering::Relaxed), 1);
}
