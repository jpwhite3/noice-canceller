# NoiceCanceller — macOS Design Document

**Status:** Draft (pending builder review & approval)  
**Date:** 2026-12-18  
**License:** GPLv3  
**Working Name:** `NoiceCanceller` (virtual mic: `NoiceCanceller Mic`) — placeholder centralized in config/build constants so it can be renamed later.

---

## 1. Intent & Why

Build an open-source (GPLv3), low-latency noise-cancellation desktop app for **live calls and streaming**. **v1 targets macOS only**, while structuring the core audio engine and UI so **Windows support can be added later** without rewriting the DSP chain or desktop app.

The project is driven by two concrete microphone problems:

1. **Studio microphone:** Persistent scratchiness and low-level background buzz/hum that remains audible *underneath* speech. Simple noise gates fail because they only mute between words.
2. **MacBook built-in microphone:** Voices sound quiet/distant, and everyday background noise easily overpowers speech. Noise suppression alone isn't enough — speech needs gentle leveling and makeup gain alongside cleanup.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- Capture audio in real time from any macOS-recognized input microphone.
- Suppress both stationary buzz/hum and non-stationary background noise while keeping speech natural and intelligible.
- Boost and level quiet/distant voices (compressor + makeup gain + soft limiter) without clipping loud speech or amplifying silence.
- Maintain low end-to-end latency suitable for live calls (Zoom, Discord, Meet) and streaming (OBS).
- Expose the cleaned audio as a custom-named macOS virtual microphone (`NoiceCanceller Mic`) visible to all other apps.
- Save and automatically restore **per-microphone profiles** when switching input devices.
- Provide a compact menu-bar utility with:
  - Active / Bypass toggle
  - Profile indicator (`Auto` per input mic)
  - Input and Output device pickers
  - Live input and output level meters
  - Noise Cleanup strength slider
  - Hum Cut toggle (50/60 Hz notch filtering)
  - Voice Boost slider
  - Mode toggle: `Low-Latency` vs `Quality`
  - Headphone-only `Monitor` toggle (for live A/B listening while tuning)
- Build and run locally on macOS with free/ad-hoc signing (no paid Apple Developer account required for local use).
- Keep all DSP and UI code cross-platform so only the virtual audio driver (and tiny OS tray/permission glue) is macOS-specific.

### Non-Goals (v1)
- Windows virtual audio driver or Windows packaging/installers.
- Paid Apple Developer ID signing, notarization, or public `.dmg`/`.pkg` distribution installers (v1 uses local build + shell install/uninstall scripts).
- Multi-mic mixing, DAW plug-in formats (AU/VST3), or arbitrary audio routing matrices.
- Training custom ML noise-suppression models from scratch.
- Acoustic echo cancellation (AEC) against speaker playback.

### Anti-Goals (Failure Conditions)
- Audible dropouts, crackles, clicks, or overly robotic speech artifacts worse than the raw mic.
- Noticeable conversational lag in live calls or streaming.
- Speaker feedback loops caused by monitoring (Monitor **must** default to OFF on every app launch and warn the user to wear headphones).
- Any leftover BlackHole branding, name, logo, or trademarks in the forked driver (GPLv3 + upstream trademark compliance).
- Pulling in a heavy Node/Electron/webview toolchain when a single Rust toolchain covers the audio engine and UI (aside from the small C/Xcode driver build).

---

## 3. Constraints

