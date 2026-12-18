# NoiceCanceller Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a GPLv3, low-latency macOS noise-cancellation menu-bar app with a pure-Rust 48 kHz DSP engine (DeepFilterNet + hum notch + voice leveler), per-microphone profiles, and a renamed GPLv3 BlackHole virtual microphone (`NoiceCanceller Mic`), structured so Windows support can be added later without rewriting DSP or UI code.

**Architecture:** A Cargo workspace with two crates — `crates/audio-engine` (cross-platform DSP pipeline, `cpal` I/O, lock-free SPSC ring buffers, resampling, clock-drift control, and `process_wav` offline CLI) and `crates/app` (`eframe`/`egui` + `tray-icon` menu-bar UI and JSON profile store) — plus an isolated `driver-macos/` directory containing the custom-renamed GPLv3 BlackHole CoreAudio HAL plug-in and shell install/uninstall scripts. All real-time audio callbacks communicate strictly via lock-free atomics and SPSC ring buffers; all branding constants live in one place.

**Tech Stack:** Rust (stable, ≥ 1.95 recommended for latest `cpal`/`ringbuf`/`eframe`/`tray-icon`), `deep_filter` (`tract` backend, DeepFilterNet3 & DeepFilterNet3_ll ONNX models), optional `nnnoiseless` fallback, `cpal`, `rubato`, `ringbuf`, `hound`, `eframe`/`egui`, `tray-icon`, `serde`/`serde_json`, `directories`, Xcode/`xcodebuild` + `codesign` for `driver-macos/`.

**Spec:** [2026-12-18-noice-canceller-design.md](../specs/2026-12-18-noice-canceller-design.md)

## Global Constraints

- **License:** GPLv3 across the project; preserve upstream GPLv3 license and copyright notices in `driver-macos/`.
- **Centralized branding:** App name (`NoiceCanceller`), virtual mic name (`NoiceCanceller Mic`), bundle IDs, config directory name, and driver UID live in centralized constants (`crates/audio-engine/src/branding.rs` and `driver-macos/config.env`).
- **No BlackHole trademarks:** Remove all BlackHole names, logos, bundle IDs, UIDs, manufacturer strings, and trademarks from `driver-macos/`.
- **Platform (v1):** macOS only for virtual driver and local bundle, built with ad-hoc signing (`codesign -s -`). Zero macOS-specific UI or driver code inside `crates/audio-engine`.
- **Toolchain floor:** Host currently has `rustc 1.73.0` (`rustup` installed). Update stable (`rustup update stable`) in Task 1 before adding dependencies (latest `eframe`/`ringbuf` require `1.95.0`; `cpal` requires `1.85.0`; `tray-icon` requires `1.92`).
- **Real-time audio safety:** OS audio callbacks must never block, lock mutexes, allocate memory, do disk I/O, or log.
- **Internal audio format:** 48 kHz, mono `f32`, 10 ms / 480-sample hop. Arbitrary input rates/channels downmix & resample to 48 kHz; cleaned mono duplicates to L+R (`2ch`) for output.
- **Monitor safety:** `Monitor` must default to OFF on every app launch, never be persisted as ON, and show a headphone-only warning when enabled.
- **No heavy web toolchain:** Single Rust toolchain for audio engine and UI (plus the small C/Xcode driver build).

## Review Focus

1. **Corrupt, truncated, or empty `profiles.json` on launch** → `ProfileStore::load` falls back cleanly to defaults without panicking or blocking future saves. *(Test in Task 8.)*
2. **Non-finite (`NaN`/`Inf`) samples from a glitchy mic/driver** → Filters and leveler sanitize non-finite inputs to `0.0`, reset poisoned filter state, and always emit finite samples clamped within `[-1.0, 1.0]`. *(Test in Task 2 & Task 4.)*
3. **Rapid toggling of Bypass or Mode (`Low-Latency` ↔ `Quality`) during active speech** → Click-free short crossfade on Bypass toggle; mode switch never panics or outputs out-of-range samples. *(Test in Task 4.)*
4. **Silence or very low noise floor at `Voice Boost = 100%`** → Leveler compressor/makeup gain does not amplify silence or residual hum floor into audible hiss. *(Test in Task 2.)*
5. **Sample-rate mismatch & hot-unplug mid-stream** (e.g., 44.1 kHz mic → 48 kHz DSP → 96 kHz output, or mic disconnect while running) → Resampler preserves duration and pitch; `AudioSession` transitions cleanly to `SessionState::Error` without crashing or busy-looping. *(Tests in Task 5 & Task 6.)*

---

### Task 1: Workspace Scaffold, Toolchain Check & Core Types

**Files:**
- Create: `Cargo.toml`
- Create: `LICENSE` (full GPLv3 text)
- Create: `.gitignore`
- Create: `crates/audio-engine/Cargo.toml`
- Create: `crates/audio-engine/src/lib.rs`
- Create: `crates/audio-engine/src/branding.rs`
- Create: `crates/audio-engine/src/params.rs`
- Create: `crates/app/Cargo.toml`
- Create: `crates/app/src/main.rs` (minimal placeholder `fn main() {}` so workspace builds)

**Interfaces:**
- Produces:
  - `branding::{APP_NAME, VIRTUAL_MIC_NAME, VIRTUAL_MIC_UID, DRIVER_BUNDLE_ID, APP_BUNDLE_ID, CONFIG_DIR_NAME}` (`&'static str`)
  - `INTERNAL_SAMPLE_RATE: u32 = 48_000`
  - `FRAME_SIZE: usize = 480`
  - `DenoiseMode::{LowLatency, Quality}` (`Clone, Copy, Debug, PartialEq, Eq, Default` — default `LowLatency`)
  - `HumFrequency::{Hz60, Hz50}` (`Clone, Copy, Debug, PartialEq, Eq, Default` — default `Hz60`)
  - `DspParams { bypass: bool, cleanup_pct: f32, hum_cut: bool, hum_freq: HumFrequency, voice_boost_pct: f32, mode: DenoiseMode }` (`Default`: `bypass: false`, `cleanup_pct: 80.0`, `hum_cut: true`, `hum_freq: Hz60`, `voice_boost_pct: 30.0`, `mode: LowLatency`)
  - `SharedParams` (lock-free atomic wrapper with `new(DspParams) -> Self`, `snapshot(&self) -> DspParams`, `apply(&self, &DspParams)`, plus individual setters for each field; zero mutexes)
  - `MeterSnapshot { input_rms: f32, input_peak: f32, output_rms: f32, output_peak: f32 }`
  - `SharedMeters` (lock-free atomic wrapper with `new() -> Self`, `update_input(&self, rms: f32, peak: f32)`, `update_output(&self, rms: f32, peak: f32)`, `snapshot(&self) -> MeterSnapshot`, `linear_to_db(x: f32) -> f32`)

