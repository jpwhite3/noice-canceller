# NoiceCanceller — Launch Copy Pack

Ready-to-paste copy for GitHub Releases, Hacker News, Reddit, X/Bluesky, and Discord.

---

## Tagline Options

- **Primary:** Open-source, low-latency AI noise cancellation for macOS — all local, zero cloud.
- **Short:** Clean mic audio for calls & streams. Open source, local, free forever.
- **Problem-led:** Kill mic hum, background noise, and quiet laptop voices without a subscription.

---

## GitHub Release Notes (`v0.1.0`)

**NoiceCanceller v0.1.0** — the first open-source macOS release!

Tired of background buzz underneath speech on studio mics and quiet, drowned-out voices on laptop mics? NoiceCanceller is a lightweight, GPLv3 menu-bar utility powered by **DeepFilterNet3** running 100% locally on your Mac, exposing a clean virtual microphone (**`NoiceCanceller Mic`**) to Zoom, Discord, Google Meet, and OBS.

### Highlights
- **Real-time neural cleanup** (`Low-Latency` ~10 ms / `Quality` ~30 ms) via pure-Rust `deep-filter-rt` + `tract`
- **Surgical 50/60 Hz hum notch + 80 Hz high-pass filter** for buzz and desk rumble underneath speech
- **Smart voice leveler** (compressor + makeup gain + soft limiter) that lifts quiet voices without amplifying silence
- **Follows your macOS default input** automatically, or pin any mic with saved **per-microphone profiles**
- **Global `⌃⌥B` (`Ctrl+Option+B`) bypass shortcut** + right-click context menu (works cleanly on multi-display setups)
- **Headphone-safe Monitor toggle** (always starts OFF with a feedback warning)
- **Single-file macOS `.pkg` installer** including the renamed GPLv3 **`NoiceCanceller Mic`** CoreAudio driver and bundled DeepFilterNet3 models

### Install (macOS)
1. Download `NoiceCanceller-0.1.0-<arch>.pkg` from the release assets.
2. Since v0.1.0 is ad-hoc signed (no paid Apple Developer ID yet), right-click the `.pkg` → **Open** (or allow it in **System Settings → Privacy & Security**).
3. Launch **NoiceCanceller** from `/Applications`, grant microphone access, and pick **`NoiceCanceller Mic`** in Zoom / Discord / Meet / OBS.

To uninstall anytime, run `./scripts/uninstall-macos.sh`.

---

## Hacker News (`Show HN`)

**Title:** `Show HN: NoiceCanceller – Open-source, local AI noise cancellation for macOS (Rust)`

**Body:**
I built NoiceCanceller (GPLv3) to fix two annoying mic problems on live calls and streams: persistent low-level buzz/hum underneath speech on a studio mic, and quiet, noisy audio from the built-in MacBook mic.

Everything runs locally in Rust with zero cloud, zero account, and no Electron/webview:
- Pure-Rust 48 kHz DSP pipeline (`deep-filter-rt` + `tract` running DeepFilterNet3 LL ~10 ms / Quality ~30 ms), 80 Hz HPF + 50/60 Hz harmonic notch filters, and a noise-floor-guarded compressor + soft limiter
- Lock-free, zero-allocation `cpal` audio callbacks decoupled from the DSP worker via drift-bounded SPSC ring buffers (`ringbuf` + `rubato`)
- Cross-platform `eframe`/`egui` menu-bar UI so Windows support can be added later without rewriting DSP or UI
- Isolated, renamed GPLv3 fork of BlackHole exposing `NoiceCanceller Mic` (also fixed two upstream property-size bugs in the HAL plug-in)
- Global `⌃⌥B` bypass shortcut, automatic default-input tracking, per-mic JSON profiles, and an offline `process_wav` CLI for tuning against raw recordings

v0.1.0 is macOS-only and ad-hoc signed (no paid notarization yet). Would love feedback on audio quality, CPU usage, and latency across different mics.

---

## Reddit (`r/macapps`, `r/opensource`, `r/rust`)

**Title:** `I built NoiceCanceller — an open-source (GPLv3), local AI noise cancellation menu-bar app for macOS`

If you want Krisp-style mic cleanup without a subscription, cloud processing, or Electron bloat, I just open-sourced **NoiceCanceller** (built in Rust + `egui` + DeepFilterNet3).

What it does:
- Removes background noise *and* 50/60 Hz hum underneath speech (not just a gate)
- Gently boosts & levels quiet laptop mics without cranking silence into hiss
- Creates a virtual mic (`NoiceCanceller Mic`) that works in Zoom, Discord, Meet, OBS, etc.
- Follows your default input mic automatically and restores saved profiles per mic
- `⌃⌥B` global shortcut to toggle bypass anytime + headphone-safe live A/B monitoring
- Bundles everything in a single `.pkg` installer (plus a clean uninstall script)

100% local, GPLv3, free forever. Ad-hoc signed for v0.1.0 since I don't have a paid Apple Developer ID yet — source and build scripts are all in the repo if you prefer building locally.

---

## X / Bluesky / Discord Short Post

Just open-sourced **NoiceCanceller** (GPLv3) — local, low-latency AI noise cancellation for macOS built in Rust + DeepFilterNet3.

• Cuts background noise + 50/60 Hz hum
• Lifts quiet laptop mics cleanly
• Virtual mic for Zoom / Discord / Meet / OBS
• Per-mic profiles + global `⌃⌥B` bypass
• No cloud, no Electron, no subscription

---

## Key Differentiators

| Feature | NoiceCanceller | Cloud / Paid Tools | Simple Noise Gates |
|---|---|---|---|
| Runs 100% locally | Yes | Often no | Yes |
| Open source (GPLv3) | Yes | No | Sometimes |
| Removes noise *under* speech | Yes (DeepFilterNet3) | Yes | No |
| Surgical 50/60 Hz hum notch | Yes | Varies | No |
| Levels quiet laptop mics | Yes | Varies | No |
| Electron / heavy webview | No (pure Rust) | Often yes | No |
| Subscription required | No | Usually yes | No |