- **License:** GPLv3 across the project (required by the BlackHole fork; compatible with DeepFilterNet, `nnnoiseless`, `cpal`, `rubato`, and `egui`/`eframe`). Upstream GPLv3 license and copyright notices must be preserved in `driver-macos/`, with BlackHole's name/logo/trademarks removed.
- **Platform (v1):** macOS, built locally with ad-hoc code signing (`codesign -s -`) for both the app and the CoreAudio HAL plug-in.
- **Real-Time Audio Safety:** Audio callbacks must never block, lock mutexes, allocate memory, do disk I/O, or log. Communicate between OS audio callbacks and the DSP worker thread using lock-free single-producer/single-consumer (SPSC) ring buffers and atomics.
- **Internal Sample Rate & Format:** Internal DSP runs at **48 kHz, mono `f32`** (matching DeepFilterNet's native sample rate and 10 ms / 480-sample hop). Arbitrary hardware input sample rates (e.g., 44.1 kHz, 96 kHz) and multi-channel inputs must be downmixed to mono and resampled to 48 kHz. The cleaned mono stream is duplicated to L+R (`2ch`) when written to the virtual microphone so call/stream apps receive balanced audio.
- **Clock Drift:** Physical microphones and the virtual audio device may run on independent clocks. Bounded ring buffers with drift handling (drop/reset or adaptive resampling) must prevent latency from steadily growing or underrunning over multi-hour calls.
- **Driver Installation:** macOS requires elevated privileges (`sudo`) to install the `.driver` bundle into `/Library/Audio/Plug-Ins/HAL/` and restart `coreaudiod`.
- **Microphone Permissions:** Local app bundles need `NSMicrophoneUsageDescription` (or host-terminal mic permission when run from CLI).
- **Centralized Branding:** App display name, bundle IDs, config directory name, and virtual mic name/UID are kept as centralized constants/build configuration so renaming from `NoiceCanceller` is a one-place change.

---

## 4. Approaches Considered

| Approach | Description | Trade-offs | Outcome |
|---|---|---|---|
| **1. Rust engine + stock BlackHole** | Cross-platform Rust DSP/UI routing into a separately installed stock `BlackHole 2ch` device. | Fast to start, allows permissive license, but other apps display `BlackHole 2ch` instead of our app name and require a separate manual install. | Rejected for final UX (still usable as an optional test target during development). |
| **2. Rust engine + custom HAL driver from scratch** | Cross-platform Rust DSP/UI plus a brand-new C/C++ CoreAudio `AudioServerPlugIn`. | Cleanest control and custom name, but front-loads substantial driver debugging risk before hearing any audio cleanup. | Rejected (unnecessary reinvention). |
| **3. Native Swift/SwiftUI + C RNNoise** | macOS-only app using `AVAudioEngine`/CoreAudio and bridging RNNoise. | Slickest native Mac feel, but locks the app and UI to macOS, forcing a rewrite for Windows later. | Rejected (violates cross-platform goal). |
| **4. Rust engine + renamed GPLv3 BlackHole fork** | Cross-platform Rust DSP crate + `egui` UI + custom-renamed GPLv3 fork of BlackHole bundled in `driver-macos/`. | Requires GPLv3 licensing and a small C/Xcode build step, plus a `sudo` driver install script. Gives us a custom-named virtual mic without writing a HAL driver from scratch, while keeping DSP + UI portable to Windows. | **Chosen.** |

---

## 5. System Architecture

### Repository Layout
```text
noice-canceller/
├── Cargo.toml                  # Workspace root
├── LICENSE                     # GPLv3
├── crates/
│   ├── audio-engine/           # Cross-platform pure Rust DSP & audio I/O library
│   │   └── examples/           # Offline WAV processor CLI for tuning against real mic clips
│   └── app/                    # Pure Rust menu-bar / desktop UI (eframe/egui + tray-icon)
├── driver-macos/               # Renamed GPLv3 BlackHole fork (CoreAudio AudioServerPlugIn)
│   ├── ...                     # C/Xcode driver source with custom bundle ID & device name
│   ├── install.sh              # Builds (or copies), ad-hoc signs, installs to HAL dir, restarts coreaudiod
│   └── uninstall.sh            # Removes .driver bundle and restarts coreaudiod
└── docs/superpowers/specs/     # Design specs
```

### Component Boundaries

1. **`crates/audio-engine`** (zero macOS-specific UI or driver code)
   - Device discovery and stream management via `cpal` (input mic, primary output/virtual mic, optional monitor output).
   - Sample-rate conversion (to/from 48 kHz) and mono downmix / dual-mono L+R upmix.
   - Lock-free SPSC ring buffers decoupling capture callback → DSP worker thread → output callback (and optional monitor output callback).
   - Modular DSP pipeline (see Section 6) running on **10 ms (480-sample)** frames at 48 kHz.
   - `Denoiser` trait abstracting the neural noise suppressor so DeepFilterNet is the primary backend and `nnnoiseless` (RNNoise) can be plugged in later if a lighter fallback is needed.
   - Lock-free parameter updates (atomics) and input/output RMS + peak level meters (atomics) shared safely with the UI without pausing audio.
   - Offline WAV processing helper/example (`cargo run -p audio-engine --example process_wav ...`) so real recordings of the studio mic and MacBook mic can be processed and compared before/after while tuning filters and DeepFilterNet settings.

2. **`crates/app`** (cross-platform Rust desktop shell)
   - Menu-bar tray icon + compact popover/control window built with `eframe`/`egui` and `tray-icon` (single Rust toolchain; Windows-ready).
   - Profile persistence stored as JSON in the OS user config directory (`~/Library/Application Support/NoiceCanceller/profiles.json` on macOS).
   - Automatically matches the selected input device (by stable ID/name) to its saved profile and restores its DSP parameters.
   - Detects input/output device disconnects/changes without crashing; shows a clear inline status and pauses audio safely.

3. **`driver-macos/`** (GPLv3 fork of BlackHole, isolated macOS component)
   - Stripped of all BlackHole names, logos, bundle IDs, and trademarks; configured as **`NoiceCanceller Mic`** (2-channel loopback, supporting 48 kHz and standard rates).
   - Locally ad-hoc signed and installed into `/Library/Audio/Plug-Ins/HAL/` via `driver-macos/install.sh` (which also handles restarting `coreaudiod`).
   - Completely decoupled from `audio-engine` — the Rust app writes to it through standard CoreAudio/`cpal` output just like any other audio device.

---

## 6. Audio Signal Chain

```text
Mic Input (any OS device, any rate/ch)
  → Mono Downmix & Resample to 48 kHz
  → High-Pass Filter (rumble & low-end hum cut, ~70–85 Hz)
  → Hum Cut Notch Filter (toggleable; 60 Hz default, optional 50 Hz / harmonics for mains buzz)
  → Neural Noise Suppressor (DeepFilterNet, 10 ms / 480-sample frames)
      • Low-Latency mode: `_ll` model variant (~10 ms algorithmic latency)
      • Quality mode: standard look-ahead model (~30–40 ms algorithmic latency)
      • Noise Cleanup slider (0–100%) maps to attenuation limit (dB) so users can dial back artifacts
  → Voice Leveler (gentle compressor + makeup gain + soft limiter, driven by Voice Boost 0–100%)
  → Optional Bypass (passes unprocessed level-matched/raw signal for A/B comparison)
  → Output Ring Buffer → Resample if output ≠ 48 kHz → Duplicate Mono to L+R → Virtual Mic Output
                                                     ↘ (if Monitor ON) → Headphone Monitor Output
```

### Key Behavioral Details
- **Bypass:** Toggling Bypass passes raw input through to the virtual mic output so the user can A/B compare noise cleanup in real time (either over a call or via Monitor).
- **Per-Microphone Profiles:** Keyed by input device name/UID. First time a mic is seen, it gets sensible balanced defaults. Adjusting Noise Cleanup, Hum Cut, Voice Boost, or Mode saves automatically to that mic's profile.
  - *Studio mic use case:* Higher Hum Cut + tuned Noise Cleanup attenuation, low Voice Boost.
  - *MacBook mic use case:* Moderate-high Noise Cleanup + higher Voice Boost so distant voice comes forward.
- **Monitor Safety:** Monitor always starts **OFF** when the app launches (never persisted as ON). Turning Monitor ON displays a concise warning to use headphones to prevent speaker feedback loops.
- **Level Metering:** Input meter taps right after resampling/mono downmix (before cleanup). Output meter taps right after the limiter (before output).

---

## 7. UI Layout (Menu-Bar Popover)

```text
┌────────────────────────────────────┐
│ ● Active  [Bypass]   Profile: Auto │
│                                    │
│ Input:  [ Studio Mic          ▾ ]  │
│ Output: [ NoiceCanceller Mic  ▾ ]  │
│                                    │
│ Input level:   ██████░░░░░         │
│ Output level:  ████████░░░         │
│                                    │
│ Noise Cleanup  [████████░░] 80%    │
│ Hum Cut (60Hz) [✓]                 │
│ Voice Boost    [███░░░░░░░] 30%    │
│ Mode: (•) Low-Latency  ( ) Quality │
│                                    │
│ [ Monitor (headphones only) ]      │
└────────────────────────────────────┘
```

- Opening the app shows a menu-bar icon with status indicator (active / bypassed / error).
- Clicking the icon toggles the compact popover/window above.
- Output defaults automatically to `NoiceCanceller Mic` when present (falling back gracefully with a prompt to run `driver-macos/install.sh` if the driver isn't installed yet).
- When `Monitor` is enabled, a compact selector lets the user pick the playback device (defaulting to the OS default output device) with a brief headphone warning.

---

## 8. Suggested Build Sequence (for Planning)

1. **Workspace & Offline DSP Proof:** Scaffold Cargo workspace, build `audio-engine` DSP chain + `process_wav` CLI. Test against real recordings of the studio mic and MacBook mic to tune hum cut, DeepFilterNet attenuation mapping, and voice boost.
2. **Live Audio Routing:** Wire `cpal` real-time capture, lock-free ring buffers, clock-drift handling, and output routing (verifiable immediately with headphones or stock BlackHole if installed).
3. **Renamed BlackHole Fork (`driver-macos/`):** Fork BlackHole under GPLv3, remove all BlackHole trademarks/branding, configure as `NoiceCanceller Mic`, add `install.sh` / `uninstall.sh`, and verify it appears cleanly in macOS Sound Settings, Zoom/Discord/OBS.
4. **Menu-Bar UI & Profiles (`crates/app`):** Build `eframe`/`egui` popover + `tray-icon`, meters, sliders, bypass, monitor warning, and per-mic profile persistence.
5. **End-to-End Verification:** Verify low latency, zero dropouts over extended sessions, clean switching between Studio Mic and MacBook Mic profiles, and clean feedback-safe monitoring.

---

## 9. Builder Calls & Open Implementation Details

The following decisions are **my calls** (defaults the user can tweak during review):
- **Primary denoiser:** DeepFilterNet via pure Rust (`deep_filter_rt` / `deep_filter` + `tract`), defaulting to `Low-Latency` mode (`~10 ms` algorithmic latency) with `Quality` mode (`~30–40 ms`) selectable per profile; `Denoiser` trait keeps `nnnoiseless` available as a fallback.
- **UI toolkit:** `eframe`/`egui` + `tray-icon` (pure Rust, no Node/webview toolchain).
- **Hum cut default:** 60 Hz notch (North America mains) with optional 50 Hz setting and optional harmonic notches (`120/180 Hz`) tuned against actual studio mic recordings.
- **Profile storage path:** `~/Library/Application Support/NoiceCanceller/profiles.json`.
- **Monitor persistence:** Never persist Monitor ON across launches.
- **Channel layout:** 2-channel virtual mic driver receiving duplicated mono cleaned voice (L+R) for maximum compatibility across call/streaming apps.

**Left to the builder during planning/implementation:**
- Exact crate versions and feature flags (verify latest compatible versions and how DeepFilterNet model weights are bundled or loaded offline).
- Exact biquad filter Q factors, harmonic notches, compressor threshold/ratio/attack/release curves, and soft-limiter ceiling.
- Exact ring-buffer capacity and clock-drift handling mechanism (drop/repeat in low-energy frames vs adaptive resampling).
- Exact macOS popover anchoring/focus behavior with `eframe` + `tray-icon`.
- Whether `driver-macos/install.sh` builds only the host architecture (`arm64` or `x86_64`) or a universal binary.
- Exact error/retry UX when a mic or virtual driver is hot-unplugged or missing.
