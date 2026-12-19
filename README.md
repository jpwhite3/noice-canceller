<p align="center">
  <img src="assets/social-preview.png" alt="NoiceCanceller — Low-latency AI noise cancellation for macOS" width="100%">
</p>

<h1 align="center">NoiceCanceller</h1>

<p align="center">
  <strong>Open-source, low-latency AI noise cancellation for macOS — 100% local, zero cloud.</strong><br>
  Clean up studio mic hum, background noise, and quiet laptop voices for Zoom, Discord, Meet, and OBS.
</p>

<p align="center">
  <img alt="Platform: macOS" src="https://img.shields.io/badge/platform-macOS-0F172A?logo=apple">
  <img alt="License: GPLv3" src="https://img.shields.io/badge/license-GPLv3-22C55E">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-0F172A?logo=rust">
  <img alt="Model: DeepFilterNet3" src="https://img.shields.io/badge/model-DeepFilterNet3-14B8A6">
</p>

---

## Why NoiceCanceller?

Most free noise gates only mute between words, leaving buzz and fans audible *underneath* your voice. Paid noise suppressors often require a subscription, cloud processing, or heavy Electron apps.

**NoiceCanceller** runs **DeepFilterNet3** locally in pure Rust with a surgical hum filter and voice leveler, routing clean audio to a dedicated virtual microphone (**`NoiceCanceller Mic`**) visible to every call and streaming app on your Mac.

- **Studio microphones:** Cuts 50/60 Hz mains buzz and harmonics underneath speech without hollowing out your voice.
- **Laptop microphones:** Suppresses everyday room noise while gently boosting and leveling quiet, distant voices without amplifying silence.

---

## Features

- **Low-latency neural noise suppression** — DeepFilterNet3 (`Low-Latency` ~10 ms default, `Quality` ~30 ms) + automatic **RNNoise Low Power Mode** on battery / macOS Low Power Mode
- **Native macOS 27 SwiftUI shell (`v0.2.0`)** — Liquid Glass `NSPopover`, live voice-reactive Retina menu-bar waveform (`waveform.low` blue Low Power indicator), zero-poll CoreAudio/power/active-call listeners, Shortcuts/Siri/Focus Filters, and embedded **Control Center `WidgetKit` extension**
- **High-pass & 50/60 Hz harmonic hum notch** — `f64`-precision biquad filters for rumble and electrical buzz
- **Voice Leveler** — noise-floor-guarded compressor, makeup gain, and `-1.0 dBFS` soft limiter
- **Custom virtual microphone (`NoiceCanceller Mic`)** — 2-channel CoreAudio HAL loopback driver supporting 44.1 / 48 / 88.2 / 96 kHz
- **Automatic default-input tracking** — follows your macOS default microphone automatically, or pin any specific mic in the dropdown
- **Per-microphone profiles** — automatically saves and restores DSP settings per mic (with UID-to-name fallback)
- **Tap or Hold `⌃⌥B`** — tap to toggle bypass globally; **hold** (or press-and-hold the waveform) for live orange Raw A/B preview
- **Headphone-safe Monitor & `Preview 3s`** — always starts OFF on launch with a feedback warning so you never trigger speaker loops
- **Zero Electron / zero cloud** — pure Rust DSP engine (`audio-engine` + `engine-ffi`) with offline bundled models

---

## Install (macOS)

### Option 1: `.pkg` Installer (Recommended)

1. Download `NoiceCanceller-0.2.0-<arch>.pkg` from GitHub Releases (or build it yourself with `./scripts/build-native-pkg.sh`).
2. Because local/preview builds are **ad-hoc signed** (no paid Apple Developer ID notarization yet), right-click the `.pkg` → **Open** (or allow it in **System Settings → Privacy & Security**).
3. The installer places:
   - `NoiceCanceller.app` in `/Applications` (with bundled models, `Metadata.appintents`, and `NoiceCancellerControls.appex`)
   - `NoiceCancellerMic.driver` in `/Library/Audio/Plug-Ins/HAL/` (and briefly restarts `coreaudiod` so it appears immediately)
4. Launch **NoiceCanceller** from `/Applications`, grant microphone access, and pick **`NoiceCanceller Mic`** as your microphone in Zoom, Discord, Google Meet, or OBS.

> **Control Center widgets:** To register the embedded `WidgetKit` extension locally, open `macos/NoiceCanceller.xcodeproj` in Xcode, pick your **Personal Team** (or Developer ID) under **Signing & Capabilities** for both `NoiceCancellerApp` and `NoiceCancellerControls`, enable **App Groups → `group.com.noicecanceller.shared`**, and run once.

### Uninstall

```bash
./scripts/uninstall-macos.sh
# Or also remove saved per-microphone profiles:
./scripts/uninstall-macos.sh --remove-profiles
```

---

## Controls & Shortcuts