- [ ] **Step 1: Initialize git repo, update Rust toolchain, and scaffold workspace files**
  - Run `git init` in `/Users/jpwhite/code/noice-canceller`.
  - Check `rustc --version`; if `< 1.95.0`, run `rustup update stable` and confirm new version (or pin older compatible crate versions explicitly if offline).
  - Add GPLv3 `LICENSE`, `.gitignore` (`/target`, `driver-macos/build/`, `*.wav`, `.DS_Store`, `models/*.tar.gz`), workspace `Cargo.toml` (`members = ["crates/audio-engine", "crates/app"]`, `resolver = "2"`), and `branding.rs` with centralized constants (`APP_NAME = "NoiceCanceller"`, `VIRTUAL_MIC_NAME = "NoiceCanceller Mic"`, `VIRTUAL_MIC_UID = "com.noicecanceller.mic.2ch"`, `DRIVER_BUNDLE_ID = "com.noicecanceller.mic"`, `APP_BUNDLE_ID = "com.noicecanceller.app"`, `CONFIG_DIR_NAME = "NoiceCanceller"`).

- [ ] **Step 2: Write failing unit tests in `crates/audio-engine/src/params.rs`**
  - `shared_params_round_trip_and_clamp`: verifies `apply` clamps `cleanup_pct` and `voice_boost_pct` to `[0.0, 100.0]`, preserves `bypass`, `hum_cut`, `hum_freq`, `mode`, and `snapshot()` matches.
  - `shared_meters_atomic_round_trip_and_db`: verifies `update_input`/`update_output` store finite values, `linear_to_db(1.0) == 0.0`, `linear_to_db(0.0) <= -90.0` (finite), and `linear_to_db(0.5)` is ≈ `-6.02`.

- [ ] **Step 3: Run test to verify it fails**
  - Run: `cargo test -p audio-engine params::tests`
  - Expected: FAIL (modules/items not yet implemented).

- [ ] **Step 4: Implement `branding.rs`, `params.rs`, and `lib.rs`**
  - Store `f32` values in `AtomicU32` via `f32::to_bits`/`f32::from_bits` with `Ordering::Relaxed` (sanitizing non-finite values to `0.0` on write).
  - Keep `crates/app` compiling as a minimal placeholder.

- [ ] **Step 5: Run tests to verify they pass**
  - Run: `cargo test --workspace`
  - Expected: PASS (all unit tests green, zero warnings).

- [ ] **Step 6: Commit**
  - `git add Cargo.toml Cargo.lock LICENSE .gitignore crates/ && git commit -m "chore: scaffold workspace, branding constants, and lock-free params/meters"`

---

### Task 2: Biquad Filters (HPF + Hum Cut Notch) & Voice Leveler

**Files:**
- Create: `crates/audio-engine/src/filters.rs`
- Create: `crates/audio-engine/src/leveler.rs`
- Modify: `crates/audio-engine/src/lib.rs` (export `filters` and `leveler`)

**Interfaces:**
- Consumes: `params::HumFrequency`, `INTERNAL_SAMPLE_RATE`
- Produces:
  - `Biquad` (`new(b0, b1, b2, a1, a2)`, `process_sample(&mut self, x: f32) -> f32`, `reset(&mut self)`) — Direct Form II Transposed, sanitizes non-finite input and resets state if output becomes non-finite.
  - `HighPassFilter` (`new(sample_rate: f32, cutoff_hz: f32)`, `default_voice(sample_rate: f32)` at `80.0 Hz`, Q = `0.707`, `process_frame(&mut self, buf: &mut [f32])`, `reset(&mut self)`).
  - `HumNotchFilter` (`new(sample_rate: f32, freq: HumFrequency)`, `set_frequency(&mut self, freq: HumFrequency)`, `process_frame(&mut self, buf: &mut [f32])`, `reset(&mut self)`) — cascades notch biquads at fundamental (50 or 60 Hz), 2nd harmonic (100/120 Hz), and 3rd harmonic (150/180 Hz) with Q = `30.0` for surgical hum removal without hollowing speech.
  - `VoiceLeveler` (`new(sample_rate: f32)`, `process_frame(&mut self, buf: &mut [f32], boost_pct: f32)`, `reset(&mut self)`) — envelope-following compressor (threshold decreases and makeup gain increases smoothly with `boost_pct`), noise-floor gate/expansion below `-50 dBFS` so silence is never amplified into hiss, and soft limiter (`tanh` / soft-knee ceiling at `-1.0 dBFS` ≈ `0.891`).

