# NoiceCanceller — Option B: Native macOS 27 SwiftUI Shell & Control Center Integration

**Branch:** `feat/native-swiftui-control-center`  
**Target SDK:** macOS 27.3 (`MacOSX27.2.sdk`), Xcode 27.2  
**License:** GPLv3 (unchanged)

## Goal

Keep the battle-tested Rust `audio-engine` (`DeepFilterNet3`, `RNNoise`, `cpal`, lock-free DSP) completely intact while replacing the `egui`/`winit` UI shell with a **native SwiftUI macOS 27 Liquid Glass app**, complete with:

1. **Menu Bar Extra + Liquid Glass Popover** (`MenuBarExtra(.window)` + `.glassEffect()` / `NSGlassEffectView`), real **SF Symbols** (`waveform`, `bolt.fill`, `mic.slash.fill`, `exclamationmark.triangle`), and native VoiceOver/accessibility out of the box.
2. **Native Control Center Widgets (`WidgetKit` `ControlWidget` `.appex`)**:
   - **Noise Cleanup** toggle tile (Active / Bypassed / Low Power tinting)
   - **Low Power** toggle tile
   - **Preset** quick-action control (`Natural` / `Balanced` / `Studio`)
3. **App Intents, Shortcuts & Focus Filters**:
   - *"Toggle Noise Cleanup"*
   - *"Set NoiceCanceller to Natural / Balanced / Studio"*
   - *"Enable / Disable Low Power Mode"*
   - Focus Filter support (e.g., auto-select `Studio` during *Work* Focus)
4. **Zero-Poll Native OS Listeners**:
   - CoreAudio `AudioObjectAddPropertyListener` for instant default-mic switching (replaces 2 s polling)
   - Virtual-mic active-client detection (`kAudioDevicePropertyDeviceIsRunningSomewhere`) so the menu bar stays **calm monochrome at idle** and animates **only when Zoom/Meet/Slack is actively using the mic**
   - `IOPowerSources` / `NSProcessInfo.isLowPowerModeEnabled` notifications (replaces `pmset -g batt` subprocess spawns every 20 s)
   - `SMAppService.mainApp` for native System Settings → Login Items
5. **Signature Micro-Interactions**:
   - Live animated dual-layer speech vs suppressed-noise waveform orb
   - **Hold-to-A/B** (`Hold ⌃⌥B` or hold the waveform to hear raw mic audio; release to snap back)
   - Native Liquid Glass Dynamic Island HUD / Notification banner honoring Reduce Motion & Reduce Transparency

## Architecture

```text
crates/audio-engine/   (unchanged real-time DSP, cpal, DeepFilterNet3, RNNoise)
crates/engine-ffi/     (NEW: thin C-ABI staticlib `libnoice_engine.a` + cbindgen header)
        │
        ├── macos/NoiceCancellerApp/          (NEW: SwiftUI macOS 27 host app)
        │     ├── EngineBridge.swift          (safe wrapper around C-ABI + JSON state snapshots)
        │     ├── SystemObservers.swift       (CoreAudio listeners, power, mic-in-use)
        │     ├── MenuBarPopoverView.swift    (Liquid Glass popover + live waveform)
        │     ├── SettingsView.swift          (Engine mode, hum freq, output routing, login item)
        │     ├── AppIntents/                 (Shortcuts, Siri, Spotlight, Focus Filters)
        │     └── ControlCenterHUD.swift      (native NSPanel pill)
        │
        └── macos/NoiceCancellerControls/     (NEW: WidgetKit ControlWidget extension `.appex`)
              ├── NoiseCleanupControl.swift   (toggle tile in Control Center & menu bar)
              └── LowPowerControl.swift       (battery saver toggle tile)
```

### Shared State Between App & Control Center Extension

Because a WidgetKit `.appex` runs in its own process:
- **App Group Container** (`group.com.noicecanceller.shared`): stores small atomic `state.json` snapshot (`status`, `bypass`, `lowPower`, `preset`, `inUse`, `updatedAt`).
- **Darwin Notifications (`CFNotificationCenterGetDarwinNotifyCenter`)**:
  - `com.noicecanceller.stateChanged` — main app notifies Control Center tiles to reload timelines (`ControlCenter.shared.reloadAllControls()`).
  - `com.noicecanceller.cmd.toggleBypass` / `com.noicecanceller.cmd.toggleLowPower` — WidgetKit intents signal the running main app (with instant optimistic state update).

> **Signing note:** App Groups and WidgetKit `.appex` embedding require an Apple Development / Developer ID signing identity in Xcode (ad-hoc builds can compile and run the SwiftUI host app directly, while Control Center extension registration needs matching Team/App Group entitlements).

## Phased Rollout

1. **Phase 1 — Rust C-ABI Bridge (`crates/engine-ffi`):**
   - Expose opaque handle `NcEngine*` wrapping `AppController` logic + thread-safe snapshot getter (`nc_engine_snapshot`) + parameter setters + callback hook for meter/state updates.
   - Build universal/arm64 staticlib `target/release/libnoice_engine.a` + `noice_engine.h`.
   - Zero changes to real-time `cpal` callbacks (still lock-free, alloc-free, log-free).
2. **Phase 2 — SwiftUI Host App (`macos/NoiceCancellerApp`):**
   - Recreate Menu Bar Extra with macOS 27 Liquid Glass, SF Symbols, live dual waveform, `Natural / Balanced / Studio / Custom` presets, progressive disclosure for tuning sliders, and native `Settings` window.
   - Wire `SystemObservers.swift` (zero-poll CoreAudio default input + active-call indicator + `NSProcessInfo` / `IOPowerSources` + `SMAppService.mainApp`).
3. **Phase 3 — Control Center Widgets (`macos/NoiceCancellerControls`):**
   - Add WidgetKit `ControlWidget` target for **Noise Cleanup** and **Low Power** tiles, backed by App Group + Darwin notifications.
4. **Phase 4 — App Intents, Focus Filters & Hold-to-A/B:**
   - Expose Shortcuts/Siri actions and Focus Filter configuration.
   - Add hold-to-hear-raw-mic micro-interaction.
5. **Phase 5 — Packaging & Release:**
   - Update `scripts/build-pkg.sh` to build the Xcode project + embedded `.appex` + virtual mic `.driver` into one signed/notarizable installer.

## Verification Checklist for Option B

- Rust workspace tests continue to pass (`cargo test --workspace`) and `crates/audio-engine` remains lock-free/alloc-free/log-free.
- SwiftUI host launches cleanly with calm monochrome idle icon, lighting up only during active capture or manual preview.
- Control Center widgets toggle live audio state bidirectionally with the popover and global shortcut.
- Low Power Mode reacts immediately to AC/battery and macOS System Low Power Mode changes with zero polling subprocesses.
- Light Mode, Dark Mode, Reduce Motion, Reduce Transparency, and VoiceOver all work natively.