| Control | Behavior |
|---|---|
| **Menu-bar left-click** | Show / hide the popover control panel |
| **Menu-bar right-click** | Open context menu (opens on whichever display you clicked) |
| **`⌃⌥B` (`Ctrl+Option+B`)** | Global shortcut to toggle Bypass on/off from any app |
| **Input** | Defaults to `System Default (<active mic>)`, or pin a specific microphone |
| **Noise Cleanup (0–100%)** | Controls DeepFilterNet3 attenuation limit |
| **Hum Cut (60 Hz / 50 Hz)** | Toggles surgical notch filters at fundamental + 2nd & 3rd harmonics |
| **Voice Boost (0–100%)** | Drives gentle compression + makeup gain + `-1.0 dBFS` soft limiter |
| **Mode** | `Low-Latency` (~10 ms, default) or `Quality` (~30 ms) per microphone profile |
| **Monitor (headphones only)** | Live A/B listening; always starts OFF on launch |

---

## Audio Signal Chain

```text
Mic Input (any OS device, any sample rate / channels)
  → Mono Downmix & Resample to 48 kHz
  → High-Pass Filter (80 Hz rumble cut)
  → Hum Cut Notch Filter (optional 50 / 60 Hz + 2nd & 3rd harmonics)
  → DeepFilterNet3 (10 ms / 480-sample frames, Low-Latency or Quality)
  → Voice Leveler (noise-floor guard + compressor + makeup gain + soft limiter)
  → Click-Free Bypass Crossfade
  → Output Ring Buffer (drift-bounded SPSC) → Resample → Dual-Mono L+R → NoiceCanceller Mic
                                                                        ↘ (if Monitor ON) → Headphones
```

All OS audio callbacks are lock-free, allocation-free, and log-free.

---

## Build from Source

### Prerequisites
- macOS 13+ (Apple Silicon `arm64` verified; `x86_64` supported by scripts)
- Rust stable toolchain (1.95+ recommended; built and verified on `rustc 1.100.1`)
- Xcode Command Line Tools (`xcodebuild`, `codesign`, `pkgbuild`, `productbuild`, `iconutil`)

### Steps

```bash
# 1. Fetch DeepFilterNet3 ONNX models (SHA-256 verified)
./scripts/fetch-models.sh

# 2. Run tests, lints, and formatting checks
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check

# 3. Build native macOS app bundle (dist/NoiceCancellerNative.app)
./scripts/bundle-macos-native.sh

# 4. Build full native macOS installer (dist/NoiceCanceller-0.2.0-arm64.pkg)
./scripts/build-native-pkg.sh
# (Optional signing for release: APP_SIGN_IDENTITY="Developer ID Application: ..." PKG_SIGN_IDENTITY="Developer ID Installer: ..." ./scripts/build-native-pkg.sh)

# Legacy cross-platform egui app & installer remain available:
# ./scripts/bundle-macos.sh
# ./scripts/build-pkg.sh
```

### Offline WAV Tuning CLI

Process raw recordings before/after to tune hum cut, cleanup strength, and voice boost:

```bash
cargo run --release -p audio-engine --example process_wav -- \
  --input raw.wav \
  --output cleaned.wav \
  --cleanup 80 \
  --hum-cut true \
  --hum-hz 60 \
  --voice-boost 30
```

---

## Project Structure

```text
noice-canceller/
├── crates/
│   ├── audio-engine/    # Cross-platform pure-Rust DSP pipeline, resampling, cpal I/O
│   ├── engine-ffi/      # Panic-safe C-ABI staticlib (`libnoice_engine.a`) + header
│   └── app/             # Cross-platform eframe/egui menu-bar app, tray, hotkey, profiles
├── macos/
│   ├── NoiceCanceller.xcodeproj/       # Xcode project (host app + ControlWidget .appex)
│   ├── Package.swift                   # SwiftPM manifest for quick CLI builds
│   └── Sources/
│       ├── NoiceCancellerApp/          # Native SwiftUI Liquid Glass shell, observers, AppIntents
│       └── NoiceCancellerControls/     # WidgetKit Control Center toggle tiles
├── driver-macos/        # Renamed GPLv3 BlackHole CoreAudio HAL loopback driver
├── scripts/             # fetch-models.sh, build-native-pkg.sh, bundle-macos-native.sh, build-pkg.sh, uninstall-macos.sh
├── assets/              # App icon (.icns / .png) and GitHub social preview banner
└── docs/                # Design specs, implementation plans, and marketing launch copy
```

*Note: `NoiceCanceller` is currently a working name centralized in `crates/audio-engine/src/branding.rs` and `driver-macos/config.env` so renaming is a one-place update.*

---

## Roadmap

- Windows virtual audio driver & packaging (DSP engine and UI are already cross-platform)
- Signed/notarized macOS releases
- Custom hotkey picker in the UI
- Optional RNNoise (`--features rnnoise`) low-CPU fallback toggle

---

## License & Attribution

Licensed under the **GNU General Public License v3.0 (GPLv3)** — see [LICENSE](LICENSE).

- **`driver-macos/`** is a custom-renamed GPLv3 fork of **BlackHole** with all upstream trademarks, names, logos, and bundle IDs removed while preserving upstream GPLv3 license and copyright notices (see [`driver-macos/README.md`](driver-macos/README.md)).
- Neural noise suppression uses **DeepFilterNet3** via `deep-filter-rt` / `tract` (MIT / Apache-2.0).

---

Contributing? See [CONTRIBUTING.md](CONTRIBUTING.md). Release history is in [CHANGELOG.md](CHANGELOG.md).
