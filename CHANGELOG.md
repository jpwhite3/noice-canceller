# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-18

Initial open-source macOS release of **NoiceCanceller**.

### Added
- **Pure-Rust 48 kHz DSP engine (`crates/audio-engine`):**
  - 80 Hz high-pass filter and toggleable 50/60 Hz harmonic hum notch filters (`f64` DF2T biquad precision).
  - Neural noise suppression via DeepFilterNet3 (`Low-Latency` ~10 ms and `Quality` ~30 ms modes) running locally via `deep-filter-rt` / `tract`, with an optional `rnnoise` feature fallback.
  - Noise-floor-guarded voice leveler (compressor + makeup gain + `-1.0 dBFS` soft limiter) that lifts quiet speech without boosting silence.
  - Click-free Bypass crossfade, pre/post RMS + peak metering, and offline `process_wav` CLI for tuning against real microphone recordings.
  - Arbitrary sample-rate conversion (`rubato`), mono-to-dual-mono upmix, and drift-bounded lock-free SPSC ring buffers (`ringbuf`).
  - Live `cpal` audio session with zero-lock, zero-allocation, zero-logging OS audio callbacks and isolated monitor headphone disconnect handling.
- **Custom virtual microphone driver (`driver-macos/`):**
  - GPLv3 CoreAudio HAL loopback driver (`NoiceCanceller Mic`, 2ch, 44.1 / 48 / 88.2 / 96 kHz), stripped of all upstream trademarks while preserving GPLv3 license and copyright notices.
  - Fixes two upstream UID translation / resource-bundle property size bugs (`TranslateUIDToBox`, `TranslateUIDToDevice`, `kAudioPlugInPropertyResourceBundle`).
- **Menu-bar app (`crates/app`):**
  - Compact `eframe`/`egui` popover with Active/Bypass status, Input/Output pickers, live dB level meters, Noise Cleanup slider, Hum Cut toggle (60 Hz / 50 Hz), Voice Boost slider, Low-Latency / Quality mode toggle, and headphone-only Monitor toggle with feedback warning.
  - Follows the macOS default input device automatically until you pin a specific microphone.
  - Per-microphone JSON profiles with automatic UID-to-name fallback and atomic writes (`Monitor` is never persisted as ON).
  - Global **`⌃⌥B`** (`Ctrl+Option+B`) keyboard shortcut to toggle bypass system-wide, plus context-menu toggle.
  - Multi-display-aware right-click context menu positioned at the cursor on the clicked display.
  - Build number and git SHA displayed in the popover footer and `Info.plist`.
  - Standalone `NoiceCanceller.app` bundling both DeepFilterNet3 ONNX model archives.
- **Installer & open-source packaging:**
  - `scripts/build-pkg.sh` builds a single macOS `.pkg` installer for `/Applications/NoiceCanceller.app` and `/Library/Audio/Plug-Ins/HAL/NoiceCancellerMic.driver`.
  - `scripts/uninstall-macos.sh` cleanly removes app, driver, receipts, and (optionally) saved profiles.
  - SHA-256 verification in `scripts/fetch-models.sh`.
