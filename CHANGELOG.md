# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-19

Native **macOS 26/27 SwiftUI Liquid Glass** experience (`feat/native-swiftui-control-center`).

### Added
- **Panic-safe Rust C-ABI bridge (`crates/engine-ffi`):**
  - Exports `libnoice_engine.a` + `noice_engine.h` + `module.modulemap` so Swift links directly against the unchanged lock-free `audio-engine` (`DeepFilterNet3` + `RNNoise`).
  - Built with `MACOSX_DEPLOYMENT_TARGET=15.0` for clean cross-SDK linking.
- **Native SwiftUI shell (`macos/NoiceCancellerApp`):**
  - Native `NSStatusItem` + auto-sizing `NSPopover` with Liquid Glass legibility scrim, pinned header/footer (no trapped scrollbars), and multi-display right-click `NSMenu` (`Quit ⌘Q`).
  - **Live voice-reactive Retina menu-bar waveform:** 5 green bars (Full Quality), 3 compact blue bars (Low Power), orange slashed waveform (Bypassed), red `!` badge (Error / Driver Missing), honoring Reduce Motion.
  - **Centerpiece dual-layer waveform:** Raw room noise behind cleaned voice, stable `−XX dB` readout, and **press-and-hold Raw A/B** preview (keeps animating live in orange via `RunLoop.Mode.common`).
  - **Presets & progressive disclosure:** `Natural · Balanced · Studio` (honestly deselected with `Custom` badge when sliders diverge), collapsible `Fine Tune` sliders, `Preview 3s` headphone test, and `Settings` view.
  - **Zero-poll native OS observers:** CoreAudio device & default-input push listeners, active-call detection (`kAudioDevicePropertyDeviceIsRunningSomewhere`), `IOPowerSources` + `NSProcessInfo.isLowPowerModeEnabled`, Carbon `⌃⌥B` tap-to-toggle / hold-for-A/B hotkey, and `SMAppService.mainApp` Login Item.
  - **Dynamic Island HUD notices:** Bypass, Raw A/B, Low Power / Full Quality transitions, active call start, and mic hot-swap notices.
- **Control Center widgets & App Intents (`macos/NoiceCancellerControls`):**
  - `WidgetKit` `ControlWidget` toggles for **Noise Cleanup** and **Low Power Audio** (`waveform.low` SF Symbol), synced via App Group (`group.com.noicecanceller.shared`) and Darwin notifications.
  - Shortcuts, Siri, Spotlight (`AppShortcutsProvider`), and macOS **Focus Filter** (`NoiceCancellerFocusFilter`).
  - Full Xcode project (`macos/NoiceCanceller.xcodeproj`) embedding `NoiceCancellerControls.appex` and `Metadata.appintents`.
- **Unified native packaging:**
  - `scripts/build-native-pkg.sh` builds `dist/NoiceCanceller-0.2.0-arm64.pkg` (with optional `APP_SIGN_IDENTITY` / `PKG_SIGN_IDENTITY` for Developer ID signing & notarization).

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