- [ ] **Step 1: Write failing unit tests in `filters.rs` and `leveler.rs`**
  - `hpf_attenuates_sub_bass_preserves_speech`: 25 Hz sine attenuated by ≥ 18 dB; 1 kHz sine within ±1 dB after settle.
  - `hum_notch_60hz_and_harmonics_cut_cleanly`: 60 Hz, 120 Hz, and 180 Hz sines each attenuated by ≥ 18 dB; 1 kHz sine within ±0.5 dB.
  - `hum_notch_50hz_mode`: switching to `HumFrequency::Hz50` attenuates 50 Hz, 100 Hz, and 150 Hz by ≥ 18 dB.
  - `filters_survive_nan_and_inf`: feed `f32::NAN` and `f32::INFINITY` followed by normal sine; output is always finite and recovers cleanly.
  - `leveler_boosts_quiet_speech_without_clipping_loud`: quiet `-32 dBFS` 1 kHz signal increases RMS by ≥ 6 dB at `boost_pct = 100.0`; loud `0.95` amplitude signal stays ≤ `0.95` and strictly `< 1.0`.
  - `leveler_does_not_amplify_silence_or_floor`: `-65 dBFS` signal at `boost_pct = 100.0` does **not** increase RMS by more than `1.0 dB` (Review Focus #4).
  - `leveler_zero_boost_is_transparent_below_limiter`: at `boost_pct = 0.0`, `-20 dBFS` sine RMS stays within ±0.5 dB.
  - `leveler_sanitizes_non_finite_samples`: `NaN`/`Inf` produce finite `0.0` and do not poison subsequent samples (Review Focus #2).

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test -p audio-engine --lib`
  - Expected: FAIL (modules not defined).

- [ ] **Step 3: Implement `filters.rs` and `leveler.rs`**
  - Use RBJ Audio EQ Cookbook formulas for HPF and notch biquad coefficients.
  - Precompute zero-allocation state; no heap allocations inside `process_frame`.
  - In `VoiceLeveler`, compute RMS/peak envelope with smooth attack (~5 ms) and release (~80 ms); interpolate makeup gain smoothly per sample so parameter changes never click; suppress makeup gain below `-50 dBFS`.

- [ ] **Step 4: Run tests to verify they pass**
  - Run: `cargo test -p audio-engine --lib`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/audio-engine/src/ && git commit -m "feat(audio-engine): add HPF, 50/60Hz harmonic hum notch, and voice leveler"`

---

### Task 3: `Denoiser` Trait & DeepFilterNet Backend

**Files:**
- Modify: `crates/audio-engine/Cargo.toml` (add `deep_filter` with `tract` feature, optional `rnnoise` feature using `nnnoiseless`)
- Create: `crates/audio-engine/src/denoiser/mod.rs`
- Create: `crates/audio-engine/src/denoiser/passthrough.rs`
- Create: `crates/audio-engine/src/denoiser/deepfilter.rs`
- Create: `crates/audio-engine/src/denoiser/rnnoise.rs` (`#[cfg(feature = "rnnoise")]`)
- Create: `scripts/fetch-models.sh` (downloads `DeepFilterNet3_ll_onnx.tar.gz` and `DeepFilterNet3_onnx.tar.gz` into `models/` for offline bundling/loading)
- Modify: `crates/audio-engine/src/lib.rs` (export `denoiser`)

**Interfaces:**
- Consumes: `params::DenoiseMode`, `FRAME_SIZE`
- Produces:
  - `DenoiserError` enum (`ModelLoad(String)`, `Process(String)`, `InvalidFrameSize { expected: usize, actual: usize }`)
  - `cleanup_pct_to_atten_lim_db(cleanup_pct: f32) -> f32` (maps `0.0 → 0.0 dB` no suppression, `100.0 → 100.0 dB` full suppression, monotonic; e.g. smooth linear or slight curve so 80% ≈ `30–40 dB` or clean proportional control tuned during Task 4 WAV tests — start with linear `0.0..=50.0` dB for `0..=99%`, `100.0` dB at `100%` and document tuning knob).
  - `trait Denoiser: Send`:
    - `fn frame_size(&self) -> usize` (returns `480`)
    - `fn latency_samples(&self) -> usize` (`480` for Low-Latency, `1440–1920` for Quality)
    - `fn set_cleanup_pct(&mut self, pct: f32)`
    - `fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> Result<f32, DenoiserError>` (returns local SNR estimate or `0.0`)
    - `fn reset(&mut self)`
  - `PassThroughDenoiser` (implements `Denoiser`, zero latency, copies `input` to `output`)
  - `DeepFilterDenoiser`:
    - `from_bytes(model_tar_gz: &[u8], mode: DenoiseMode) -> Result<Self, DenoiserError>`
    - `from_path(path: &Path, mode: DenoiseMode) -> Result<Self, DenoiserError>`
    - `from_default_model(mode: DenoiseMode) -> Result<Self, DenoiserError>` (checks embedded feature or `models/` directory; returns clear error instructing to run `scripts/fetch-models.sh` if missing)
    - **Note:** Verify exact resolved `deep_filter` crate API (`DfParams::from_bytes`, `RuntimeParams::default_with_ch(1).with_atten_lim(...)`, `DfTract::new`, `set_atten_lim`, `process`) against the installed crate docs/source before writing the body. Pre-allocate `ndarray::Array2<f32>` input/output buffers inside the struct so `process_frame` never allocates.

- [ ] **Step 1: Add dependencies & inspect resolved `deep_filter` API**
  - Add `deep_filter` (`features = ["tract"]`) and `ndarray` (matching `deep_filter`'s version) and optional `nnnoiseless` behind `rnnoise` feature.
  - Check `deep_filter` version compatibility with `rustc` and verify whether `default-model` / `default-model-ll` features are mutual-exclusive; prefer loading `DeepFilterNet3_ll_onnx.tar.gz` and `DeepFilterNet3_onnx.tar.gz` from `models/` (or optional `embed-models` feature using `include_bytes!`).
  - Write `scripts/fetch-models.sh` to fetch both model tarballs from the official DeepFilterNet GitHub release into `models/`.

- [ ] **Step 2: Write failing unit tests in `denoiser/mod.rs` and `denoiser/deepfilter.rs`**
  - `cleanup_pct_mapping_is_monotonic_and_bounded`: verifies `0.0 → 0.0`, `50.0` strictly between `0.0` and `100.0`, `100.0` ≥ `50.0`, clamps `-10.0` and `150.0`.
  - `passthrough_rejects_wrong_frame_size`: returns `Err(InvalidFrameSize { expected: 480, actual: 128 })`.
  - `passthrough_copies_exact_samples`: 480-sample impulse/sine copied identically.
  - `deepfilter_ll_and_quality_reduce_white_noise` (`#[ignore]` when `models/` absent; run explicitly when present): verifies 100 frames of stationary noise have output RMS strictly lower than input RMS by ≥ 10 dB and all outputs are finite.

- [ ] **Step 3: Run tests to verify they fail**
  - Run: `cargo test -p audio-engine denoiser`
  - Expected: FAIL (modules not defined).

- [ ] **Step 4: Implement `denoiser/mod.rs`, `passthrough.rs`, `deepfilter.rs`, and feature-gated `rnnoise.rs`**
  - Zero allocations in `DeepFilterDenoiser::process_frame` (reuse pre-allocated `Array2` buffers).
  - Sanitize non-finite inputs before passing to `DfTract::process` and clamp/sanitize output.

- [ ] **Step 5: Run tests (including `--ignored` if models were fetched)**
  - Run: `cargo test -p audio-engine denoiser`
  - Expected: PASS.

- [ ] **Step 6: Commit**
  - `git add crates/audio-engine/ scripts/fetch-models.sh Cargo.toml Cargo.lock && git commit -m "feat(audio-engine): add Denoiser trait, DeepFilterNet backend, and optional RNNoise"`

---

### Task 4: `DspPipeline` & Offline `process_wav` CLI

**Files:**
- Modify: `crates/audio-engine/Cargo.toml` (add `hound` as dev/example dependency, `clap` optional or simple arg parsing for the example)
- Create: `crates/audio-engine/src/pipeline.rs`
- Create: `crates/audio-engine/examples/process_wav.rs`
- Create: `crates/audio-engine/tests/dsp_integration.rs`
- Modify: `crates/audio-engine/src/lib.rs` (export `pipeline`)

**Interfaces:**
- Consumes: `params::{DspParams, DenoiseMode}`, `filters::{HighPassFilter, HumNotchFilter}`, `leveler::VoiceLeveler`, `denoiser::Denoiser`, `FRAME_SIZE`, `INTERNAL_SAMPLE_RATE`
- Produces:
  - `PipelineFrameMeters { input_rms: f32, input_peak: f32, output_rms: f32, output_peak: f32 }`
  - `DspPipeline`:
    - `new(sample_rate: f32, denoiser: Box<dyn Denoiser>) -> Self`
    - `with_mode_denoisers(sample_rate: f32, low_latency: Box<dyn Denoiser>, quality: Option<Box<dyn Denoiser>>) -> Self` (holds both models pre-loaded when available so switching `Low-Latency` ↔ `Quality` happens with **zero allocation** on the DSP thread!)
    - `process_frame(&mut self, input: &[f32; FRAME_SIZE], output: &mut [f32; FRAME_SIZE], params: &DspParams) -> PipelineFrameMeters`
    - `reset(&mut self)`
  - Signal order (matching spec Section 6):
    1. Sanitize non-finite input samples → `0.0`.
    2. Compute input RMS/peak (pre-cleanup tap).
    3. HPF (~80 Hz) → HumNotch (when `hum_cut` ON, updated for `hum_freq`) → active Denoiser (when `cleanup_pct > 0.0`, else bypass denoiser math or pass `atten_lim = 0`) → VoiceLeveler (`voice_boost_pct`).
    4. Click-free Bypass crossfade: ramp `bypass_mix` over `FRAME_SIZE` (10 ms) between processed signal and raw sanitized input.
    5. Clamp finite output to `[-1.0, 1.0]` and compute output RMS/peak (post-limiter tap).
  - `examples/process_wav.rs`: reads any WAV (mono/stereo, int/float, any sample rate), processes via `DspPipeline` + `PassThrough` fallback flag or DeepFilterNet model, writes 48 kHz WAV, prints input/output RMS & peak dBFS summary.

- [ ] **Step 1: Write failing integration tests in `crates/audio-engine/tests/dsp_integration.rs`**
  - `pipeline_suppresses_hum_and_preserves_meters`: feed 60 Hz hum + 1 kHz speech with `PassThroughDenoiser` and `hum_cut = true`; output RMS drops appropriately when only 60 Hz is fed, input meter reflects pre-cleanup level, output meter reflects post-limiter level.
  - `pipeline_bypass_matches_raw_input_after_crossfade`: toggle `bypass: true`, run 2 frames; second frame matches sanitized raw input within `1e-5`.
  - `pipeline_bypass_toggle_has_no_step_discontinuity`: toggle `bypass` mid-sine wave between frames with very different gain; max sample-to-sample jump across boundary stays bounded (Review Focus #3).
  - `pipeline_mode_switch_is_panic_free_and_finite`: alternate `LowLatency` and `Quality` every frame for 20 frames; all outputs finite and in `[-1.0, 1.0]` (Review Focus #3).
  - `pipeline_sanitizes_nan_input_and_meters_stay_finite`: inject `NaN`/`Inf` into frame; output and meters are all finite (Review Focus #2).

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test -p audio-engine --test dsp_integration`
  - Expected: FAIL (`DspPipeline` not defined).

- [ ] **Step 3: Implement `pipeline.rs` and `examples/process_wav.rs`**
  - Pre-allocate all scratch buffers (`[f32; FRAME_SIZE]`) on `DspPipeline`.
  - Keep `bypass_mix: f32` ramping linearly from `0.0 ↔ 1.0` over one frame (`10 ms`) so toggling Bypass never clicks.
  - Support CLI flags in `process_wav`: `--input`, `--output`, `--cleanup` (0–100), `--hum-cut` (bool), `--hum-hz` (50|60), `--voice-boost` (0–100), `--mode` (ll|quality), `--bypass`, `--passthrough`.

- [ ] **Step 4: Run tests and verify `process_wav` builds**
  - Run: `cargo test -p audio-engine && cargo build -p audio-engine --example process_wav`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/audio-engine/ && git commit -m "feat(audio-engine): add DspPipeline with click-free bypass and process_wav CLI"`

---

### Task 5: Resampling, Channel Mapping & Clock-Drift Ring Buffer

**Files:**
- Modify: `crates/audio-engine/Cargo.toml` (add `rubato`, `ringbuf`)
- Create: `crates/audio-engine/src/resample.rs`
- Create: `crates/audio-engine/src/ring.rs`
- Modify: `crates/audio-engine/src/lib.rs` (export `resample` and `ring`)

**Interfaces:**
- Consumes: `INTERNAL_SAMPLE_RATE`, `FRAME_SIZE`
- Produces:
  - `downmix_to_mono(interleaved: &[f32], channels: usize, out: &mut Vec<f32>)` (no-alloc when `out` has capacity; handles `channels == 0` gracefully as no-op)
  - `upmix_mono_to_stereo(mono: &[f32], out_interleaved: &mut [f32])` (duplicates mono sample to L+R)
  - `StreamingResampler`:
    - `new(from_rate: u32, to_rate: u32) -> Result<Self, ResampleError>` (identity fast-path when `from_rate == to_rate`)
    - `process_into(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<(), ResampleError>` (pre-allocated internal buffers, supports 44.1 / 48 / 88.2 / 96 kHz; uses `rubato` linear/sinc resampler)
  - `DriftStats { dropped_samples: u64, inserted_samples: u64, underruns: u64, overruns: u64 }`
  - `SpscBridge` (wrapper around `ringbuf::HeapRb<f32>` with `producer`/`consumer` split and atomic `DriftStats` counters):
    - `new(capacity_samples: usize) -> (SpscProducer, SpscConsumer, Arc<AtomicDriftStats>)`
    - `SpscProducer::push_lossy(&mut self, samples: &[f32]) -> usize` (never blocks; records overruns when full)
    - `SpscConsumer::pop_with_drift(&mut self, out: &mut [f32], target_fill: usize, max_fill: usize) -> usize` (when fill > `max_fill`, drops excess samples gently at end of burst / low-energy point so latency never creeps upward; on underrun fills remainder with `0.0` fading smoothly from last sample)

- [ ] **Step 1: Write failing unit tests in `resample.rs` and `ring.rs`**
  - `downmix_stereo_and_multichannel_averages_correctly`
  - `upmix_mono_duplicates_to_left_and_right`
  - `resample_44k1_to_48k_and_96k_to_48k_preserves_frequency_and_duration`: 1 kHz tone for 0.5 s at 44.1 kHz and 96 kHz resampled to 48 kHz yields ~24,000 samples (±2% window) with dominant zero-crossing frequency within ±15 Hz of 1 kHz (Review Focus #5).
  - `resample_48k_identity_is_exact`
  - `ring_handles_simulated_clock_drift_without_unbounded_latency`: push 481 samples/iter and pop 480 samples/iter (+2083 ppm fast clock) for 2,000 iterations; ring buffer fill stays ≤ `max_fill` and `dropped_samples > 0` (no runaway latency).
  - `ring_handles_slow_clock_underrun_cleanly`: push 479 samples/iter and pop 480 samples/iter; output buffer contains finite values and `underruns` counter increments accurately without panicking.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test -p audio-engine resample ring`
  - Expected: FAIL.

- [ ] **Step 3: Implement `resample.rs` and `ring.rs`**
  - Target ring buffer capacity in `AudioSession`: e.g., `16 * FRAME_SIZE` (`160 ms` max cap), `target_fill = 3 * FRAME_SIZE` (`30 ms`), `max_fill = 6 * FRAME_SIZE` (`60 ms`).
  - Verify `ringbuf` API version matches latest installed crate (`HeapRb`, `traits::{Producer, Consumer, Split, Observer}`).
  - Verify `rubato` API version matches latest installed crate (`SincFixedIn` / `FftFixedInOut` / `Async`).

- [ ] **Step 4: Run tests to verify they pass**
  - Run: `cargo test -p audio-engine resample ring`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/audio-engine/ && git commit -m "feat(audio-engine): add resampling, mono/stereo mapping, and drift-bounded SPSC ring"`

---

### Task 6: Audio Device Discovery & Live `AudioSession`

**Files:**
- Modify: `crates/audio-engine/Cargo.toml` (add `cpal`)
- Create: `crates/audio-engine/src/devices.rs`
- Create: `crates/audio-engine/src/session.rs`
- Modify: `crates/audio-engine/src/lib.rs` (export `devices` and `session`)

**Interfaces:**
- Consumes: `branding::VIRTUAL_MIC_NAME`, `params::{SharedParams, SharedMeters}`, `pipeline::DspPipeline`, `resample::{downmix_to_mono, upmix_mono_to_stereo, StreamingResampler}`, `ring::{SpscBridge, ...}`, `INTERNAL_SAMPLE_RATE`, `FRAME_SIZE`
- Produces:
  - `AudioDeviceInfo { id: String, name: String, is_default: bool, sample_rate: u32, channels: u16 }` (`Clone, Debug, PartialEq, Eq`)
  - `enumerate_input_devices() -> Vec<AudioDeviceInfo>`
  - `enumerate_output_devices() -> Vec<AudioDeviceInfo>`
  - `find_virtual_mic(outputs: &[AudioDeviceInfo]) -> Option<&AudioDeviceInfo>` (matches `branding::VIRTUAL_MIC_NAME`)
  - `SessionState::{Stopped, Running, Error(String)}` (`Clone, Debug, PartialEq, Eq`)
  - `SessionConfig { input_device_id: String, output_device_id: String, monitor_device_id: Option<String>, params: Arc<SharedParams>, meters: Arc<SharedMeters> }`
  - `AudioSession`:
    - `start(config: SessionConfig, pipeline: DspPipeline) -> Result<Self, SessionError>`
    - `state(&self) -> SessionState` (lock-free atomic tag + error message read behind non-RT mutex only queried by UI)
    - `set_monitor_device(&mut self, device_id: Option<String>) -> Result<(), SessionError>` (never persists ON; defaults OFF on `start` if `monitor_device_id` is `None`)
    - `stop(self)` (signals DSP worker thread to exit cleanly, drops `cpal` streams, joins worker thread)
  - Real-time guarantee: `cpal` input, output, and monitor callbacks contain **zero** `Mutex::lock`, **zero** heap allocations, **zero** logging, **zero** blocking calls. All `cpal` error callbacks only store an `AtomicBool` error flag and push a pre-formatted/static error code (actual string formatting happens on the UI/control side). Resampling runs on the **DSP worker thread** (not inside the RT callback) so callbacks only do downmix/push or pop/upmix!

- [ ] **Step 1: Write failing unit tests in `devices.rs` and `session.rs`**
  - `find_virtual_mic_matches_exact_branding_name`: returns `Some` for `"NoiceCanceller Mic"`, `None` for `"MacBook Pro Speakers"` or `"BlackHole 2ch"`.
  - `session_error_state_on_missing_device`: calling `AudioSession::start` with `"nonexistent-device-id"` returns `Err(SessionError::DeviceNotFound(_))` cleanly without panicking (Review Focus #5).
  - `session_monitor_defaults_off_and_rejects_same_as_virtual_mic`: verifies starting with `monitor_device_id: None` creates no monitor stream; setting monitor device to the same ID as the active virtual output mic is ignored/rejected safely to prevent feedback loops.
  - `enumerate_devices_does_not_panic` (smoke test on host).

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test -p audio-engine devices session`
  - Expected: FAIL.

- [ ] **Step 3: Implement `devices.rs` and `session.rs`**
  - Run input stream → `in_rb` (at input device sample rate) → DSP worker thread (resample to 48 kHz → `DspPipeline::process_frame` → update `SharedMeters` → resample to output device rate → `out_rb`, and if monitor enabled, resample to monitor rate → `mon_rb`) → output / monitor streams.
  - Handle `cpal` sample formats `f32`, `i16`, `i32`, `u16` converting cleanly into `f32` in `[-1.0, 1.0]` inside the callback without allocating.
  - Use a small `std::thread::sleep(Duration::from_millis(2))` or bounded spin/wait on the DSP worker thread when fewer than `FRAME_SIZE` samples are available, exiting cleanly when `stop_flag` is set.
  - On stream error callback (e.g., USB hot-unplug), set `error_flag: AtomicBool` so the worker thread exits cleanly and `state()` returns `SessionState::Error("Audio device disconnected")`.

- [ ] **Step 4: Run tests to verify they pass**
  - Run: `cargo test -p audio-engine`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/audio-engine/ && git commit -m "feat(audio-engine): add device discovery and real-time lock-free AudioSession"`

---

### Task 7: Renamed GPLv3 BlackHole Virtual Mic Driver (`driver-macos/`)

**Files:**
- Create: `driver-macos/` (vendored/forked from ExistentialAudio/BlackHole under GPLv3, preserving `LICENSE` and upstream copyright notices)
- Create: `driver-macos/config.env`
- Create: `driver-macos/install.sh` (`chmod +x`)
- Create: `driver-macos/uninstall.sh` (`chmod +x`)
- Create: `driver-macos/README.md` (notes GPLv3 license, upstream attribution, local ad-hoc signing, `sudo` requirement)

**Interfaces:**
- Consumes: constants matching `crates/audio-engine/src/branding.rs`:
  - `DRIVER_NAME="NoiceCancellerMic"`
  - `DEVICE_NAME="NoiceCanceller Mic"`
  - `PLUGIN_BUNDLE_ID="com.noicecanceller.mic"`
  - `DEVICE_UID="com.noicecanceller.mic.2ch"`
  - `MANUFACTURER_NAME="NoiceCanceller Project"`
  - `NUM_CHANNELS=2`
  - `SAMPLE_RATES="44100,48000,88200,96000"`
- Produces:
  - `/Library/Audio/Plug-Ins/HAL/NoiceCancellerMic.driver` (ad-hoc signed with `codesign -s - --force --deep`)
  - Device visible to CoreAudio / `cpal` / Sound Settings / Zoom / Discord / OBS as `NoiceCanceller Mic` (2ch input + 2ch output loopback).

- [ ] **Step 1: Fetch BlackHole source into `driver-macos/` and strip all BlackHole trademarks**
  - Preserve upstream `LICENSE` (GPLv3) and copyright lines in source headers per GPLv3 requirements.
  - Rename Xcode project/target, `.c` source files, `Info.plist`, bundle IDs, icons (remove BlackHole logo/icon asset), strings, and comments so **zero** BlackHole brand names, logos, or Existential Audio trademark/product identifiers remain in runtime metadata or filenames.
  - Source driver build constants from `driver-macos/config.env` (using `GCC_PREPROCESSOR_DEFINITIONS` for `kDriver_Name`, `kDevice_Name`, `kPlugIn_BundleID`, `kManufacturer_Name`, `kNumber_Of_Channels=2`, `kSampleRates`, `kDevice_IsHidden=false`, `kDevice_HasInput=true`, `kDevice_HasOutput=true`).

- [ ] **Step 2: Write `driver-macos/install.sh` and `driver-macos/uninstall.sh`**
  - `install.sh`: sources `config.env`, detects host arch (`uname -m`: `arm64` or `x86_64`), builds Release with `xcodebuild` (setting `CODE_SIGN_IDENTITY=""` / `CODE_SIGNING_REQUIRED=NO`), ad-hoc signs with `codesign --force --deep --sign -`, verifies signature with `codesign --verify --deep --strict`, installs to `/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver` via `sudo`, and runs `sudo killall -9 coreaudiod`.
  - `uninstall.sh`: removes `/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver` via `sudo` and restarts `coreaudiod`.

- [ ] **Step 3: Run trademark audit & build verification**
  - Run: `rg -i 'blackhole|existential' driver-macos/ --glob '!LICENSE' --glob '!README.md'`
    Expected: zero hits in runtime strings, plists, icons, filenames, and build configs (only minimal factual GPLv3 copyright/attribution comments allowed if legally required by upstream file headers).
  - Run: `bash -n driver-macos/install.sh && bash -n driver-macos/uninstall.sh`
    Expected: syntax OK.
  - Build without installing first (or run `install.sh` with user permission when ready for sudo): verify `.driver` bundle builds cleanly and `codesign --verify` succeeds.

- [ ] **Step 4: Verify live installation (requires user `sudo` confirmation)**
  - Run: `sudo ./driver-macos/install.sh` (or have user run it)
  - Verify `system_profiler SPAudioDataType | grep -A 5 "NoiceCanceller Mic"` shows 2ch input & output supporting 48 kHz.
  - Verify `NoiceCanceller Mic` appears in macOS Sound Settings and `audio-engine`'s `enumerate_output_devices()`.

- [ ] **Step 5: Commit**
  - `git add driver-macos/ && git commit -m "feat(driver-macos): add renamed GPLv3 NoiceCanceller Mic HAL driver and install scripts"`

---

### Task 8: Per-Microphone Profiles & App Controller (`crates/app`)

**Files:**
- Modify: `crates/app/Cargo.toml` (add `audio-engine` path dep, `serde`, `serde_json`, `directories`, `tempfile` dev-dep)
- Create: `crates/app/src/profiles.rs`
- Create: `crates/app/src/controller.rs`
- Modify: `crates/app/src/main.rs` (declare modules)

**Interfaces:**
- Consumes: `audio_engine::{branding, devices, params::{DspParams, DenoiseMode, HumFrequency, SharedMeters, SharedParams}, session::{AudioSession, SessionConfig, SessionState}}`
- Produces:
  - `MicProfile`: `{ display_name: String, cleanup_pct: f32, hum_cut: bool, hum_freq: HumFrequency, voice_boost_pct: f32, mode: DenoiseMode }` (explicitly **no** `monitor` field so Monitor can never be persisted!)
  - `MicProfile::to_dsp_params(&self, bypass: bool) -> DspParams`
  - `MicProfile::from_dsp_params(display_name: String, p: &DspParams) -> Self`
  - `ProfileStore`:
    - `default_path() -> PathBuf` (`~/Library/Application Support/NoiceCanceller/profiles.json` on macOS via `directories::BaseDirs` + `branding::CONFIG_DIR_NAME`)
    - `load(path: &Path) -> Self` (returns empty/default store on missing, empty, truncated, or corrupt JSON — never panics)
    - `save(&self, path: &Path) -> io::Result<()>` (creates parent dirs; atomic write via sibling temp file + rename)
    - `get_or_default(&mut self, device_id: &str, display_name: &str) -> &MicProfile` (falls back to matching by `display_name` if UID changed, migrating key cleanly)
    - `upsert(&mut self, device_id: &str, profile: MicProfile)`
  - `AppStatus::{Active, Bypassed, DriverMissing, Error(String)}`
  - `AppController`:
    - `new(profile_path: PathBuf) -> Self` (loads profiles, enumerates devices, selects default input, restores its profile, auto-selects `NoiceCanceller Mic` output if present or marks `DriverMissing`, ensures `monitor_enabled = false`)
    - `refresh_devices(&mut self)`
    - `select_input(&mut self, device_id: String)` (restores saved profile for that mic, applies to `SharedParams`, restarts session if active)
    - `select_output(&mut self, device_id: String)`
    - `set_bypass(&mut self, bypass: bool)`
    - `update_profile_params(&mut self, cleanup_pct: f32, hum_cut: bool, hum_freq: HumFrequency, voice_boost_pct: f32, mode: DenoiseMode)` (updates `SharedParams` immediately without pausing audio; marks dirty for debounced disk save)
    - `set_monitor(&mut self, enabled: bool, device_id: Option<String>) -> Result<(), String>`
    - `tick(&mut self)` (flushes debounced profile saves, polls `AudioSession::state()` for hot-unplug errors, updates meter snapshot)
    - `status(&self) -> AppStatus`

- [ ] **Step 1: Write failing unit tests in `profiles.rs` and `controller.rs`**
  - `profile_store_round_trip_and_auto_switch`: save distinct Studio Mic (`hum_cut: true`, `voice_boost_pct: 15.0`) and MacBook Mic (`cleanup_pct: 75.0`, `voice_boost_pct: 65.0`) profiles; reload from disk; verify each restores its exact settings.
  - `profile_store_handles_corrupt_empty_and_missing_json`: missing file, `""`, `"{not valid"`, and `"null"` all load cleanly as default store and subsequent `save` succeeds (Review Focus #1).
  - `profile_json_never_contains_monitor_field`: serialize `MicProfile` to JSON and assert key `"monitor"` does not appear.
  - `profile_store_name_fallback_when_uid_changes`: saved under `"uid-old"` with display name `"Studio Mic"`, queried with `"uid-new"` + `"Studio Mic"` returns saved profile.
  - `controller_defaults_monitor_off_and_flags_missing_driver`: given fake output list without `NoiceCanceller Mic`, `status()` returns `AppStatus::DriverMissing` and `monitor_enabled == false`.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test -p app`
  - Expected: FAIL.

- [ ] **Step 3: Implement `profiles.rs` and `controller.rs`**
  - Keep `AppController` testable without real hardware by injecting device lists / session factory trait (`SessionFactory`) or keeping pure state transitions separated from `cpal`.
  - Debounce disk writes (~500 ms after last slider change) so dragging a slider never thrashes disk I/O.

- [ ] **Step 4: Run tests to verify they pass**
  - Run: `cargo test -p app`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/app/ && git commit -m "feat(app): add per-mic JSON ProfileStore and AppController"`

---

### Task 9: Menu-Bar Tray Icon, `eframe`/`egui` Popover UI & End-to-End Verification

**Files:**
- Modify: `crates/app/Cargo.toml` (add `eframe`, `egui`, `tray-icon`)
- Create: `crates/app/src/tray.rs`
- Create: `crates/app/src/ui.rs`
- Modify: `crates/app/src/main.rs` (wire `eframe`, `tray-icon`, window show/hide, graceful shutdown)
- Create: `scripts/bundle-macos.sh` (creates `NoiceCanceller.app` with `Info.plist` containing `NSMicrophoneUsageDescription`, `LSUIElement = true` for menu-bar-only app, centralized bundle ID, and ad-hoc `codesign -s -`)

**Interfaces:**
- Consumes: `controller::{AppController, AppStatus}`, `audio_engine::{branding, params::{DenoiseMode, HumFrequency, MeterSnapshot}}`
- Produces:
  - `TrayHandle` (`new(status: AppStatus) -> Result<Self, String>`, `update_status(&mut self, status: AppStatus)`, `poll_events(&self) -> Vec<TrayEvent>`) with `TrayEvent::{ToggleWindow, ToggleBypass, Quit}`
  - `render_popover(ui: &mut egui::Ui, controller: &mut AppController)` matching spec Section 7:
    - Top bar: status dot (`● Active` / `● Bypassed` / `● Error` / `● Driver Missing`), `[Bypass]` toggle button, `Profile: Auto` label
    - `Input:` dropdown, `Output:` dropdown (with inline prompt to run `./driver-macos/install.sh` when `DriverMissing`)
    - `Input level:` and `Output level:` horizontal bars (dB-scaled from `MeterSnapshot`)
    - `Noise Cleanup` slider (`0–100%`)
    - `Hum Cut (60Hz)` checkbox + compact `60 Hz / 50 Hz` toggle
    - `Voice Boost` slider (`0–100%`)
    - `Mode:` radio toggle (`Low-Latency` / `Quality`)
    - `Monitor (headphones only)` toggle — defaults OFF; when toggled ON shows a clear amber warning `"Use headphones to prevent speaker feedback loops."` and a playback device selector (excluding the active virtual mic output)
  - `NoiceCanceller.app` bundle built by `scripts/bundle-macos.sh`

- [ ] **Step 1: Implement `tray.rs`, `ui.rs`, `main.rs`, and `scripts/bundle-macos.sh`**
  - Generate crisp 22×22 RGBA template/status tray icons procedurally (filled circle / waveform glyph tinted green for Active, amber for Bypassed, red for Error/DriverMissing) so zero external image assets are required.
  - Keep window compact (~340×380 px), non-resizable, always-on-top when shown, closing hides to tray instead of quitting unless `Quit` is selected from tray menu.
  - On macOS, set `LSUIElement = true` and `NSMicrophoneUsageDescription = "NoiceCanceller captures audio from your selected microphone to suppress background noise in real time."` in `Info.plist`.
  - Ensure `tray-icon` initializes on the main thread (macOS AppKit requirement) alongside `eframe`.

- [ ] **Step 2: Write unit tests for UI state/formatting helpers in `ui.rs`**
  - `meter_db_to_bar_fraction_clamps_range`: `-60 dBFS → 0.0`, `0 dBFS → 1.0`, `-30 dBFS → 0.5`, `NaN → 0.0`.
  - `status_label_and_color_mapping`: verifies `Active`, `Bypassed`, `DriverMissing`, and `Error` each map to distinct label copy.

- [ ] **Step 3: Build, lint, and run full test suite**
  - Run: `cargo test --workspace`
  - Run: `cargo clippy --workspace --all-targets -- -D warnings`
  - Run: `cargo build --release -p app`
  - Expected: All PASS with zero warnings.

- [ ] **Step 4: Run macOS bundle script & end-to-end verification checklist**
  - Run: `./scripts/bundle-macos.sh && codesign --verify --deep --strict dist/NoiceCanceller.app`
  - Verify against real hardware with the user:
    1. Record short raw clips from the Studio Mic and MacBook Mic; process both with `cargo run --release -p audio-engine --example process_wav` and tune `HumNotchFilter` / `cleanup_pct_to_atten_lim_db` / `VoiceLeveler` curves if needed.
    2. Install `NoiceCanceller Mic` via `driver-macos/install.sh` and confirm it appears in Sound Settings, Zoom/Discord/OBS.
    3. Launch `NoiceCanceller.app`, grant macOS microphone permission, confirm `Monitor` starts OFF and enabling it displays the headphone warning.
    4. Switch between Studio Mic and MacBook Mic and confirm each restores its saved profile automatically.
    5. Test `Bypass` A/B toggle (no clicks), `Low-Latency` vs `Quality` switch, USB hot-unplug error state, and a sustained 10–15 min audio session with zero dropouts or growing latency.

- [ ] **Step 5: Commit**
  - `git add crates/app/ scripts/bundle-macos.sh && git commit -m "feat(app): add tray icon, egui popover UI, and macOS bundle script"`

---

## Self-Review Check

- **Spec coverage:**
  - Goals (any macOS mic, buzz/hum + neural suppression, leveler/compressor/limiter, low latency, `NoiceCanceller Mic` virtual mic, per-mic profiles, all UI controls, ad-hoc signing, cross-platform engine/UI) → Tasks 1–9.
  - Non-goals respected (no Windows driver, no notarization/`.dmg`, no AU/VST3, no custom training, no AEC).
  - Anti-goals respected (real-time safety, Monitor OFF-by-default + warning, BlackHole trademarks stripped, single Rust toolchain).
  - Section 6 signal chain order & meter taps → Task 4.
  - Section 7 UI layout → Task 9.
  - Section 8 build sequence → Tasks 1–4 (offline DSP proof), 5–6 (live routing), 7 (`driver-macos/`), 8–9 (UI & profiles & E2E verification).
- **Review Focus coverage:** All 5 failure modes have dedicated test assertions pinned in Tasks 2, 4, 5, 6, and 8.
- **Type consistency:** `branding::*`, `params::{DspParams, SharedParams, SharedMeters, DenoiseMode, HumFrequency}`, `Denoiser`, `DspPipeline`, `StreamingResampler`, `AudioSession`, `ProfileStore`, `AppController`, `AppStatus` match consistently across every task's `Interfaces` block.
- **Toolchain caveat captured:** Current `rustc 1.73.0` → Task 1 upgrades via `rustup update stable` before pulling crates.
