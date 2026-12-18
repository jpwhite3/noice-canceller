# NoiceCanceller Mic — macOS Virtual Audio Driver

This directory contains the standalone macOS CoreAudio HAL loopback driver that exposes **NoiceCanceller Mic** (`com.noicecanceller.mic.2ch`, 2-channel input + output, 44.1 / 48 / 88.2 / 96 kHz).

## License & Attribution

This driver is a modified derivative work based on **BlackHole** (commit `fd80bb03a7e64de91f95698acff67168d28ab195`, upstream v0.7.1) by Existential Audio Inc., licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE) for the full license text and upstream copyright notice.

In compliance with GPLv3 and trademark restrictions, all upstream BlackHole branding, logos, icons, bundle identifiers, UIDs, factory UUIDs, serial numbers, and Apple Developer Team references have been removed and replaced with NoiceCanceller identifiers. This project is not affiliated with or endorsed by Existential Audio Inc.

## Configuration

Driver identity and audio format settings live in [config.env](config.env) and match `crates/audio-engine/src/branding.rs`:

- `DRIVER_NAME="NoiceCancellerMic"`
- `DEVICE_NAME="NoiceCanceller Mic"`
- `PLUGIN_BUNDLE_ID="com.noicecanceller.mic"`
- `DEVICE_UID="com.noicecanceller.mic.2ch"`
- `MANUFACTURER_NAME="NoiceCanceller Project"`
- `NUM_CHANNELS=2`
- `SAMPLE_RATES="44100,48000,88200,96000"`

## Build & Install

Requires Xcode (or full Xcode command-line build support for `xcodebuild`).

Build and ad-hoc sign locally without installing:

```bash
./driver-macos/install.sh --build-only
```

Build, ad-hoc sign, install to `/Library/Audio/Plug-Ins/HAL/NoiceCancellerMic.driver`, and restart `coreaudiod` (requires `sudo`):

```bash
./driver-macos/install.sh
```

> **Note:** Local builds are ad-hoc signed (`codesign --force --deep --sign -`). Installing into `/Library/Audio/Plug-Ins/HAL/` and restarting `coreaudiod` requires administrator privileges (`sudo`).

## Uninstall

```bash
./driver-macos/uninstall.sh
```

## Verify After Installing

```bash
system_profiler SPAudioDataType | grep -A 8 "NoiceCanceller Mic"
```
